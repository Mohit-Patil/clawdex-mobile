//! The same calls for the released apps, in the shapes that they read (docs/legacy-contract.md,
//! section 4.8).

use super::{
    diff::{Patch, PLAIN},
    status::ROWS,
    Git, LOCAL,
};
use crate::{
    core::{
        error::Result,
        model::{
            GitBranches, GitCommitted, GitFetched, GitFile, GitOutput, GitPulled, GitPushed,
            GitRestored, GitStaged, GitStagedAll, GitUnstaged, GitUnstagedAll, Ms,
        },
    },
    legacy::protocol::{
        GitCloneResponse, GitDiffResponse, GitHistoryCommit, GitHistoryResponse, GitStatusResponse,
        GitSwitchResponse,
    },
    paths::PathRules,
    services::{
        legacy::{self, folder},
        program::Keep,
    },
};
use chrono::{DateTime, SecondsFormat};
use std::path::Path;

/// How much is read of the diff of all tracked files together.
const WHOLE_DIFF: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct GitService {
    rules: PathRules,
}

impl GitService {
    pub(crate) fn new(root: &Path, allow_outside_root: bool) -> Self {
        Self {
            rules: PathRules::new(root, allow_outside_root, root, []),
        }
    }

    pub(crate) async fn get_status(&self, cwd: Option<&str>) -> legacy::Result<GitStatusResponse> {
        let answer = async {
            let git = Git::open(&self.rules, folder(cwd), LOCAL).await?;
            let raw = git.raw_status().await?;
            Ok((raw, git.status().await?))
        };
        let (raw, mut status) = answer.await.map_err(legacy::error)?;
        let head = raw.lines().next().and_then(|line| line.strip_prefix("## "));
        let branch = head.and_then(|head| head.split("...").next());
        status.branch = branch.unwrap_or("unknown").to_string();
        for file in &mut status.files {
            mark(file);
        }
        Ok(GitStatusResponse { status, raw })
    }

    /// The changes of all files since the last commit.
    pub(crate) async fn get_diff(&self, cwd: Option<&str>) -> legacy::Result<GitDiffResponse> {
        let answer = async {
            let git = Git::open(&self.rules, folder(cwd), LOCAL).await?;
            Ok((git.all_patches().await?, git.cwd))
        };
        let (patches, cwd) = answer.await.map_err(legacy::error)?;
        let patches = patches.iter().map(|patch| match patch.cut() {
            (text, true) => text + "[output truncated]",
            (text, false) => text.trim_end().to_string(),
        });
        let patches: Vec<String> = patches.filter(|text| !text.is_empty()).collect();
        Ok(GitDiffResponse {
            diff: patches.join("\n\n"),
            cwd,
        })
    }

    pub(crate) async fn get_history(
        &self,
        cwd: Option<&str>,
        limit: Option<usize>,
    ) -> legacy::Result<GitHistoryResponse> {
        let limit = limit.map(|limit| limit.min(30) as u64);
        let history = super::history(&self.rules, folder(cwd), limit).await;
        let history = history.map_err(legacy::error)?;
        let commits = history.commits.into_iter().map(|commit| GitHistoryCommit {
            hash: commit.hash,
            short_hash: commit.short_hash,
            subject: commit.subject,
            author_name: commit.author_name,
            authored_at: iso(commit.authored_at),
            ref_names: commit.ref_names,
            is_head: commit.is_head,
        });
        Ok(GitHistoryResponse {
            commits: commits.collect(),
            cwd: history.cwd,
        })
    }

    pub(crate) async fn get_branches(&self, cwd: Option<&str>) -> legacy::Result<GitBranches> {
        let branches = super::branches(&self.rules, folder(cwd)).await;
        branches.map_err(legacy::error)
    }

    pub(crate) async fn switch_branch(
        &self,
        branch: String,
        cwd: Option<&str>,
    ) -> legacy::Result<GitSwitchResponse> {
        let switched = super::switch(&self.rules, folder(cwd), &branch).await;
        let switched = trimmed(switched, |switched| &mut switched.output)?;
        Ok(GitSwitchResponse {
            code: switched.output.code,
            stdout: switched.output.stdout,
            stderr: switched.output.stderr,
            switched: switched.switched,
            branch: branch.trim().to_string(),
            cwd: switched.output.cwd,
            timed_out: switched.output.timed_out,
        })
    }

    pub(crate) async fn clone_repo(
        &self,
        url: &str,
        parent_path: Option<&str>,
        directory_name: &str,
    ) -> legacy::Result<GitCloneResponse> {
        let parent = Some(folder(parent_path));
        let cloned = super::clone(&self.rules, url, parent, directory_name).await;
        let cloned = trimmed(cloned, |cloned| &mut cloned.output)?;
        Ok(GitCloneResponse {
            code: cloned.output.code,
            stdout: cloned.output.stdout,
            stderr: cloned.output.stderr,
            cloned: cloned.cloned,
            cwd: cloned.output.cwd,
            url: url.trim().to_string(),
            timed_out: cloned.output.timed_out,
        })
    }

    pub(crate) async fn stage_file(
        &self,
        path: &str,
        cwd: Option<&str>,
    ) -> legacy::Result<GitStaged> {
        let staged = super::stage(&self.rules, folder(cwd), path).await;
        trimmed(staged, |staged| &mut staged.output)
    }

    pub(crate) async fn stage_all(&self, cwd: Option<&str>) -> legacy::Result<GitStagedAll> {
        let staged = super::stage_all(&self.rules, folder(cwd)).await;
        trimmed(staged, |staged| &mut staged.output)
    }

    pub(crate) async fn unstage_file(
        &self,
        path: &str,
        cwd: Option<&str>,
    ) -> legacy::Result<GitUnstaged> {
        let unstaged = super::unstage(&self.rules, folder(cwd), path).await;
        trimmed(unstaged, |unstaged| &mut unstaged.output)
    }

    pub(crate) async fn unstage_all(&self, cwd: Option<&str>) -> legacy::Result<GitUnstagedAll> {
        let unstaged = super::unstage_all(&self.rules, folder(cwd)).await;
        trimmed(unstaged, |unstaged| &mut unstaged.output)
    }

    pub(crate) async fn restore_file(
        &self,
        path: &str,
        cwd: Option<&str>,
    ) -> legacy::Result<GitRestored> {
        let restored = super::restore(&self.rules, folder(cwd), path).await;
        trimmed(restored, |restored| &mut restored.output)
    }

    pub(crate) async fn commit(
        &self,
        message: String,
        cwd: Option<&str>,
    ) -> legacy::Result<GitCommitted> {
        let committed = super::commit(&self.rules, folder(cwd), &message).await;
        trimmed(committed, |committed| &mut committed.output)
    }

    pub(crate) async fn push(&self, cwd: Option<&str>) -> legacy::Result<GitPushed> {
        let pushed = super::push(&self.rules, folder(cwd)).await;
        trimmed(pushed, |pushed| &mut pushed.output)
    }

    pub(crate) async fn pull(&self, cwd: Option<&str>) -> legacy::Result<GitPulled> {
        let pulled = super::pull(&self.rules, folder(cwd)).await;
        trimmed(pulled, |pulled| &mut pulled.output)
    }

    pub(crate) async fn fetch(&self, cwd: Option<&str>) -> legacy::Result<GitFetched> {
        let fetched = super::fetch(&self.rules, folder(cwd)).await;
        trimmed(fetched, |fetched| &mut fetched.output)
    }
}

impl Git {
    /// The status as Git shows it to a person. Apps read the branch, its upstream and the distance
    /// to it from the first line.
    async fn raw_status(&self) -> Result<String> {
        let args = [
            "-c",
            "color.status=false",
            "status",
            "--short",
            "--branch",
            "--ahead-behind",
            "--untracked-files=all",
        ];
        let mut command = self.look(&args, &[]).await?;
        command.env("LC_ALL", "C");
        let keep = Keep::First(legacy::OUTPUT);
        let ended = self.run(&mut command, "", keep).await?;
        Ok(legacy::text(&self.in_time(ended)?.stdout))
    }

    async fn all_patches(&self) -> Result<Vec<Patch>> {
        let listing = self.listing("all").await?;
        let base = self.base(&listing).await?;
        let args: Vec<&str> = PLAIN.into_iter().chain([base.as_str(), "--"]).collect();
        let tracked = self.compare(&args, &[], &[0], WHOLE_DIFF).await?;
        let mut patches = tracked.files();
        let shown = listing.rows.iter().take(ROWS);
        for row in shown.filter(|row| row.untracked()) {
            // A file that cannot be read must not hide the others.
            patches.extend(self.new_file(&row.path).await);
        }
        Ok(patches)
    }
}

/// The answer of a call that changed something. Apps show its output without a last line break.
fn trimmed<T>(answer: Result<T>, output: fn(&mut T) -> &mut GitOutput) -> legacy::Result<T> {
    let mut answer = answer.map_err(legacy::error)?;
    let output = output(&mut answer);
    for text in [&mut output.stdout, &mut output.stderr] {
        text.truncate(text.trim_end().len());
    }
    Ok(answer)
}

/// Apps offer to stage a file when it is marked as unstaged. For them this includes new files.
fn mark(file: &mut GitFile) {
    file.staged = !matches!(file.index_status.as_str(), " " | "?");
    file.unstaged = file.worktree_status != " ";
}

fn iso(time: Ms) -> String {
    let time = DateTime::from_timestamp_millis(time).unwrap_or_default();
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::error::BridgeError;
    use serde::Serialize;
    use serde_json::{json, Value};
    use std::{fs, path::PathBuf, process::Command, time::SystemTime};
    use tempfile::TempDir;

    /// The repository `app` in a root. It has settings of its own for all that matters here, so
    /// those of the person who runs the tests do not.
    struct Place {
        git: GitService,
        root: PathBuf,
        _folder: TempDir,
    }

    impl Place {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path().canonicalize().unwrap();
            fs::create_dir(root.join("app")).unwrap();
            let place = Self {
                git: GitService::new(&root, false),
                root,
                _folder: folder,
            };
            place.run(&["init", "--quiet", "--initial-branch=main", "--template="]);
            for (name, value) in [
                ("user.name", "Ann"),
                ("user.email", "ann@example.com"),
                ("commit.gpgSign", "false"),
                ("core.hooksPath", "/dev/null"),
                ("color.ui", "always"),
                ("status.aheadBehind", "false"),
            ] {
                place.run(&["config", name, value]);
            }
            place
        }

        fn run(&self, args: &[&str]) -> String {
            let mut git = Command::new("git");
            let output = git.arg("-C").arg(self.root.join("app")).args(args).output();
            let output = output.unwrap();
            assert!(output.status.success(), "{args:?} {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.root.join("app").join(name), text).unwrap();
        }

        fn commit(&self, message: &str) {
            self.run(&["add", "--all"]);
            let date = "2026-01-02T03:04:05+02:00";
            self.run(&["commit", "--quiet", "--message", message, "--date", date]);
        }

        fn cwd(&self) -> Value {
            json!(self.root.join("app"))
        }
    }

    fn sent<T: Serialize>(answer: legacy::Result<T>) -> Value {
        serde_json::to_value(answer.unwrap()).unwrap()
    }

    fn refused<T>(answer: legacy::Result<T>) -> BridgeError {
        answer.err().expect("an error")
    }

    #[tokio::test]
    async fn the_status_has_the_old_fields_and_more() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.write("b.txt", "one\n");
        place.commit("one");
        place.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        place.run(&["remote", "add", "origin", "../origin.git"]);
        place.run(&["branch", "--quiet", "--set-upstream-to=origin/main"]);
        place.write("b.txt", "two\n");
        place.commit("two");
        place.write("a.txt", "one\ntwo\n");
        place.run(&["mv", "b.txt", "c d.txt"]);
        place.write("new.txt", "new\n");

        let status = sent(place.git.get_status(Some("app")).await);
        let file = |path: &str, old_path: Option<&str>, letters: &str, added: u64| {
            json!({
                "path": path,
                "originalPath": old_path,
                "indexStatus": letters[..1],
                "worktreeStatus": letters[1..],
                "staged": letters == "R ",
                // Released apps offer to stage what is marked like this, so new files are, too.
                "unstaged": letters != "R ",
                "untracked": letters == "??",
                "added": added,
                "removed": 0,
            })
        };
        let expected = json!({
            "cwd": place.cwd(),
            "topLevel": place.cwd(),
            "branch": "main",
            "detached": false,
            "upstream": "origin/main",
            "hasRemote": true,
            "clean": false,
            "ahead": 1,
            "behind": 0,
            "counts": { "staged": 1, "unstaged": 1, "untracked": 1 },
            "files": [
                file("a.txt", None, " M", 1),
                file("c d.txt", Some("b.txt"), "R ", 0),
                file("new.txt", None, "??", 0),
            ],
            "truncated": false,
            "raw": "## main...origin/main [ahead 1]\n M a.txt\nR  b.txt -> \"c d.txt\"\n?? new.txt",
        });
        assert_eq!(status, expected);
    }

    #[tokio::test]
    async fn the_status_says_in_words_that_there_is_no_branch() {
        let place = Place::new();
        let status = sent(place.git.get_status(Some("app")).await);
        assert_eq!(status["branch"], "No commits yet on main");
        assert_eq!(
            (&status["clean"], &status["files"]),
            (&json!(true), &json!([]))
        );

        place.write("a.txt", "one\n");
        place.commit("one");
        place.run(&["switch", "--quiet", "--detach"]);
        let status = sent(place.git.get_status(Some("app")).await);
        assert_eq!(status["branch"], "HEAD (no branch)");
        assert_eq!(status["raw"], "## HEAD (no branch)");
    }

    #[tokio::test]
    async fn the_diff_is_that_of_all_files() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.write("b.txt", "one\n");
        place.run(&["add", "a.txt"]);
        let headers = |diff: &Value| -> Vec<String> {
            let lines = diff["diff"].as_str().unwrap().lines();
            let lines = lines.filter(|line| line.starts_with("diff ") || line.is_empty());
            lines.map(str::to_string).collect()
        };
        let all = [
            "diff --git a/a.txt b/a.txt",
            "",
            "diff --git a/b.txt b/b.txt",
        ];
        let diff = sent(place.git.get_diff(Some("app")).await);
        assert_eq!(
            (headers(&diff), &diff["cwd"]),
            (all.map(str::to_string).into(), &place.cwd())
        );

        // What is staged and what is not come as one change of the file.
        place.commit("one");
        place.write("a.txt", "one\nstaged\n");
        place.run(&["add", "a.txt"]);
        place.write("a.txt", "one\nstaged\nnot staged\n");
        place.write("b.txt", "two\n");
        place.write("c.txt", "one\n");
        let diff = sent(place.git.get_diff(Some("app")).await);
        let all = [&all[..], &["", "diff --git a/c.txt b/c.txt"]].concat();
        assert_eq!(headers(&diff), all);
        let diff = diff["diff"].as_str().unwrap();
        assert!(
            diff.contains(" one\n+staged\n+not staged\n\ndiff --git"),
            "{diff}"
        );
        assert!(diff.ends_with("@@ -0,0 +1 @@\n+one"), "{diff}");

        place.write("a.txt", &"long line\n".repeat(50_000));
        let diff = sent(place.git.get_diff(Some("app")).await);
        assert_eq!(headers(&diff), all);
        let diff = diff["diff"].as_str().unwrap();
        assert!(diff.contains("\n+long line\n[output truncated]\n\ndiff --git a/b.txt"));
    }

    /// An agent may be about to write it.
    #[tokio::test]
    async fn a_look_does_not_write_the_index() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.commit("one");
        // The content is still the same, and Git would like to note the new date.
        let file = place.root.join("app/a.txt");
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        let index = || fs::read(place.root.join("app/.git/index")).unwrap();
        let before = index();
        assert_eq!(sent(place.git.get_diff(Some("app")).await)["diff"], "");
        assert_eq!(
            sent(place.git.get_status(Some("app")).await)["raw"],
            "## main"
        );
        assert!(index() == before);
    }

    #[tokio::test]
    async fn the_history_has_dates_in_words() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.commit("one");
        let hash = place.run(&["rev-parse", "HEAD"]);
        let expected = json!({
            "cwd": place.cwd(),
            "commits": [{
                "hash": hash,
                "shortHash": hash[..7],
                "subject": "one",
                "authorName": "Ann",
                "authoredAt": "2026-01-02T01:04:05Z",
                "refNames": ["HEAD -> main"],
                "isHead": true,
            }],
        });
        assert_eq!(
            sent(place.git.get_history(Some("app"), Some(5)).await),
            expected
        );
    }

    #[tokio::test]
    async fn a_change_keeps_its_fields() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.commit("one");
        place.run(&["branch", "topic"]);
        let (git, cwd) = (&place.git, Some("app"));
        let check = |answer: Value, fields: Value| {
            let mut expected = json!({
                "code": 0, "stdout": "", "stderr": "", "timedOut": false, "cwd": place.cwd(),
            });
            let fields = fields.as_object().unwrap().clone();
            expected.as_object_mut().unwrap().extend(fields);
            assert_eq!(answer, expected);
        };
        // What Git says, in the language of the computer. The last line break is gone.
        let words = |answer: &Value, stream: &str| {
            let words = answer[stream].as_str().unwrap().to_string();
            assert!(!words.is_empty() && words.trim_end() == words, "{answer}");
            words
        };

        let answer = sent(git.switch_branch(" topic ".to_string(), cwd).await);
        let stderr = words(&answer, "stderr");
        check(
            answer,
            json!({ "switched": true, "branch": "topic", "stderr": stderr }),
        );

        place.write("a.txt", "two\n");
        let file = |flag: &str| json!({ "ok": true, "path": "a.txt", flag: true });
        check(sent(git.stage_file("a.txt", cwd).await), file("staged"));
        check(sent(git.unstage_file("a.txt", cwd).await), file("unstaged"));
        let all = |flag: &str| json!({ "ok": true, flag: true });
        check(sent(git.stage_all(cwd).await), all("staged"));
        check(sent(git.unstage_all(cwd).await), all("unstaged"));
        let failure = |flag: &str, stream: &str, words: &str| {
            let mut fields = json!({ "ok": false, "code": 1 });
            fields[flag] = json!(false);
            fields[stream] = json!(words);
            fields
        };
        let answer = sent(git.commit("two".to_string(), cwd).await);
        let stdout = words(&answer, "stdout");
        check(answer, failure("committed", "stdout", &stdout));
        let mut restored = file("restored");
        restored["action"] = json!("restored");
        check(sent(git.restore_file("a.txt", cwd).await), restored);

        check(sent(git.fetch(cwd).await), all("fetched"));
        let answer = sent(git.pull(cwd).await);
        let stderr = words(&answer, "stderr");
        check(answer, failure("pulled", "stderr", &stderr));
        let stderr = "No git remote configured for publishing this branch.";
        check(
            sent(git.push(cwd).await),
            failure("pushed", "stderr", stderr),
        );

        let answer = sent(git.clone_repo(" app ", None, "copy").await);
        let (stderr, copy) = (words(&answer, "stderr"), place.root.join("copy"));
        check(
            answer,
            json!({ "cloned": true, "url": "app", "cwd": copy, "stderr": stderr }),
        );
    }

    #[tokio::test]
    async fn the_branches_are_named_as_before() {
        let place = Place::new();
        place.write("a.txt", "one\n");
        place.commit("one");
        place.run(&["branch", "topic"]);
        let expected = json!({
            "cwd": place.cwd(),
            "current": "main",
            "branches": [
                { "name": "main", "remote": false, "current": true },
                { "name": "topic", "remote": false, "current": false },
            ],
            "truncated": false,
        });
        assert_eq!(sent(place.git.get_branches(Some("app")).await), expected);
    }

    #[tokio::test]
    async fn a_folder_is_the_root_or_lies_in_it() {
        let place = Place::new();
        let app = place.root.join("app");
        let git = GitService::new(&app, false);
        for cwd in [None, Some(""), Some("  "), Some("."), app.to_str()] {
            assert_eq!(sent(git.get_status(cwd).await)["cwd"], place.cwd());
        }
        for cwd in ["..", "missing", "/"] {
            assert_eq!(
                refused(git.get_status(Some(cwd)).await).code,
                -32602,
                "{cwd}"
            );
        }
        let git = GitService::new(&place.root.join("app"), true);
        let error = refused(git.get_status(Some("..")).await);
        let root = place.root.display();
        assert_eq!(error.code, -32000);
        assert_eq!(error.message, format!("{root} is not a Git repository."));
    }
}
