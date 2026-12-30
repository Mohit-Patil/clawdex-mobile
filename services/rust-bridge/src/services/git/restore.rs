//! Discards the changes of one file. Nothing brings them back, so it stops before anything that
//! would touch another file.

use super::{file_name, status::Row, Git};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{ErrorCode, GitOutput, GitRestored, RestoreAction},
    },
    paths::PathRules,
};
use std::{
    fs,
    path::{Path, PathBuf},
    slice,
};

pub async fn restore(rules: &PathRules, cwd: &str, path: &str) -> Result<GitRestored> {
    let git = Git::open_alone(rules, cwd).await?;
    let listing = git.listing("all").await?;
    let Some(row) = listing.only(path).filter(|row| !row.is_repository) else {
        let message = format!("{path} does not name exactly one changed file.");
        let error = CoreError::new(ErrorCode::PathNotFound, message);
        return Err(error.with(|data| data.path = Some(path.to_string())));
    };
    let output = match git.in_the_way(row) {
        Some(other) => git.own_answer(Err(format!(
            "This would also delete {}, which is not part of the change.",
            other.display()
        ))),
        None => git.discard(row).await?,
    };
    Ok(GitRestored {
        restored: output.ok,
        path: path.to_string(),
        action: if row.in_head || row.old_path.is_some() {
            RestoreAction::Restored
        } else {
            RestoreAction::Deleted
        },
        output,
    })
}

impl Git {
    async fn discard(&self, row: &Row) -> Result<GitOutput> {
        if row.untracked() {
            let deleted = fs::remove_file(self.place(&row.path));
            return Ok(self.own_answer(deleted.map_err(|error| error.to_string())));
        }
        if !row.in_head {
            // Before the old name comes back: on a Mac, `readme` and `README` are one file.
            let args = ["rm", "--force", "--quiet"];
            let output = self.change(&args, slice::from_ref(&row.path)).await?;
            if !output.ok || row.old_path.is_none() {
                return Ok(output);
            }
        }
        let committed = row.old_path.as_ref().unwrap_or(&row.path);
        let args = ["restore", "--source=HEAD", "--staged", "--worktree"];
        self.change(&args, slice::from_ref(committed)).await
    }

    /// Something that is not part of the change, but that Git would delete without a word to make
    /// room for the file.
    fn in_the_way(&self, row: &Row) -> Option<PathBuf> {
        let file = self.place(&row.path);
        let old = row.old_path.as_ref().map(|name| self.place(name));
        let mut places = [Some(&file), old.as_ref()].into_iter().flatten();
        let blocked = places.find_map(|place| {
            let mut folders = place.ancestors().skip(1);
            // The folder of the file can be another file by now, or a link that leads elsewhere.
            // And where the file was, there can be a folder.
            let other = folders.find(|folder| is_there(folder) && !is_folder(folder));
            other.or(is_folder(place).then_some(place))
        });
        // When only the last commit still has the name, the file that is there is another one, like
        // a `.env` that somebody took out of Git but kept.
        let taken = match &old {
            Some(old) => (!is_same(old, &file)).then_some(old),
            None => (row.index == 'D' && !row.conflict).then_some(&file),
        };
        let taken = taken.filter(|place| is_there(place)).map(PathBuf::as_path);
        let other = blocked.or(taken)?;
        let name = other.strip_prefix(&self.folder).unwrap_or(other);
        Some(name.to_path_buf())
    }

    fn place(&self, name: &[u8]) -> PathBuf {
        self.folder.join(file_name(name))
    }
}

fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// A link to a folder is not one.
fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|path| path.is_dir())
}

/// Two names of one file, which can only differ in upper and lower case.
fn is_same(one: &Path, other: &Path) -> bool {
    let real = |path| fs::canonicalize(path).ok();
    !one.is_symlink() && real(one).is_some_and(|one| real(other) == Some(one))
}
