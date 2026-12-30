//! Commands that a person typed in an app (docs/bridge-protocol.md, section 8.9).
#![cfg(unix)]

use codex_rust_bridge::{
    core::{
        error::Result,
        model::{ErrorCode, ExecParams, ExecResult},
    },
    paths::PathRules,
    services::terminal::Terminal,
};
use futures_util::future::join_all;
use std::{fs, io::Read, path::PathBuf, process::Command, thread, time::Duration};
use tempfile::TempDir;
use tokio::{
    join,
    sync::oneshot,
    time::{self, Instant},
};

/// A bridge whose operator allows every command.
struct Computer {
    terminal: Terminal,
    root: PathBuf,
    _folder: TempDir,
}

impl Computer {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        Self {
            terminal: Terminal::new(true, ["*".to_string()]),
            root: folder.path().canonicalize().unwrap(),
            _folder: folder,
        }
    }

    /// The operator set this list of commands.
    fn allowing(commands: &[&str]) -> Self {
        let commands = commands.iter().map(|command| command.to_string());
        Self {
            terminal: Terminal::new(true, commands),
            ..Self::new()
        }
    }

    async fn exec(&self, command: &str) -> Result<ExecResult> {
        self.exec_with(command, None, None).await
    }

    async fn exec_with(
        &self,
        command: &str,
        cwd: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<ExecResult> {
        let rules = PathRules::new(&self.root, false, &self.root, []);
        let params = ExecParams {
            command: command.to_string(),
            cwd: cwd.map(str::to_string),
            timeout_ms,
        };
        self.terminal.exec(&rules, &params).await
    }
}

#[tokio::test]
async fn a_command_runs_in_the_root_or_in_a_folder() {
    let computer = Computer::allowing(&["pwd"]);
    let sub = computer.root.join("sub ");
    fs::create_dir(&sub).unwrap();
    for (cwd, folder) in [
        (None, &computer.root),
        (Some(""), &computer.root),
        (Some("sub "), &sub),
    ] {
        let result = computer.exec_with(" pwd ", cwd, None).await.unwrap();
        let folder = folder.to_str().unwrap();
        assert_eq!(
            (result.command.as_str(), result.cwd.as_str()),
            ("pwd", folder)
        );
        assert_eq!(
            (result.code, result.stdout),
            (Some(0), format!("{folder}\n"))
        );
        assert_eq!((result.stderr.as_str(), result.timed_out), ("", false));
        assert!(!result.stdout_truncated && !result.stderr_truncated);
    }
    let refused = |cwd| computer.exec_with("pwd", Some(cwd), None);
    let error = refused("missing").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::CwdInvalid);
    let error = refused("/").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::PathOutsideRoot);
}

#[tokio::test]
async fn a_command_that_fails_has_a_result() {
    let computer = Computer::new();
    let result = computer.exec("cat 'two words' missing").await.unwrap();
    // 1 on most systems, 2 on Ubuntu 26.04.
    assert!(result.code.is_some_and(|code| code > 0) && result.stdout.is_empty());
    assert!(result.stderr.contains("two words") && result.stderr.contains("missing"));
    let error = computer.exec("no-such-program").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::PathNotFound);
    assert_eq!(
        error.message,
        "The program no-such-program was not found on this computer."
    );
}

#[tokio::test]
async fn the_operator_decides_what_may_run() {
    let computer = Computer::new();
    let off = Terminal::new(false, ["*".to_string()]);
    let off = Computer {
        terminal: off,
        ..Computer::new()
    };
    let error = off.exec("pwd").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::TerminalDisabled);
    assert_eq!(
        error.message,
        "Terminal commands are turned off on this bridge."
    );

    assert!(computer.exec("true").await.is_ok());
    assert!(Computer::allowing(&["true"]).exec("true").await.is_ok());

    // An empty list means the usual commands, not all of them.
    for usual in [
        Computer::allowing(&[]),
        Computer::allowing(&["pwd", "ls", "cat", "git"]),
    ] {
        for command in ["pwd", "ls", "cat /dev/null", "git --version"] {
            assert_eq!(usual.exec(command).await.unwrap().code, Some(0));
        }
        fs::write(usual.root.join("a.txt"), "x").unwrap();
        let error = usual.exec("rm a.txt").await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::CommandNotAllowed);
        assert_eq!(
            error.message,
            "The command \"rm\" is not on this bridge's allow-list."
        );
        assert_eq!(error.data.command.as_deref(), Some("rm"));
        assert_eq!(error.data.allowed.unwrap(), ["cat", "git", "ls", "pwd"]);
        assert!(usual.root.join("a.txt").exists());
    }
}

#[tokio::test]
async fn a_command_is_not_for_a_shell() {
    let computer = Computer::new();
    fs::write(computer.root.join("a.txt"), "x").unwrap();
    let commands = [
        "ls; rm a.txt",
        "ls | cat",
        "true && rm a.txt",
        "cat <a.txt",
        "ls >a.txt",
        "echo `rm a.txt`",
        "cat 'a.txt",
    ];
    for command in commands {
        let error = computer.exec(command).await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::CommandNotAllowed, "{command}");
    }
    assert_eq!(
        computer.exec("echo $HOME *").await.unwrap().stdout,
        "$HOME *\n"
    );
    assert_eq!(fs::read(computer.root.join("a.txt")).unwrap(), b"x");
    let error = computer.exec("  ").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidParams);
    assert_eq!(error.data.field.as_deref(), Some("command"));
}

#[tokio::test]
async fn a_long_output_keeps_its_end() {
    let computer = Computer::new();
    let write = |name: &str, text: &str| fs::write(computer.root.join(name), text).unwrap();
    write("both", "cat \"$1\"; cat \"$1\" >&2");
    for (bytes, is_cut) in [(65_536, false), (65_537, true)] {
        write("x.txt", &"x".repeat(bytes));
        let result = computer.exec("sh both x.txt").await.unwrap();
        for (text, truncated) in [
            (result.stdout, result.stdout_truncated),
            (result.stderr, result.stderr_truncated),
        ] {
            assert_eq!((text.len(), truncated), (65_536, is_cut));
        }
    }

    // Two bytes for each character, and one byte more than there is room for.
    write("long.txt", &format!("{}x", "é".repeat(100_000)));
    let result = computer.exec("cat long.txt missing.txt").await.unwrap();
    assert_eq!(result.stdout, format!("{}x", "é".repeat(32_767)));
    assert!(result.stdout_truncated && !result.stderr_truncated);
}

/// An escape takes six bytes in the answer, and the command is a part of it, too.
#[tokio::test]
async fn an_answer_fits_one_frame() {
    let computer = Computer::new();
    let write = |name: &str, text: &str| fs::write(computer.root.join(name), text).unwrap();
    write("escapes.txt", &"\u{1b}".repeat(300_000));
    write("both", "cat escapes.txt; cat escapes.txt >&2");
    for command in ["sh both", &format!("sh both {}", "\\\\".repeat(40_000))] {
        let result = computer.exec(command).await.unwrap();
        assert!(result.stdout_truncated && result.stderr_truncated);
        assert_eq!(result.stdout.len(), result.stderr.len());
        let size = serde_json::to_vec(&result).unwrap().len();
        assert!((200_000..262_144).contains(&size), "{size}");
    }
}

/// A command that asks a person for something has to fail instead of waiting.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_command_has_no_terminal() {
    let result = Computer::new().exec("cat /proc/self/stat").await.unwrap();
    let fields: Vec<&str> = result.stdout.split(' ').collect();
    let (process, session, terminal) = (fields[0], fields[5], fields[6]);
    assert_eq!((session, terminal), (process, "0"));
}

#[tokio::test]
async fn out_of_time_a_command_ends_with_all_that_it_started() {
    let computer = Computer::new();
    let pipe = computer.root.join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    // Both sleeps hold the pipe open, and none of the three listens to a polite request.
    let script = "trap '' TERM; echo begun; exec 3>pipe; sleep 1000 & sleep 1000";
    fs::write(computer.root.join("script"), script).unwrap();
    let (opened, has_begun) = oneshot::channel();
    let (closed, has_ended) = oneshot::channel();
    thread::spawn(move || {
        let mut pipe = fs::File::open(pipe).unwrap();
        let _ = opened.send(());
        let _ = closed.send(pipe.read_to_end(&mut Vec::new()).unwrap());
    });
    let clock_jumps = async {
        has_begun.await.unwrap();
        // From here on, the clock jumps to the next limit whenever nothing else happens.
        time::pause();
    };
    let (result, ()) = join!(computer.exec("sh script"), clock_jumps);
    time::resume();
    let result = result.unwrap();
    assert_eq!((result.code, result.timed_out), (None, true));
    assert_eq!(result.stdout, "begun\n");
    let has_ended = time::timeout(Duration::from_secs(20), has_ended).await;
    assert_eq!(has_ended.unwrap().unwrap(), 0);
}

/// The clock jumps to the next limit, because nothing else happens.
#[tokio::test(start_paused = true)]
async fn the_time_of_a_command_has_limits() {
    let computer = Computer::new();
    for (timeout_ms, seconds) in [(None, 30), (Some(5_000), 5), (Some(10_000_000), 120)] {
        let result = computer
            .exec_with("sleep 1000", None, timeout_ms)
            .await
            .unwrap();
        assert!(result.timed_out);
        let took = result.duration_ms / 1_000;
        assert!((seconds..seconds + 5).contains(&took), "{took} seconds");
    }
}

#[tokio::test(start_paused = true)]
async fn at_most_four_commands_run_at_once() {
    let computer = Computer::new();
    let started = Instant::now();
    let all = (0..5).map(|_| computer.exec_with("sleep 1000", None, Some(10_000)));
    assert!(join_all(all)
        .await
        .into_iter()
        .all(|result| result.unwrap().timed_out));
    let took = started.elapsed().as_secs();
    assert!((20..30).contains(&took), "{took} seconds");
}
