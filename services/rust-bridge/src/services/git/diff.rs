//! What changed inside a file.

use super::{failed, file_name, status::Row, Git, LOCAL};
use crate::{
    core::{error::Result, model::GitDiff},
    paths::PathRules,
    services::{
        program::Keep,
        text::{first_part, ROOM},
    },
};
use std::{fs, iter::once, path::Path};

/// How much of a diff an app gets: `Limits.diff_bytes`.
const DIFF: usize = 196_608;

/// A plain unified diff, whatever the settings of the person are. The first one keeps Git from
/// writing the index.
pub(super) const PLAIN: [&str; 13] = [
    "-c",
    "diff.autoRefreshIndex=false",
    "-c",
    "diff.suppressBlankEmpty=false",
    "-c",
    "core.quotePath=false",
    "diff",
    "--no-color",
    "--no-ext-diff",
    "--find-renames",
    "--submodule=short",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// The changes of one file that are staged, or those that are not.
pub async fn diff(rules: &PathRules, cwd: &str, path: &str, staged: bool) -> Result<GitDiff> {
    let git = Git::open(rules, cwd, LOCAL).await?;
    let listing = git.listing("all").await?;
    // A file that was only taken out of the index has two rows: the next commit deletes it, and
    // the one on the disk is new.
    let changed = |row: &&Row| match staged {
        true => row.staged(),
        false => row.unstaged() || row.untracked(),
    };
    let mut rows = listing.rows.iter().filter(|row| row.is(path));
    let patch = match rows.find(changed) {
        None => Patch::default(),
        Some(row) if row.untracked() => git.new_file(&row.path).await?,
        Some(row) => {
            let names: Vec<_> = row.names().cloned().collect();
            let base = match staged {
                true => Some("--cached"),
                // Without it, Git compares both sides at once, in a form of its own.
                false => row.conflict.then_some("HEAD"),
            };
            git.patch(base, &names).await?
        }
    };
    let (diff, too_large) = patch.cut();
    Ok(GitDiff {
        path: path.to_string(),
        bytes: patch.bytes,
        too_large,
        diff,
        cwd: git.cwd,
    })
}

/// A diff, or its first part.
#[derive(Default)]
pub(super) struct Patch {
    text: String,
    is_cut: bool,
    /// The size of the whole diff.
    bytes: u64,
}

impl Patch {
    /// The lines that an answer has room for, and whether some are missing.
    pub(super) fn cut(&self) -> (String, bool) {
        let part = first_part(&self.text, DIFF, ROOM);
        if !self.is_cut && part.len() == self.text.len() {
            return (part.to_string(), false);
        }
        let end = part.rfind('\n').map_or(0, |newline| newline + 1);
        (part[..end].to_string(), true)
    }

    /// The same diff, file by file.
    pub(super) fn files(&self) -> Vec<Patch> {
        // The content of a file never looks like this: its lines start with a sign or a blank.
        let others = self.text.match_indices("\ndiff --git ");
        let starts: Vec<usize> = once(0).chain(others.map(|(at, _)| at + 1)).collect();
        let ends = starts.iter().skip(1).copied().chain([self.text.len()]);
        let files = starts.iter().zip(ends).map(|(start, end)| Patch {
            text: self.text[*start..end].to_string(),
            is_cut: self.is_cut && end == self.text.len(),
            bytes: (end - start) as u64,
        });
        files.collect()
    }
}

impl Git {
    /// Compares tracked files on disk with `base`, or with the index when there is none.
    async fn patch(&self, base: Option<&str>, paths: &[Vec<u8>]) -> Result<Patch> {
        let args: Vec<&str> = PLAIN.into_iter().chain(base).collect();
        self.compare(&args, paths, &[0], DIFF).await
    }

    /// Compares a file that Git does not know with nothing.
    pub(super) async fn new_file(&self, path: &[u8]) -> Result<Patch> {
        let file = self.folder.join(file_name(path));
        if file.is_dir() {
            // A repository in this one has no diff. A link to a folder has one that Git cannot
            // make.
            let text = fs::read_link(&file).map_or(String::new(), |to| link(path, &to));
            return Ok(Patch {
                is_cut: false,
                bytes: text.len() as u64,
                text,
            });
        }
        // A dash alone would mean the standard input.
        let path = if path == b"-" { &b"./-"[..] } else { path };
        let args: Vec<&str> = PLAIN.into_iter().chain(["--no-index"]).collect();
        // It ends with 1 when the files differ.
        let paths = [b"/dev/null".to_vec(), path.to_vec()];
        self.compare(&args, &paths, &[0, 1], DIFF).await
    }

    /// Runs a diff that is fine when it ends with one of the codes in `fine`.
    pub(super) async fn compare(
        &self,
        args: &[&str],
        paths: &[Vec<u8>],
        fine: &[i32],
        most: usize,
    ) -> Result<Patch> {
        let mut command = self.command(args, paths);
        let ended = self.run(&mut command, "", Keep::First(most)).await?;
        let ended = self.in_time(ended)?;
        if !ended.code.is_some_and(|code| fine.contains(&code)) {
            return Err(failed(&ended));
        }
        Ok(Patch {
            text: ended.stdout.text(),
            is_cut: ended.stdout.is_cut(),
            bytes: ended.stdout.total,
        })
    }
}

/// The patch that Git writes for a new link.
fn link(path: &[u8], to: &Path) -> String {
    let path = String::from_utf8_lossy(path);
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 120000\n--- /dev/null\n+++ b/{path}\n\
         @@ -0,0 +1 @@\n+{}\n\\ No newline at end of file\n",
        to.display()
    )
}
