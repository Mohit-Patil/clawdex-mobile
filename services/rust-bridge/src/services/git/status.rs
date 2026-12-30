//! What differs from the last commit.

use super::{Git, LOCAL};
use crate::{
    core::{
        error::Result,
        model::{GitCounts, GitFile, GitStatus},
    },
    paths::PathRules,
    services::text::first_items,
};
use std::collections::HashMap;

/// Rows in an answer. `counts` covers the others too.
pub(super) const ROWS: usize = 500;

pub async fn status(rules: &PathRules, cwd: &str) -> Result<GitStatus> {
    Git::open(rules, cwd, LOCAL).await?.status().await
}

impl Git {
    pub(super) async fn status(&self) -> Result<GitStatus> {
        let listing = self.listing("all").await?;
        let base = self.base(&listing).await?;
        // `git diff` would write the index.
        let args = ["diff-index", "--numstat", "-z", "-M", &base, "--"];
        let lines = parse_lines(&self.read(&args).await?);
        let count = |fits: fn(&Row) -> bool| {
            let rows = listing.rows.iter();
            rows.filter(|row| fits(row)).count() as u64
        };
        let rows = listing.rows.iter().take(ROWS);
        let files = first_items(rows.map(|row| row.file(&lines)));
        Ok(GitStatus {
            cwd: self.cwd.clone(),
            top_level: self.folder.to_string_lossy().into_owned(),
            detached: listing.branch.is_none(),
            clean: listing.rows.is_empty(),
            ahead: listing.ahead,
            behind: listing.behind,
            has_remote: !self.remotes().await?.is_empty(),
            counts: GitCounts {
                staged: count(Row::staged),
                unstaged: count(Row::unstaged),
                untracked: count(Row::untracked),
            },
            truncated: files.len() < listing.rows.len(),
            files,
            branch: listing.branch.unwrap_or_else(|| short(&listing.commit)),
            upstream: listing.upstream,
        })
    }

    /// `untracked` is a word that `--untracked-files` takes.
    pub(super) async fn listing(&self, untracked: &str) -> Result<Listing> {
        let untracked = format!("--untracked-files={untracked}");
        // `--renames`: whatever the settings of the person are, a rename is one row and a copy is
        // a new file.
        let args = [
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--renames",
            &untracked,
        ];
        Ok(parse_listing(&self.read(&args).await?))
    }

    /// The last commit, or a tree without files when there is none.
    pub(super) async fn base(&self, listing: &Listing) -> Result<String> {
        if listing.commit.is_some() {
            return Ok("HEAD".to_string());
        }
        // It reads the tree from its standard input, which is empty.
        let id = self.read(&["hash-object", "-t", "tree", "--stdin"]).await?;
        Ok(text(id.trim_ascii()))
    }

    pub(super) async fn remotes(&self) -> Result<Vec<String>> {
        let names = text(&self.read(&["remote"]).await?);
        Ok(names.lines().map(str::to_string).collect())
    }
}

/// What Git says about the branch and the files.
#[derive(Default)]
pub(super) struct Listing {
    /// None when no branch is checked out.
    pub(super) branch: Option<String>,
    /// None before the first commit.
    commit: Option<String>,
    pub(super) upstream: Option<String>,
    ahead: u64,
    behind: u64,
    /// Conflicts first: they need a person, and an app gets only the first rows.
    pub(super) rows: Vec<Row>,
}

/// A file that differs from the last commit. Its names are bytes, because they are not always
/// UTF-8; an app gets them as text.
#[derive(Default)]
pub(super) struct Row {
    pub(super) path: Vec<u8>,
    /// The name before a rename.
    pub(super) old_path: Option<Vec<u8>>,
    /// Git's letters, with a blank for "no change".
    pub(super) index: char,
    worktree: char,
    /// Git could not merge it.
    pub(super) conflict: bool,
    /// The last commit has a file with the name `path`.
    pub(super) in_head: bool,
    /// A submodule, or a repository inside this one that Git does not know.
    pub(super) is_repository: bool,
}

impl Listing {
    /// The row that an app calls `path`. None also when the name fits more than one.
    pub(super) fn only(&self, path: &str) -> Option<&Row> {
        let mut rows = self.rows.iter().filter(|row| row.is(path));
        rows.next().filter(|_| rows.next().is_none())
    }

    /// What Git calls the file that an app calls `path`. After a rename these are two names, the
    /// present one first.
    pub(super) fn names(&self, path: &str) -> Vec<Vec<u8>> {
        match self.only(path) {
            Some(row) => row.names().cloned().collect(),
            None => vec![path.into()],
        }
    }

    fn header(&mut self, line: &str) {
        let Some((key, value)) = line.split_once(' ') else {
            return;
        };
        match key {
            "branch.oid" if value != "(initial)" => self.commit = Some(value.to_string()),
            "branch.head" if value != "(detached)" => self.branch = Some(value.to_string()),
            "branch.upstream" => self.upstream = Some(value.to_string()),
            // `+1 -2`. It is missing when the upstream does not exist any more.
            "branch.ab" => {
                let counts = value.split([' ', '+', '-']);
                let mut counts = counts.filter_map(|count| count.parse().ok());
                self.ahead = counts.next().unwrap_or(0);
                self.behind = counts.next().unwrap_or(0);
            }
            _ => {}
        }
    }
}

impl Row {
    fn new(letters: &[u8], submodule: &[u8], mode_in_head: &[u8], path: &[u8]) -> Self {
        let letter = |at: usize| match letters.get(at) {
            Some(b'.') | None => ' ',
            Some(letter) => char::from(*letter),
        };
        Self {
            path: path.to_vec(),
            index: letter(0),
            worktree: letter(1),
            in_head: mode_in_head != b"000000",
            is_repository: submodule.starts_with(b"S"),
            ..Self::default()
        }
    }

    pub(super) fn is(&self, path: &str) -> bool {
        self.path == path.as_bytes() || text(&self.path) == path
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &Vec<u8>> {
        std::iter::once(&self.path).chain(&self.old_path)
    }

    pub(super) fn staged(&self) -> bool {
        !self.conflict && !matches!(self.index, ' ' | '?')
    }

    pub(super) fn unstaged(&self) -> bool {
        self.conflict || !matches!(self.worktree, ' ' | '?')
    }

    pub(super) fn untracked(&self) -> bool {
        self.index == '?'
    }

    fn file(&self, lines: &Lines) -> GitFile {
        // The lines of a new file with the name of a deleted one are those of the deleted one.
        let names = self.names().filter(|_| !self.untracked());
        let lines = names.filter_map(|name| lines.get(name));
        let (added, removed) = lines.fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
        GitFile {
            path: text(&self.path),
            original_path: self.old_path.as_deref().map(text),
            index_status: self.index.to_string(),
            worktree_status: self.worktree.to_string(),
            staged: self.staged(),
            unstaged: self.unstaged(),
            untracked: self.untracked(),
            added,
            removed,
        }
    }
}

/// Reads `git status --porcelain=v2 --branch -z`.
fn parse_listing(bytes: &[u8]) -> Listing {
    let mut listing = Listing::default();
    let mut records = records(bytes);
    while let Some(record) = records.next() {
        // The path is the last field, because it can contain blanks.
        let count = match record.first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            _ => 2,
        };
        let fields: Vec<&[u8]> = record.splitn(count, |byte| *byte == b' ').collect();
        listing.rows.push(match fields[..] {
            [b"?", path] => Row {
                is_repository: path.ends_with(b"/"),
                ..Row::new(b"??", b"", b"000000", path)
            },
            [b"1", letters, submodule, head, .., path] => Row::new(letters, submodule, head, path),
            [b"2", letters, submodule, .., path] => Row {
                // Another record holds the old name.
                old_path: records.next().map(<[u8]>::to_vec),
                ..Row::new(letters, submodule, b"000000", path)
            },
            [b"u", letters, submodule, _, ours, .., path] => Row {
                conflict: true,
                ..Row::new(letters, submodule, ours, path)
            },
            [b"#", header] => {
                listing.header(&text(header));
                continue;
            }
            _ => continue,
        });
    }
    listing.rows.sort_by_key(|row| !row.conflict);
    listing
}

/// Lines added and removed, by the file's present name.
type Lines = HashMap<Vec<u8>, (u64, u64)>;

/// Reads `git diff-index --numstat -z`.
fn parse_lines(bytes: &[u8]) -> Lines {
    let mut lines = Lines::new();
    let mut records = records(bytes);
    while let Some(record) = records.next() {
        let fields: Vec<&[u8]> = record.splitn(3, |byte| *byte == b'\t').collect();
        let [added, removed, path] = fields[..] else {
            continue;
        };
        // After a rename, two more records hold the old name and the new one.
        let path = match path {
            b"" => records.nth(1).unwrap_or_default(),
            path => path,
        };
        // A binary file has dashes for numbers.
        let number = |field| text(field).parse().unwrap_or(0);
        lines.insert(path.to_vec(), (number(added), number(removed)));
    }
    lines
}

/// The parts that end with a zero byte. A last one without it was cut off.
fn records(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let end = bytes.iter().rposition(|byte| *byte == 0).unwrap_or(0);
    bytes[..end].split(|byte| *byte == 0)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Seven letters of a commit's hash, as Git shows it where space is short.
fn short(commit: &Option<String>) -> String {
    let commit = commit.as_deref().unwrap_or_default();
    commit.chars().take(7).collect()
}
