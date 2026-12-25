//! The folder picker and the search for `@` mentions (docs/bridge-protocol.md, section 8.7).

use super::{blocking, quiet_program};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{
            EntryKind, ErrorCode, FsEntry, FsListParams, FsListing, FsMatch, FsMatches,
            FsSearchParams,
        },
    },
    paths::{path_to_string, PathRules, Purpose},
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs, io, iter,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    sync::{mpsc, Mutex, OnceCell},
    time::{sleep, timeout},
};

const LIST_ENTRIES: usize = 1_000;

/// The entries of an answer, as JSON. A frame holds 256 KiB, and the rest of it needs room too.
const ENTRIES_BYTES: usize = 240 * 1024;

const MATCHES: u64 = 50;
const MATCHES_MAX: u64 = 200;

/// How long the files of a folder are remembered: about as long as a person types one name.
const KEEP: Duration = Duration::from_secs(10);

/// How long Git or the walk may look for files. The list has what was found until then: a new
/// file may be missing in a very large repository, and the walk can stand still at a folder for
/// which the computer asks the person for permission.
const LIST_TIME: Duration = Duration::from_secs(3);

/// What Git may write: the names of about 400,000 files.
const GIT_BYTES: u64 = 32 * 1024 * 1024;

const WALK_FILES: usize = 20_000;

/// `fs.list`: one folder.
pub async fn list(rules: &PathRules, params: FsListParams) -> Result<FsListing> {
    let mut listing = read_folder(rules, params, LIST_ENTRIES, true).await?;
    listing.truncated |= cut_to_frame(&mut listing.entries);
    Ok(listing)
}

/// One folder with its first `limit` entries. `find_repos` costs a look into every folder.
pub(crate) async fn read_folder(
    rules: &PathRules,
    params: FsListParams,
    limit: usize,
    find_repos: bool,
) -> Result<FsListing> {
    let rules = rules.clone();
    blocking(move || {
        let wanted = params.path.as_deref().unwrap_or_default();
        let folder = rules.check(Path::new(wanted), Purpose::List, &|_| false)?;
        let mut entries = entries_of(&folder, &params).map_err(|error| closed(&folder, &error))?;
        let truncated = entries.len() > limit;
        entries.truncate(limit);
        if find_repos {
            for entry in &mut entries {
                entry.is_git_repo = Path::new(&entry.path).join(".git").exists();
            }
        }
        let parent = folder
            .parent()
            .filter(|parent| rules.outside_allowed() || parent.starts_with(rules.root()));
        Ok(FsListing {
            root: path_to_string(rules.root()),
            path: path_to_string(&folder),
            parent_path: parent.map(path_to_string),
            entries,
            truncated,
        })
    })
    .await
}

/// Folders first, then by name.
fn entries_of(folder: &Path, params: &FsListParams) -> io::Result<Vec<FsEntry>> {
    let include_hidden = params.include_hidden.unwrap_or(false);
    let directories_only = params.directories_only.unwrap_or(true);
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let hidden = name.starts_with('.');
        if hidden && !include_hidden {
            continue;
        }
        let kind = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
            Ok(kind) => kind.is_dir(),
            Err(_) => false,
        };
        if directories_only && !kind {
            continue;
        }
        entries.push(FsEntry {
            name,
            path: path_to_string(&entry.path()),
            kind: if kind {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            hidden,
            is_git_repo: false,
        });
    }
    entries.sort_by_cached_key(|entry| {
        let is_file = entry.kind == EntryKind::File;
        (is_file, entry.name.to_lowercase(), entry.name.clone())
    });
    Ok(entries)
}

/// Drops the last entries of an answer that would not fit one frame. Says whether it did.
fn cut_to_frame<T: Serialize>(entries: &mut Vec<T>) -> bool {
    let all = entries.len();
    let mut bytes = 0;
    let fitting = entries.iter().take_while(|entry| {
        bytes += serde_json::to_vec(entry).map_or(0, |json| json.len() + 1);
        bytes <= ENTRIES_BYTES
    });
    entries.truncate(fitting.count());
    entries.len() < all
}

/// The folder is there, but it cannot be read. On macOS that is so for `Documents` and others
/// until the person allows it.
fn closed(folder: &Path, error: &io::Error) -> CoreError {
    let shown = path_to_string(folder);
    let message = if error.kind() == io::ErrorKind::PermissionDenied {
        format!("The bridge has no permission to open the folder {shown}.")
    } else {
        format!("The folder {shown} cannot be opened: {error}.")
    };
    CoreError::new(ErrorCode::PathNotFound, message).with(|data| data.path = Some(shown))
}

/// `fs.search`, with the files of the folders that were searched a moment ago.
#[derive(Clone, Default)]
pub struct FileSearch {
    /// Searches that come while a list is made wait for it and do not start another one.
    lists: Arc<Mutex<HashMap<PathBuf, SharedList>>>,
}

type SharedList = Arc<OnceCell<Arc<FileList>>>;

impl FileSearch {
    /// The files and folders below `cwd` whose names fit, the best first. `in_session` says whether
    /// a path lies in the folder of a session that the bridge knows.
    pub async fn search(
        &self,
        rules: &PathRules,
        in_session: impl Fn(&Path) -> bool + Send + 'static,
        params: FsSearchParams,
    ) -> Result<FsMatches> {
        let rules = rules.clone();
        let wanted = params.cwd;
        let cwd =
            blocking(move || rules.check(Path::new(&wanted), Purpose::Search, &in_session)).await?;
        let files = self.files(&cwd).await?;
        let limit = params.limit.unwrap_or(MATCHES).min(MATCHES_MAX) as usize;
        blocking(move || {
            let mut entries = files.find(&cwd, &params.query, limit);
            cut_to_frame(&mut entries);
            Ok(FsMatches {
                cwd: path_to_string(&cwd),
                entries,
                truncated: files.truncated,
            })
        })
        .await
    }

    async fn files(&self, cwd: &Path) -> Result<Arc<FileList>> {
        let mut lists = self.lists.lock().await;
        // A list that could not be made has left an empty place.
        lists.retain(|_, list| list.initialized() || Arc::strong_count(list) > 1);
        let list = lists.entry(cwd.into()).or_default().clone();
        drop(lists);
        let list = list.get_or_try_init(|| async {
            let list = FileList::read(cwd).await?;
            let (lists, cwd, end) = (self.lists.clone(), cwd.to_path_buf(), sleep(KEEP));
            tokio::spawn(async move {
                end.await;
                lists.lock().await.remove(&cwd);
            });
            Ok(Arc::new(list))
        });
        list.await.cloned()
    }
}

/// What lies below a folder. All paths are relative to it, with `/` on every system.
struct FileList {
    files: Vec<String>,
    folders: Vec<String>,
    /// There are more files than the list may hold.
    truncated: bool,
}

impl FileList {
    /// Git knows which files a person works on: it leaves out what the repository ignores.
    async fn read(cwd: &Path) -> Result<Self> {
        let (mut files, truncated) = match git_files(cwd).await {
            Some((files, truncated)) if !files.is_empty() => (files, truncated),
            _ => walked_files(cwd).await?,
        };
        files.sort_unstable();
        // Git names a file with a merge conflict once per side.
        files.dedup();
        let folders = folders_of(&files);
        Ok(Self {
            files,
            folders,
            truncated,
        })
    }

    fn find(&self, cwd: &Path, query: &str, limit: usize) -> Vec<FsMatch> {
        let query = query.trim().to_lowercase();
        let files = self.files.iter().map(|path| (false, path));
        let folders = self.folders.iter().map(|path| (true, path));
        let mut found: Vec<_> = files
            .chain(folders)
            .filter_map(|(is_folder, path)| {
                let fit = fit(&query, path)?;
                let hidden = path.starts_with('.') || path.contains("/.");
                let depth = path.matches('/').count();
                Some((fit, hidden, is_folder, depth, path.to_lowercase(), path))
            })
            .collect();
        found.sort_unstable();
        // The list can be older than the last change, and Git also lists files that were deleted.
        let entries = found.into_iter().filter_map(|(.., path)| {
            let kind = if fs::metadata(cwd.join(path)).ok()?.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            Some(FsMatch {
                name: name_of(path).to_string(),
                path: path.clone(),
                kind,
            })
        });
        entries.take(limit).collect()
    }
}

/// How well a name fits what the person typed. The order here is the order of the results.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// `main` is the whole name of `main.rs`.
    Name,
    /// `main` starts `mainWindow.swift`.
    Start,
    /// `main` starts a word of `test_main.py` and of `AppMain.kt`.
    Word,
    /// `main` is somewhere in `domain.rs`.
    Part,
    /// `main` is in a folder's name: `main/java/App.java`.
    Folder,
    /// The letters of `mscr` come in this order in `MainScreen.tsx`.
    Letters,
}

/// `query` is in lower case. One with a `/` is about the whole path.
fn fit(query: &str, path: &str) -> Option<Fit> {
    if query.is_empty() {
        return Some(Fit::Name);
    }
    let shown = if query.contains('/') {
        path
    } else {
        name_of(path)
    };
    let name = shown.to_lowercase();
    let stem = name.rsplit_once('.').map(|(stem, _)| stem);
    if name == query || stem == Some(query) {
        Some(Fit::Name)
    } else if name.starts_with(query) {
        Some(Fit::Start)
    } else if name.contains(query) {
        Some(if starts_a_word(shown, query) {
            Fit::Word
        } else {
            Fit::Part
        })
    } else if path.to_lowercase().contains(query) {
        Some(Fit::Folder)
    } else {
        let mut letters = name.chars();
        let in_order = query
            .chars()
            .all(|wanted| letters.any(|letter| letter == wanted));
        in_order.then_some(Fit::Letters)
    }
}

fn starts_a_word(name: &str, query: &str) -> bool {
    let mut before = 'a';
    name.char_indices().any(|(at, letter)| {
        let starts = !before.is_alphanumeric() || (before.is_lowercase() && letter.is_uppercase());
        before = letter;
        starts && name[at..].to_lowercase().starts_with(query)
    })
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Every folder that holds one of the files.
fn folders_of(files: &[String]) -> Vec<String> {
    let mut folders = HashSet::new();
    for file in files {
        let mut path = file.as_str();
        while let Some((folder, _)) = path.rsplit_once('/') {
            if !folders.insert(folder) {
                break;
            }
            path = folder;
        }
    }
    folders.into_iter().map(str::to_string).collect()
}

/// The tracked files, also those of submodules, and the new files that are not ignored. `None`
/// when `cwd` is in no repository or Git does not work here.
async fn git_files(cwd: &Path) -> Option<(Vec<String>, bool)> {
    let (tracked, new) = tokio::join!(
        git_ls_files(cwd, &["--cached", "--recurse-submodules"]),
        git_ls_files(cwd, &["--others", "--exclude-standard"]),
    );
    let ((mut files, tracked_cut), (new, new_cut)) = (tracked?, new?);
    files.extend(new);
    Some((files, tracked_cut || new_cut))
}

async fn git_ls_files(cwd: &Path, which: &[&str]) -> Option<(Vec<String>, bool)> {
    let mut git = quiet_program("git");
    git.arg("-C").arg(cwd);
    // A repository can name a program here that Git would start.
    git.args(["-c", "core.fsmonitor=false", "ls-files", "-z"])
        .args(which);
    git.env("GIT_OPTIONAL_LOCKS", "0");
    for inherited in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        git.env_remove(inherited);
    }
    let mut git = git.spawn().ok()?;
    let mut listed = Vec::new();
    let mut output = git.stdout.take()?.take(GIT_BYTES);
    let read = timeout(LIST_TIME, output.read_to_end(&mut listed)).await;
    let cut = !matches!(read, Ok(Ok(bytes)) if (bytes as u64) < GIT_BYTES);
    if !cut && !git.wait().await.ok()?.success() {
        return None;
    }
    let mut names: Vec<_> = listed.split(|byte| *byte == 0).collect();
    // What follows the last zero byte is nothing, or half a name.
    names.pop();
    // A name that is not Unicode cannot travel in JSON. A new repository inside this one is
    // listed as `name/`.
    let names = names
        .into_iter()
        .filter_map(|name| std::str::from_utf8(name).ok());
    let files = names.map(|name| name.trim_end_matches('/').to_string());
    Some((files.collect(), cut))
}

/// Without Git.
async fn walked_files(cwd: &Path) -> Result<(Vec<String>, bool)> {
    let folder = cwd.to_path_buf();
    let (found, mut files) = mpsc::channel(WALK_FILES);
    let walk = blocking(move || walk(&folder, &found).map_err(|error| closed(&folder, &error)));
    let cut = timeout(LIST_TIME, walk).await.unwrap_or(Ok(true))?;
    files.close();
    Ok((iter::from_fn(|| files.try_recv().ok()).collect(), cut))
}

/// The folders near the top come first: a person rather means a file there, and the walk may end
/// before it has seen all. Says whether it did.
fn walk(cwd: &Path, found: &mpsc::Sender<String>) -> io::Result<bool> {
    let mut folders = VecDeque::from([String::new()]);
    while let Some(folder) = folders.pop_front() {
        // The time is over.
        if found.is_closed() {
            return Ok(true);
        }
        let entries = match fs::read_dir(cwd.join(&folder)) {
            Ok(entries) => entries,
            Err(error) if folder.is_empty() => return Err(error),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let skipped = name.starts_with('.') || name == "node_modules";
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            // A link counts as a file here, so that the walk stays below `cwd` and ends.
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if found.try_send(path).is_err() {
                    return Ok(true);
                }
            } else if !skipped && !has_hidden_mark(&entry) {
                folders.push_back(path);
            }
        }
    }
    Ok(false)
}

/// `Library` on a Mac and `AppData` on Windows have no dot. The system marks them as hidden, and
/// they hold more files than the rest of a home folder.
#[cfg(any(target_os = "macos", windows))]
fn has_hidden_mark(folder: &fs::DirEntry) -> bool {
    #[cfg(target_os = "macos")]
    let mark = |facts| std::os::macos::fs::MetadataExt::st_flags(&facts) & libc::UF_HIDDEN;
    // FILE_ATTRIBUTE_HIDDEN
    #[cfg(windows)]
    let mark = |facts| std::os::windows::fs::MetadataExt::file_attributes(&facts) & 2;
    folder.metadata().is_ok_and(|facts| mark(facts) != 0)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn has_hidden_mark(_folder: &fs::DirEntry) -> bool {
    false
}

#[cfg(test)]
mod tests;
