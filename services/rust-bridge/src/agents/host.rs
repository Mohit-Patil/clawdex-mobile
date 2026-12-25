//! The programs of this computer: where they are, and what they answer.

use super::{
    catalog::{program_folders, Program, Version},
    Env,
};
use crate::acp::{
    process::{command, Group, Launch},
    profile::{profile, AgentProfile},
};
use std::{
    env::{join_paths, split_paths},
    ffi::{OsStr, OsString},
    future::Future,
    io,
    mem::forget,
    path::{self, Path, PathBuf},
    pin::pin,
    process::Stdio,
    time::Duration,
};
use tokio::{
    fs,
    io::AsyncReadExt,
    select,
    time::{sleep, timeout},
};

/// How long a program may take to tell its version, and a shell to tell its PATH.
const LIMIT: Duration = Duration::from_secs(5);

/// How long the rest of the output may take when the program itself has ended.
const REST: Duration = Duration::from_millis(100);

/// More than either of them prints.
const MAX_OUTPUT: u64 = 256 * 1024;

/// Windows runs only files with one of these. On Unix a file has a mark that says so.
const EXTENSIONS: &[&str] = if cfg!(windows) {
    &["com", "exe", "bat", "cmd"]
} else {
    &[]
};

/// This computer, as the agents see it.
pub struct Host {
    pub(super) env: Env,
    /// Where programs are looked for. It is also the PATH of the agents, so that they find what the
    /// person's terminal finds.
    path: OsString,
    /// The folder in which the agents are started.
    workdir: PathBuf,
}

impl Host {
    /// Asks the person's shell for its PATH, which can take a few seconds. A new one asks again.
    pub async fn new(env: Env, workdir: PathBuf) -> Self {
        let shell = shell_path(&env).await;
        Self {
            path: search_path(&env, &shell.unwrap_or_default()),
            env,
            workdir,
        }
    }

    /// The full path of a program. Windows needs it for one that is a script.
    pub(super) async fn find(&self, program: &Program) -> Option<PathBuf> {
        let name = match program {
            Program::Usual(name) => OsStr::new(name),
            Program::Set(setting) => &setting.value,
        };
        let places: Vec<PathBuf> = if name.to_string_lossy().contains(path::is_separator) {
            // The agents run in another folder than the bridge.
            path::absolute(name).into_iter().collect()
        } else {
            let folders = split_paths(&self.path);
            folders.map(|folder| folder.join(name)).collect()
        };
        let files = places.iter().flat_map(|it| with_extensions(it, EXTENSIONS));
        for file in files {
            if can_run(&file).await {
                return Some(file);
            }
        }
        None
    }

    /// What a program answers when it is asked for its version. It is asked where the agents run,
    /// because version managers choose by the folder.
    pub(super) async fn version(
        &self,
        program: &Path,
        env: &[(String, String)],
        profile: &AgentProfile,
    ) -> Option<Version> {
        let args = vec!["--version".to_string()];
        let launch = self.launch(program.to_path_buf(), args, env.to_vec());
        match output_of(&launch, profile, &self.env, sleep(LIMIT)).await {
            Ok(output) => Version::find(&output),
            Err(error) => {
                eprintln!("cannot run {}: {error}", program.display());
                None
            }
        }
    }

    pub(super) fn launch(
        &self,
        program: PathBuf,
        args: Vec<String>,
        env: Vec<(String, String)>,
    ) -> Launch {
        // Before the agent's own variables, which may hold another PATH.
        let path = ("PATH".to_string(), self.path.to_string_lossy().into_owned());
        Launch {
            program,
            args,
            env: [path].into_iter().chain(env).collect(),
            cwd: self.workdir.clone(),
        }
    }
}

/// The files that run when a person types this. Without extensions that is the file itself.
fn with_extensions(path: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let own = path.extension().unwrap_or_default();
    if extensions.is_empty() || extensions.iter().any(|one| own.eq_ignore_ascii_case(one)) {
        return vec![path.to_path_buf()];
    }
    let with = |extension| {
        let mut file = path.as_os_str().to_os_string();
        file.push(format!(".{extension}"));
        PathBuf::from(file)
    };
    extensions.iter().map(with).collect()
}

async fn can_run(file: &Path) -> bool {
    let Ok(metadata) = fs::metadata(file).await else {
        return false;
    };
    #[cfg(unix)]
    let marked = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 != 0;
    #[cfg(windows)]
    let marked = true;
    marked && metadata.is_file()
}

/// The folders in the order in which they win: those that only the bridge was started with, because
/// somebody chose them for it, then those of the person's terminal, and at last those of installers.
fn search_path(env: &Env, shell: &OsStr) -> OsString {
    let own = split_paths(env.get("PATH").unwrap_or_default());
    let shell: Vec<PathBuf> = split_paths(shell).collect();
    let chosen = own.filter(|folder| !shell.contains(folder));
    let all = chosen.chain(shell.iter().cloned());
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in all.chain(program_folders(env)) {
        // A relative folder is another one for the agents. A name with a colon cannot stand in a
        // PATH.
        if folder.is_absolute() && join_paths([&folder]).is_ok() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    join_paths(folders).unwrap_or_default()
}

/// The PATH of a new terminal window. A bridge that was started as a service has a short one:
/// Homebrew and version managers add their folders in the start files of the shell. Such files may
/// print greetings, so the PATH stands between two marks.
async fn shell_path(env: &Env) -> Option<OsString> {
    if cfg!(windows) {
        return None;
    }
    const BEGIN: &str = "__CLAWDEX_PATH_BEGIN__\n";
    const END: &str = "\n__CLAWDEX_PATH_END__";
    let shell = PathBuf::from(env.get("SHELL").unwrap_or("/bin/sh".as_ref()));
    let launch = Launch {
        program: shell.clone(),
        args: vec![
            // Version managers write into the file for interactive shells.
            "-ilc".to_string(),
            format!("printf '\\n{BEGIN}%s{END}\\n' \"$PATH\""),
        ],
        // Not the one of the bridge, which would mix with what the start files add.
        env: vec![(
            "PATH".to_string(),
            "/usr/bin:/bin:/usr/sbin:/sbin".to_string(),
        )],
        cwd: env.home().to_path_buf(),
    };
    let output = output_of(&launch, profile("generic"), env, sleep(LIMIT)).await;
    let path = output.map(|output| {
        let (_, path) = output.split_once(BEGIN)?;
        Some(OsString::from(path.split_once(END)?.0))
    });
    match path {
        Ok(Some(path)) => return Some(path),
        Ok(None) => eprintln!("{} does not tell its PATH", shell.display()),
        Err(error) => eprintln!("cannot run {}: {error}", shell.display()),
    }
    None
}

/// What a program prints until it ends or until `limit`. It is killed then, together with
/// everything that it started. The same happens when nobody waits for this any more.
async fn output_of(
    launch: &Launch,
    profile: &AgentProfile,
    env: &Env,
    limit: impl Future<Output = ()>,
) -> io::Result<String> {
    let mut command = command(launch, profile, env.variables());
    let (mut child, group) = Group::spawn(command.stdin(Stdio::null()).stderr(Stdio::null()))?;
    let stdout = child.stdout.take();
    let stdout = stdout.ok_or_else(|| io::Error::other("it has no output"))?;
    let mut output = Vec::new();
    let read = async {
        let mut start = stdout.take(MAX_OUTPUT);
        while start.read_buf(&mut output).await? > 0 {}
        io::Result::Ok(())
    };
    let to_the_end = async {
        let mut read = pin!(read);
        select! {
            all = &mut read => {
                all?;
                child.wait().await?;
            }
            ended = child.wait() => {
                ended?;
                // Something in the background can keep the output open as long as it runs.
                if let Ok(all) = timeout(REST, read).await {
                    all?;
                }
            }
        }
        io::Result::Ok(())
    };
    select! {
        // What was printed before the limit counts.
        biased;
        ended = to_the_end => {
            ended?;
            // Start files of a shell leave work in the background that must not be cut off, like
            // an update. On Windows a group would stay open until the bridge ends.
            if cfg!(unix) {
                forget(group);
            }
        }
        _ = limit => {}
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::agents::catalog::Setting;
    use std::fs;
    use tempfile::TempDir;

    impl Host {
        /// A computer with this PATH and no login shell.
        pub fn with_path(env: Env, path: impl Into<OsString>, workdir: PathBuf) -> Self {
            Self {
                env,
                path: path.into(),
                workdir,
            }
        }
    }

    /// Writes a program. A file that this process had open for writing could not be started while
    /// another test starts a program, so the system's shell writes it.
    #[cfg(unix)]
    pub fn script(path: &Path, line: &str) -> PathBuf {
        let write = r#"printf '#!/bin/sh\n%s\n' "$2" >"$1" && chmod 755 "$1""#;
        let mut shell = std::process::Command::new("/bin/sh");
        shell.args(["-c", write, "sh"]).arg(path).arg(line);
        assert!(shell.status().unwrap().success());
        path.to_path_buf()
    }

    #[cfg(windows)]
    pub fn script(path: &Path, line: &str) -> PathBuf {
        let path = path.with_extension("cmd");
        fs::write(&path, format!("@{line}\r\n")).unwrap();
        path
    }

    fn env_in(home: &TempDir, others: &[(&str, &OsStr)]) -> Env {
        let home = ["HOME", "USERPROFILE"].map(|name| (name, home.path().as_os_str()));
        Env::new(home.iter().chain(others).copied()).unwrap()
    }

    #[tokio::test]
    async fn the_first_program_on_the_path_that_runs_is_taken() {
        let home = tempfile::tempdir().unwrap();
        let folders = ["none", "folder", "text", "first", "second"].map(|name| {
            let folder = home.path().join(name);
            fs::create_dir(&folder).unwrap();
            folder
        });
        fs::create_dir(folders[1].join("tool")).unwrap();
        // On Unix it may not be run; Windows does not run a file without an extension.
        fs::write(folders[2].join("tool"), "").unwrap();
        let first = script(&folders[3].join("tool"), "echo 1");
        script(&folders[4].join("tool"), "echo 2");
        let path = join_paths(&folders).unwrap();
        let host = Host::with_path(env_in(&home, &[]), path, home.path().into());

        let found = host.find(&Program::Usual("tool")).await;
        assert_eq!(found.as_ref(), Some(&first));
        assert_eq!(host.find(&Program::Usual("tools")).await, None);

        let set = |value: &Path| {
            Program::Set(Setting {
                value: value.into(),
                place: String::new(),
            })
        };
        assert_eq!(host.find(&set(&first)).await, Some(first.clone()));
        // Windows adds the extension to a path, too.
        assert_eq!(host.find(&set(&folders[3].join("tool"))).await, Some(first));
        assert_eq!(host.find(&set(&folders[1].join("tool"))).await, None);
    }

    #[test]
    fn windows_adds_an_extension_to_a_name_without_one() {
        let extensions = ["com", "exe", "bat", "cmd"];
        let files = |name: &str| {
            let files = with_extensions(Path::new(name), &extensions).into_iter();
            files.map(|file| file.into_os_string().into_string().unwrap())
        };
        let all = |name| files(name).collect::<Vec<_>>().join(" ");
        assert_eq!(all("codex"), "codex.com codex.exe codex.bat codex.cmd");
        assert_eq!(all("codex.CMD"), "codex.CMD");
        assert_eq!(all("v1.2"), "v1.2.com v1.2.exe v1.2.bat v1.2.cmd");
        assert_eq!(
            with_extensions(Path::new("codex"), &[]),
            [Path::new("codex")]
        );
    }

    #[test]
    fn the_order_of_the_path_is_the_one_of_the_terminal() {
        let home = tempfile::tempdir().unwrap();
        let path = |names: &str| {
            let names = names.split_whitespace();
            join_paths(names.map(|name| match name {
                "relative" => name.into(),
                _ => home.path().join(name),
            }))
            .unwrap()
        };
        for (bridge, shell, expected) in [
            // Started as a service, or by the menu app.
            ("usr system", "brew usr system", "brew usr system"),
            // Started in a terminal with an activated environment.
            ("venv brew usr", "brew usr system", "venv brew usr system"),
            // The shell told nothing.
            ("usr relative system usr", "", "usr system"),
        ] {
            let env = env_in(&home, &[("PATH", &path(bridge))]);
            let found = search_path(&env, &path(shell));
            let found: Vec<_> = split_paths(&found).collect();
            let expected: Vec<_> = split_paths(&path(expected)).collect();
            let (terminal, installers) = found.split_at(expected.len());
            assert_eq!(terminal, expected);
            assert_eq!(installers, program_folders(&env));
        }
    }

    /// Windows has no login shell: a service gets the PATH of the person there.
    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::{ffi::CString, future::pending, io::Write, os::unix::ffi::OsStrExt};
        use tokio::{fs::File, join};

        #[tokio::test]
        async fn a_greeting_of_the_shell_does_not_get_into_the_path() {
            let home = tempfile::tempdir().unwrap();
            let start_file = "echo Welcome back
                PATH=\"$HOME/tools:$PATH\"
                export PATH
                echo \"$PATH\"";
            fs::write(home.path().join(".profile"), start_file).unwrap();
            let env = env_in(
                &home,
                &[
                    ("SHELL", "/bin/sh".as_ref()),
                    ("PATH", "/only/the/bridge:/usr/bin".as_ref()),
                ],
            );
            let tools = home.path().join("tools");
            let path = shell_path(&env).await.unwrap();
            let folders: Vec<_> = split_paths(&path).collect();
            assert_eq!(folders[0], tools);
            assert!(folders.contains(&"/usr/bin".into()), "{path:?}");
            assert!(folders.iter().all(|it| it.is_absolute()), "{path:?}");

            let host = Host::new(env, home.path().to_path_buf()).await;
            let folders: Vec<_> = split_paths(&host.path).take(2).collect();
            assert_eq!(folders, [Path::new("/only/the/bridge"), &tools]);
        }

        #[tokio::test]
        async fn a_shell_that_does_not_work_is_done_without() {
            let home = tempfile::tempdir().unwrap();
            for shell in ["/bin/false", "/no/shell"] {
                let env = env_in(&home, &[("SHELL", shell.as_ref())]);
                assert_eq!(shell_path(&env).await, None);
            }
        }

        /// A program that writes to the pipe `alive`, and what it is run with.
        struct Script {
            home: TempDir,
            env: Env,
            launch: Launch,
        }

        impl Script {
            fn new(line: &str) -> Self {
                let home = tempfile::tempdir().unwrap();
                for pipe in ["alive", "go"] {
                    let path = CString::new(home.path().join(pipe).as_os_str().as_bytes()).unwrap();
                    // SAFETY: a plain system call with a string that ends in a zero.
                    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
                }
                Self {
                    env: env_in(&home, &[("PATH", "/usr/bin:/bin".as_ref())]),
                    launch: Launch {
                        program: script(&home.path().join("program"), line),
                        args: Vec::new(),
                        env: Vec::new(),
                        cwd: home.path().to_path_buf(),
                    },
                    home,
                }
            }

            /// It starts another program and does not end. Both keep the pipe open while they live.
            fn endless() -> Self {
                Self::new("echo early; exec 3>alive; echo started >&3; sleep 60 & wait")
            }

            async fn run(&self, limit: impl Future<Output = ()>) -> io::Result<String> {
                output_of(&self.launch, profile("generic"), &self.env, limit).await
            }

            /// The other end of the pipe, when the program has said that it runs.
            async fn started(&self) -> File {
                let mut pipe = File::open(self.home.path().join("alive")).await.unwrap();
                pipe.read_exact(&mut [0; 8]).await.unwrap();
                pipe
            }
        }

        /// What is written until nobody can write any more.
        async fn rest(mut pipe: File) -> String {
            let mut rest = String::new();
            pipe.read_to_string(&mut rest).await.unwrap();
            rest
        }

        #[tokio::test]
        async fn a_program_that_does_not_end_is_killed_with_all_that_it_started() {
            let endless = Script::endless();
            let mut pipe = None;
            let limit = async { pipe = Some(endless.started().await) };
            assert_eq!(endless.run(limit).await.unwrap(), "early\n");
            assert_eq!(rest(pipe.unwrap()).await, "");
        }

        #[tokio::test]
        async fn nothing_runs_on_when_nobody_waits_for_it() {
            let endless = Script::endless();
            let pipe = select! {
                _ = endless.run(pending()) => None,
                pipe = endless.started() => Some(pipe),
            };
            assert_eq!(rest(pipe.unwrap()).await, "");
        }

        #[tokio::test]
        async fn work_in_the_background_is_neither_waited_for_nor_cut_off() {
            let script = Script::new(
                "echo early
                (exec 3>alive; echo started >&3; read line <go; echo finished >&3) &",
            );
            let (output, pipe) = join!(script.run(sleep(LIMIT)), script.started());
            assert_eq!(output.unwrap(), "early\n");

            // Opened for both, because opening it for writing alone waits for somebody who reads.
            let mut go = fs::File::options();
            let go = go
                .read(true)
                .write(true)
                .open(script.home.path().join("go"));
            let mut go = go.unwrap();
            go.write_all(b"\n").unwrap();
            assert_eq!(rest(pipe).await, "finished\n");
        }
    }
}
