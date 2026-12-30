//! Git calls that only look. The settings in the `.git` folder of a repository can name programs,
//! and a folder that somebody unpacked brings its `.git` along. A person who opens it on the phone
//! has not agreed to run anything, so no look starts such a program.

use super::{failed, file_name, Git, LIST};
use crate::{
    core::{
        error::{CoreError, Result},
        model::ErrorCode,
    },
    services::program::{Ended, Keep},
};
use std::ffi::OsString;
use tokio::process::Command;

/// What a filter can have. Without a program Git takes the file as it is, and `required` would make
/// that a failure.
const FILTER_OFF: [&str; 4] = [".clean=", ".smudge=", ".process=", ".required=false"];

/// Switches off what can start a program in every call. It belongs before the name of the call.
pub(in crate::services) fn start_nothing(command: &mut Command) {
    command
        .arg("--no-pager")
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "core.hooksPath=/dev/null"])
        // Git would fetch an object that a partial clone lacks, with the programs that the settings
        // name for the remote. Old versions know only the second variable: no protocol is allowed.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "");
}

/// What a call needs in addition.
fn flags(call: &str) -> &'static [&'static str] {
    // Git looks for changes inside a submodule with the settings of the submodule. That it has
    // another commit is seen without.
    const SUBMODULES: &str = "--ignore-submodules=dirty";
    match call {
        "status" => &[SUBMODULES],
        "diff" | "diff-index" => &["--no-ext-diff", "--no-textconv", SUBMODULES],
        "log" => &["--no-show-signature"],
        _ => &[],
    }
}

impl Git {
    /// As `command`, for a call that only looks.
    pub(super) async fn look(&self, args: &[&str], paths: &[Vec<u8>]) -> Result<Command> {
        let filters = self.filters_off.get_or_try_init(|| self.filters_off());
        let filters = filters.await?;
        let mut all = Vec::with_capacity(args.len());
        for arg in args {
            all.push(*arg);
            all.extend(flags(arg));
        }
        Ok(self.build(&all, paths, |command| {
            start_nothing(command);
            for filter in filters {
                command.arg("-c").arg(filter);
            }
        }))
    }

    /// The settings that switch off the filters of the repository. Those that the person has set up
    /// for all repositories stay: without Git LFS, for one, its files would look changed.
    async fn filters_off(&self) -> Result<Vec<OsString>> {
        let list = |scope: &'static [&'static str]| {
            let names = ["--name-only", "--get-regexp", r"^filter\."];
            [&["config", "-z"], scope, &names].concat()
        };
        let mut fields = 2;
        let mut ended = self.ask(&list(&["--show-scope"])).await?;
        // 1 means that there is none.
        if !matches!(ended.code, Some(0 | 1)) {
            // Before version 2.26 Git does not say where a setting comes from.
            fields = 1;
            ended = self.ask(&list(&[])).await?;
        }
        if !matches!(ended.code, Some(0 | 1)) {
            return Err(failed(&ended));
        }
        let words: Vec<&[u8]> = ended.stdout.bytes.split(|byte| *byte == 0).collect();
        let mut names: Vec<&[u8]> = words
            .chunks_exact(fields)
            .filter(|row| fields == 1 || matches!(row[0], b"local" | b"worktree"))
            .filter_map(|row| filter_name(row[fields - 1]))
            .collect();
        names.dedup();
        let mut settings = Vec::new();
        for name in names {
            // Git would end the name of the setting there and leave the filter on.
            if name.contains(&b'=') {
                let name = String::from_utf8_lossy(name);
                let message = format!(
                    "The Git settings of this repository have a filter with the name {name}, \
                     which cannot be switched off."
                );
                return Err(CoreError::new(ErrorCode::CwdInvalid, message));
            }
            let setting = |end: &str| file_name(&[b"filter.", name, end.as_bytes()].concat());
            settings.extend(FILTER_OFF.map(setting));
        }
        Ok(settings)
    }

    pub(super) async fn ask(&self, args: &[&str]) -> Result<Ended> {
        let mut command = self.build(args, &[], start_nothing);
        let ended = self.run(&mut command, "", Keep::First(LIST)).await?;
        self.in_time(ended)
    }
}

/// `lfs` in `filter.lfs.clean`. A name can have dots.
fn filter_name(setting: &[u8]) -> Option<&[u8]> {
    let name = setting.strip_prefix(b"filter.")?;
    let end = name.iter().rposition(|byte| *byte == b'.')?;
    Some(&name[..end])
}
