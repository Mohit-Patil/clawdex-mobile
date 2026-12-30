//! Runs a command that a person typed in an app (docs/bridge-protocol.md, section 8.9).

use super::{
    legacy,
    program::{self, Ended, Keep},
    text::{last_parts, ROOM},
};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{ErrorCode, ExecParams, ExecResult},
    },
    cut,
    legacy::protocol::{TerminalExecRequest, TerminalExecResponse},
    paths::{contains_disallowed_control_chars, PathRules, Purpose},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{process::Command, sync::Semaphore, time::Instant};

/// What an app may run when the operator names no commands.
const USUAL_COMMANDS: [&str; 4] = ["pwd", "ls", "cat", "git"];

/// Commands that run at the same time. Others wait.
const AT_ONCE: usize = 4;

/// How much an app gets of each output.
const OUTPUT: usize = 64 * 1024;

/// The gate that the operator set for commands.
pub struct Terminal {
    enabled: bool,
    /// Sorted. `*` stands for every command.
    allowed: Vec<String>,
    places: Semaphore,
}

/// A command that has ended.
struct Run {
    command: String,
    cwd: String,
    ended: Ended,
    duration_ms: u64,
}

impl Terminal {
    /// An empty list of `commands` means the usual ones.
    pub fn new(enabled: bool, commands: impl IntoIterator<Item = String>) -> Self {
        let mut allowed: Vec<String> = commands.into_iter().collect();
        if allowed.is_empty() {
            allowed.extend(USUAL_COMMANDS.map(str::to_string));
        }
        allowed.sort();
        Self {
            enabled,
            allowed,
            places: Semaphore::new(AT_ONCE),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub async fn exec(&self, rules: &PathRules, params: &ExecParams) -> Result<ExecResult> {
        let run = self.run(rules, params, Keep::Last(OUTPUT)).await?;
        let (out, err) = (run.ended.stdout.text(), run.ended.stderr.text());
        let room = ROOM.saturating_sub(cut::encoded_len(&run.command));
        let [stdout, stderr] = last_parts(&out, &err, OUTPUT, room);
        Ok(ExecResult {
            command: run.command,
            cwd: run.cwd,
            code: run.ended.code,
            timed_out: run.ended.timed_out,
            duration_ms: run.duration_ms,
            stdout_truncated: run.ended.stdout.is_cut() || stdout.len() < out.len(),
            stderr_truncated: run.ended.stderr.is_cut() || stderr.len() < err.len(),
            stdout,
            stderr,
        })
    }

    async fn run(&self, rules: &PathRules, params: &ExecParams, keep: Keep) -> Result<Run> {
        if !self.enabled {
            return Err(CoreError::new(
                ErrorCode::TerminalDisabled,
                "Terminal commands are turned off on this bridge.",
            ));
        }
        let command = params.command.trim();
        let words = self.words(command)?;
        let cwd = Path::new(params.cwd.as_deref().unwrap_or("."));
        let cwd = rules.check(cwd, Purpose::Terminal, &|_| false)?;
        let limit = params.timeout_ms.unwrap_or(30_000).clamp(100, 120_000);
        self.start(command, &words, &cwd, limit, keep).await
    }

    async fn start(
        &self,
        command: &str,
        words: &[String],
        cwd: &Path,
        limit_ms: u64,
        keep: Keep,
    ) -> Result<Run> {
        let _place = self.places.acquire().await;
        let started = Instant::now();
        let mut program = Command::new(&words[0]);
        program.args(&words[1..]).current_dir(cwd);
        let limit = Duration::from_millis(limit_ms);
        let ended = program::run(&mut program, "", limit, keep).await?;
        Ok(Run {
            command: command.to_string(),
            cwd: cwd.to_string_lossy().into_owned(),
            ended,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// The words of a command that may run. There is at least one.
    fn words(&self, command: &str) -> Result<Vec<String>> {
        let refused = |message: &str| Err(CoreError::new(ErrorCode::CommandNotAllowed, message));
        // No shell reads the command, so they would not do what the person expects.
        if contains_disallowed_control_chars(command) {
            return refused("A command cannot contain any of these characters: ; | & < > `");
        }
        let Some(words) = shlex::split(command) else {
            return refused("A quote in the command is not closed.");
        };
        let Some(program) = words.first() else {
            let error = CoreError::new(ErrorCode::InvalidParams, "The command is empty.");
            return Err(error.with(|data| data.field = Some("command".to_string())));
        };
        if self
            .allowed
            .iter()
            .any(|name| name == program || name == "*")
        {
            return Ok(words);
        }
        Err(CoreError::new(
            ErrorCode::CommandNotAllowed,
            format!("The command \"{program}\" is not on this bridge's allow-list."),
        )
        .with(|data| {
            data.command = Some(program.clone());
            data.allowed = Some(self.allowed.clone());
        }))
    }
}

/// The same for the released apps. They get the first part of an output and not the last: their
/// list of files is the start of what `git ls-files` writes.
pub(crate) struct TerminalService {
    terminal: Terminal,
    rules: PathRules,
}

impl TerminalService {
    pub(crate) fn new(
        root: PathBuf,
        allowed_commands: HashSet<String>,
        disabled: bool,
        allow_outside_root: bool,
    ) -> Self {
        Self {
            terminal: Terminal::new(!disabled, allowed_commands),
            rules: PathRules::new(&root, allow_outside_root, &root, []),
        }
    }

    pub(crate) async fn execute_shell(
        &self,
        request: TerminalExecRequest,
    ) -> legacy::Result<TerminalExecResponse> {
        let params = ExecParams {
            command: request.command,
            cwd: Some(legacy::folder(request.cwd.as_deref()).to_string()),
            timeout_ms: request.timeout_ms,
        };
        let keep = Keep::First(legacy::OUTPUT);
        let run = self.terminal.run(&self.rules, &params, keep).await;
        run.map(Run::legacy).map_err(legacy::error)
    }

    /// Runs a program for the bridge itself. The operator's gate does not apply.
    pub(crate) async fn execute_binary(
        &self,
        binary: &str,
        args: &[String],
        cwd: PathBuf,
        timeout_ms: Option<u64>,
    ) -> legacy::Result<TerminalExecResponse> {
        let words = [&[binary.to_string()], args].concat();
        let command = words.join(" ");
        let limit = timeout_ms.unwrap_or(30_000);
        let keep = Keep::First(legacy::OUTPUT);
        let run = self.terminal.start(&command, &words, &cwd, limit, keep);
        run.await.map(Run::legacy).map_err(legacy::error)
    }
}

impl Run {
    fn legacy(self) -> TerminalExecResponse {
        TerminalExecResponse {
            command: self.command,
            cwd: self.cwd,
            code: self.ended.code,
            stdout: legacy::text(&self.ended.stdout),
            stderr: legacy::text(&self.ended.stderr),
            timed_out: self.ended.timed_out,
            duration_ms: self.duration_ms,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    /// A service without an allow-list of its own.
    fn service(root: &Path, disabled: bool) -> TerminalService {
        TerminalService::new(root.to_path_buf(), HashSet::new(), disabled, false)
    }

    fn request(command: &str) -> TerminalExecRequest {
        TerminalExecRequest {
            command: command.to_string(),
            cwd: None,
            timeout_ms: None,
        }
    }

    #[tokio::test]
    async fn released_apps_get_the_first_part_of_an_output() {
        let folder = tempfile::tempdir().unwrap();
        let service = service(folder.path(), false);
        let lines: String = (0..60_000).map(|number| format!("{number:05}\n")).collect();
        fs::write(folder.path().join("long.txt"), &lines).unwrap();
        let result = service
            .execute_shell(request("cat long.txt"))
            .await
            .unwrap();
        let first = result.stdout.strip_suffix("\n[output truncated]").unwrap();
        assert!(
            lines.starts_with(first) && first.len() > 262_000,
            "{}",
            first.len()
        );

        fs::write(folder.path().join("short.txt"), "\n one \n\n").unwrap();
        let command = request("cat short.txt missing.txt");
        let result = service.execute_shell(command).await.unwrap();
        assert_eq!((result.code, result.stdout.as_str()), (Some(1), "\n one"));
        assert!(result.stderr.ends_with("No such file or directory"));
    }

    #[tokio::test]
    async fn released_apps_get_numbers_for_errors() {
        let folder = tempfile::tempdir().unwrap();
        let off = service(folder.path(), true);
        let error = off.execute_shell(request("ls")).await.unwrap_err();
        assert_eq!(error.code, -32003);
        assert_eq!(
            error.data,
            Some(json!({ "error": "terminal_exec_disabled" }))
        );

        let service = service(folder.path(), false);
        for command in ["rm x", "", "ls; ls", "ls 'x"] {
            let error = service.execute_shell(request(command)).await.unwrap_err();
            assert_eq!(error.code, -32602, "{command}");
        }
        for cwd in ["missing", "..", "/"] {
            let cwd = Some(cwd.to_string());
            let request = TerminalExecRequest {
                cwd,
                ..request("ls")
            };
            assert_eq!(
                service.execute_shell(request).await.unwrap_err().code,
                -32602
            );
        }
    }

    #[tokio::test]
    async fn the_gate_does_not_stop_the_bridge_itself() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("two words"), "one\n").unwrap();
        let words = ["two words".to_string()];
        let service = service(folder.path(), true);
        let result = service.execute_binary("cat", &words, folder.path().into(), None);
        let result = result.await.unwrap();
        assert_eq!((result.code, result.stdout.as_str()), (Some(0), "one"));
    }
}
