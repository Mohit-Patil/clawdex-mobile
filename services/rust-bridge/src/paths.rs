use crate::core::{error::CoreError, model::ErrorCode};
use crate::*;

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
    ReadFile,
    Image,
    Attach,
}

impl Purpose {
    /// The other purposes need a folder.
    fn is_file(self) -> bool {
        matches!(self, Self::ReadFile | Self::Image | Self::Attach)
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
    /// session that the bridge knows; such files may be read.
    pub fn check(
        &self,
        path: &Path,
        purpose: Purpose,
        in_session: &dyn Fn(&Path) -> bool,
    ) -> Result<PathBuf, CoreError> {
        let real = real_path(&self.root.join(path)).map_err(|_| missing(path, purpose))?;
        let fits = if purpose.is_file() {
            real.is_file()
        } else {
            real.is_dir()
        };
        if !fits {
            return Err(missing(path, purpose));
        }
        let hidden = matches!(purpose, Purpose::ReadFile | Purpose::Image)
            && self.private.iter().any(|private| real.starts_with(private));
        let inside = self.outside_allowed
            || real.starts_with(&self.root)
            || (purpose.is_file() && (real.starts_with(&self.uploads) || in_session(&real)));
        if inside && !hidden {
            return Ok(real);
        }
        let shown = path.display();
        Err(CoreError::new(
            ErrorCode::PathOutsideRoot,
            format!("The bridge does not give access to {shown}."),
        )
        .with(|data| {
            data.path = Some(shown.to_string());
            data.root = Some(path_to_string(&self.root));
        }))
    }
}

fn missing(path: &Path, purpose: Purpose) -> CoreError {
    let shown = path_to_string(path);
    match purpose {
        Purpose::SessionCwd | Purpose::Git | Purpose::Terminal => CoreError::new(
            ErrorCode::CwdInvalid,
            format!("The folder {shown} does not exist."),
        )
        .with(|data| data.cwd = Some(shown)),
        Purpose::List => CoreError::new(
            ErrorCode::PathNotFound,
            format!("The folder {shown} does not exist."),
        )
        .with(|data| data.path = Some(shown)),
        Purpose::ReadFile | Purpose::Image | Purpose::Attach => CoreError::new(
            ErrorCode::PathNotFound,
            format!("The file {shown} does not exist."),
        )
        .with(|data| data.path = Some(shown)),
    }
}

/// The path with all links followed. It exists.
pub(crate) fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    // Windows answers `\\?\C:\work`, which Git and Node do not accept.
    #[cfg(windows)]
    if let Some(drive) = real.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        if !drive.starts_with("UNC") {
            return Ok(PathBuf::from(drive));
        }
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_missing_path_is_named() {
        let computer = Computer::new();
        assert_eq!(
            computer.code(false, "gone", Purpose::SessionCwd),
            Some(ErrorCode::CwdInvalid)
        );
        assert_eq!(
            computer.code(false, "app/a.txt", Purpose::Git),
            Some(ErrorCode::CwdInvalid)
        );
        assert_eq!(
            computer.code(false, "app", Purpose::ReadFile),
            Some(ErrorCode::PathNotFound)
        );
        #[cfg(unix)]
        assert_eq!(
            computer.code(true, "/dev/null", Purpose::Git),
            Some(ErrorCode::CwdInvalid)
        );
        assert_eq!(
            computer.code(false, "gone", Purpose::List),
            Some(ErrorCode::PathNotFound)
        );
    }
}
