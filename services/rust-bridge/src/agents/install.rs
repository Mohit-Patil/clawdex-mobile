//! The files of the adapters, in `~/.clawdex/agents`.

use crate::state_dir::replace_file;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Writes an adapter that is part of the bridge program to `folder`, unless it is there already.
/// The check compares the content: an earlier write may have been cut off, and nobody else may
/// have changed the file.
pub fn ensure_embedded(content: &[u8], name: &str, folder: &Path) -> io::Result<PathBuf> {
    let path = folder.join(name);
    if !fs::read(&path).is_ok_and(|there| there == content) {
        fs::create_dir_all(folder)?;
        replace_file(&path, content)?;
    }
    Ok(path)
}

/// The program of an adapter that `clawdex agents install` put into `folder`. Every version has a
/// folder of its own there, which appears when it is complete.
pub fn find_installed(package: &str, version: &str, folder: &Path) -> Option<PathBuf> {
    let name = package.rsplit('/').next()?;
    let mut program = folder.join(format!("{name}-{version}"));
    program.push("node_modules");
    program.extend(package.split('/'));
    program.extend(["dist", "index.js"]);
    program.is_file().then_some(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_adapter_is_written_once_and_repaired() {
        let folder = tempfile::tempdir().unwrap();
        let agents = folder.path().join(".clawdex").join("agents");
        let ensure = || ensure_embedded(b"adapter", "adapter-1.0.0.mjs", &agents).unwrap();

        let path = ensure();
        assert_eq!(path, agents.join("adapter-1.0.0.mjs"));
        assert_eq!(fs::read(&path).unwrap(), b"adapter");

        let written = fs::metadata(&path).unwrap().modified().unwrap();
        ensure();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);

        for broken in ["adap", "adapteR", ""] {
            fs::write(&path, broken).unwrap();
            ensure();
            assert_eq!(fs::read(&path).unwrap(), b"adapter", "{broken:?}");
        }
        assert_eq!(fs::read_dir(&agents).unwrap().count(), 1);
    }

    #[test]
    fn an_adapter_is_installed_when_its_program_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let find = |version| find_installed("@example/some-acp", version, folder.path());
        let dist = folder
            .path()
            .join("some-acp-1.2.0/node_modules/@example/some-acp/dist");
        fs::create_dir_all(&dist).unwrap();
        assert_eq!(find("1.2.0"), None);

        fs::write(dist.join("index.js"), "").unwrap();
        assert_eq!(find("1.2.0"), Some(dist.join("index.js")));
        assert_eq!(find("1.3.0"), None);
    }
}
