use crate::core::{error::CoreError, model::ErrorCode};
use std::path::{Component, Path, PathBuf};

pub(crate) fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

pub(crate) fn contains_disallowed_control_chars(value: &str) -> bool {
    value
        .chars()
        .any(|char| matches!(char, ';' | '|' | '&' | '<' | '>' | '`'))
}

pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }

    normalized
}

/// What a path from an app is wanted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    SessionCwd,
    Git,
    Terminal,
    List,
    /// The names of all files below a folder.
    Search,
    ReadFile,
    Image,
    /// A message mentions it. The agent gets the path, so it may be a folder too.
    Attach,
}

impl Purpose {
    /// The other purposes want a folder.
    fn wants_file(self) -> bool {
        matches!(self, Self::ReadFile | Self::Image | Self::Attach)
    }

    /// It only looks at something. A session allows that for its own folder.
    fn only_looks(self) -> bool {
        self.wants_file() || self == Self::Search
    }

    fn fits(self, path: &Path) -> bool {
        let folder_fits = !self.wants_file() || self == Self::Attach;
        (self.wants_file() && path.is_file()) || (folder_fits && path.is_dir())
    }
}

/// The one rule for paths that come from outside the bridge. Every use of such a path goes through
/// `check` and then works with the path that it returns.
#[derive(Debug, Clone)]
pub struct PathRules {
    root: PathBuf,
    /// The operator lets apps leave `root`.
    outside_allowed: bool,
    /// Readable although they may lie outside `root`.
    uploads: PathBuf,
    /// Never sent to an app, whatever else allows it: tokens and the bridge's own files.
    private: Vec<PathBuf>,
}

impl PathRules {
    pub fn new(
        root: &Path,
        outside_allowed: bool,
        uploads: &Path,
        private: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        Self {
            root: real_path(root).unwrap_or_else(|_| normalize_path(root)),
            outside_allowed,
            uploads: real_path(uploads).unwrap_or_else(|_| normalize_path(uploads)),
            private: private
                .into_iter()
                .map(|path| real_path(&path).unwrap_or(path))
                .collect(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn outside_allowed(&self) -> bool {
        self.outside_allowed
    }

    /// The real path, with links followed, when `path` exists and may be used for `purpose`. A
    /// relative path starts at the root. `in_session` says whether a path lies in the folder of a
    /// session that the bridge knows; what lies there may be looked at.
    pub fn check(
        &self,
        path: &Path,
        purpose: Purpose,
        in_session: &dyn Fn(&Path) -> bool,
    ) -> Result<PathBuf, CoreError> {
        let wanted = self.root.join(path);
        let real = real_path(&wanted).ok();
        // Nobody learns whether something exists where they may not look, so for a path that does
        // not exist the nearest folder above it counts.
        let nearest = || wanted.ancestors().find_map(|up| real_path(up).ok());
        let place = real.clone().or_else(nearest).unwrap_or_default();
        let hidden = matches!(purpose, Purpose::ReadFile | Purpose::Image)
            && self
                .private
                .iter()
                .any(|private| place.starts_with(private));
        let inside = self.outside_allowed
            || place.starts_with(&self.root)
            || (purpose.only_looks() && (place.starts_with(&self.uploads) || in_session(&place)));
        if hidden || !inside {
            let shown = path.display();
            return Err(CoreError::new(
                ErrorCode::PathOutsideRoot,
                format!("The bridge does not give access to {shown}."),
            )
            .with(|data| {
                data.path = Some(shown.to_string());
                data.root = Some(path_to_string(&self.root));
            }));
        }
        match real {
            Some(real) if purpose.fits(&real) => Ok(real),
            Some(real) => Err(unfit(path, purpose, real.is_dir())),
            None => Err(missing(path, purpose)),
        }
    }
}

fn missing(path: &Path, purpose: Purpose) -> CoreError {
    let shown = path.display();
    let wanted = if purpose.wants_file() {
        "file"
    } else {
        "folder"
    };
    unusable(
        path,
        purpose,
        format!("The {wanted} {shown} does not exist."),
    )
}

/// It is there and allowed, but a file where a folder is wanted, or the other way round.
fn unfit(path: &Path, purpose: Purpose, is_folder: bool) -> CoreError {
    let shown = path.display();
    if is_folder {
        return CoreError::new(ErrorCode::InvalidParams, format!("{shown} is a folder."))
            .with(|data| data.field = Some("path".to_string()));
    }
    let wanted = if purpose.wants_file() {
        "file"
    } else {
        "folder"
    };
    unusable(path, purpose, format!("{shown} is not a {wanted}."))
}

fn unusable(path: &Path, purpose: Purpose, message: String) -> CoreError {
    let shown = Some(path_to_string(path));
    if purpose.wants_file() || purpose == Purpose::List {
        CoreError::new(ErrorCode::PathNotFound, message).with(|data| data.path = shown)
    } else {
        CoreError::new(ErrorCode::CwdInvalid, message).with(|data| data.cwd = shown)
    }
}

/// The path with all links followed. It exists.
pub(crate) fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(usual) = real.to_str().and_then(usual_form) {
        return Ok(PathBuf::from(usual));
    }
    Ok(real)
}

/// Windows answers `\\?\C:\work`, or `\\?\UNC\server\share` for a folder on the network. Git and Node
/// want `C:\work` and `\\server\share`.
#[cfg(any(windows, test))]
fn usual_form(path: &str) -> Option<String> {
    let path = path.strip_prefix(r"\\?\")?;
    Some(match path.strip_prefix(r"UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disallowed_control_character_detection_flags_shell_metacharacters() {
        assert!(!contains_disallowed_control_chars("git status"));
        assert!(contains_disallowed_control_chars("echo hi; ls"));
        assert!(contains_disallowed_control_chars("echo `whoami`"));
    }

    #[test]
    fn normalize_path_collapses_current_and_parent_components() {
        assert_eq!(
            normalize_path(Path::new("/tmp/./bridge/../repo/./main.rs")),
            PathBuf::from("/tmp/repo/main.rs")
        );
        assert_eq!(
            normalize_path(Path::new("a/b/../c/./d")),
            PathBuf::from("a/c/d")
        );
    }

    struct Computer {
        folder: tempfile::TempDir,
    }

    impl Computer {
        /// `work` is the root, `other` lies next to it.
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            for path in ["work/app", "work/private", "other", "uploads"] {
                std::fs::create_dir_all(folder.path().join(path)).unwrap();
            }
            for path in [
                "work/app/a.txt",
                "work/private/token",
                "other/b.txt",
                "uploads/c.png",
            ] {
                std::fs::write(folder.path().join(path), "x").unwrap();
            }
            Self { folder }
        }

        fn at(&self, path: &str) -> PathBuf {
            real_path(self.folder.path()).unwrap().join(path)
        }

        fn rules(&self, outside_allowed: bool) -> PathRules {
            PathRules::new(
                &self.at("work"),
                outside_allowed,
                &self.at("uploads"),
                [self.at("work/private")],
            )
        }

        fn code(&self, outside_allowed: bool, path: &str, purpose: Purpose) -> Option<ErrorCode> {
            let rules = self.rules(outside_allowed);
            let checked = rules.check(Path::new(path), purpose, &|_| false);
            checked.err().map(|error| error.code())
        }
    }

    #[test]
    fn a_relative_path_starts_at_the_root() {
        let computer = Computer::new();
        let checked = computer
            .rules(false)
            .check(Path::new("app"), Purpose::Git, &|_| false);
        assert_eq!(checked.unwrap(), computer.at("work/app"));
    }

    #[test]
    fn nothing_outside_the_root_unless_the_operator_allows_it() {
        let computer = Computer::new();
        let other = computer.at("other");
        for path in [other.to_str().unwrap(), "../other", "app/../../other"] {
            assert_eq!(
                computer.code(false, path, Purpose::Terminal),
                Some(ErrorCode::PathOutsideRoot)
            );
            assert_eq!(computer.code(true, path, Purpose::Terminal), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_lead_out_of_the_root() {
        let computer = Computer::new();
        std::os::unix::fs::symlink(computer.at("other"), computer.at("work/link")).unwrap();
        assert_eq!(
            computer.code(false, "link", Purpose::SessionCwd),
            Some(ErrorCode::PathOutsideRoot)
        );
        assert_eq!(
            computer.code(false, "link/b.txt", Purpose::ReadFile),
            Some(ErrorCode::PathOutsideRoot)
        );
    }

    #[test]
    fn a_session_opens_its_folder_for_reading_only() {
        let computer = Computer::new();
        let rules = computer.rules(false);
        let other = computer.at("other");
        let in_session = |path: &Path| path.starts_with(&other);
        let file = other.join("b.txt");
        assert!(rules.check(&file, Purpose::Attach, &in_session).is_ok());
        assert!(rules.check(&other, Purpose::Search, &in_session).is_ok());
        assert!(rules.check(&other, Purpose::List, &in_session).is_err());
        assert!(rules.check(&other, Purpose::Git, &in_session).is_err());
        let uploaded = computer.at("uploads/c.png");
        assert!(rules.check(&uploaded, Purpose::Image, &|_| false).is_ok());
    }

    #[test]
    fn private_files_are_never_sent_to_an_app() {
        let computer = Computer::new();
        for purpose in [Purpose::ReadFile, Purpose::Image] {
            assert_eq!(
                computer.code(true, "private/token", purpose),
                Some(ErrorCode::PathOutsideRoot)
            );
        }
    }

    #[test]
    fn a_path_that_does_not_fit_is_named() {
        let computer = Computer::new();
        for (path, purpose, code) in [
            ("gone", Purpose::SessionCwd, ErrorCode::CwdInvalid),
            ("gone", Purpose::List, ErrorCode::PathNotFound),
            ("gone", Purpose::Attach, ErrorCode::PathNotFound),
            ("app/a.txt", Purpose::Git, ErrorCode::CwdInvalid),
            ("app", Purpose::ReadFile, ErrorCode::InvalidParams),
            // Whether it exists and fits is only said about a path that is allowed.
            ("../other", Purpose::ReadFile, ErrorCode::PathOutsideRoot),
            ("../other/b.txt", Purpose::Git, ErrorCode::PathOutsideRoot),
            (
                "../other/gone/c",
                Purpose::ReadFile,
                ErrorCode::PathOutsideRoot,
            ),
            (
                "private/gone",
                Purpose::ReadFile,
                ErrorCode::PathOutsideRoot,
            ),
        ] {
            assert_eq!(computer.code(false, path, purpose), Some(code), "{path}");
        }
        #[cfg(unix)]
        for (purpose, code) in [
            (Purpose::Git, ErrorCode::CwdInvalid),
            (Purpose::ReadFile, ErrorCode::PathNotFound),
        ] {
            assert_eq!(computer.code(true, "/dev/null", purpose), Some(code));
        }
    }

    #[test]
    fn a_message_may_mention_a_folder() {
        assert_eq!(Computer::new().code(false, "app", Purpose::Attach), None);
    }

    #[test]
    fn other_programs_get_the_usual_form_of_a_windows_path() {
        for (path, usual) in [
            (r"\\?\C:\work\app", Some(r"C:\work\app")),
            (r"\\?\UNC\server\share\app", Some(r"\\server\share\app")),
            (r"C:\work", None),
        ] {
            assert_eq!(usual_form(path).as_deref(), usual);
        }
    }
}
