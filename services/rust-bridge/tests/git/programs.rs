//! A look at a repository starts no program that the settings of the repository name.

use super::*;
use codex_rust_bridge::{core::model::FsSearchParams, services::fs::FileSearch};
use std::collections::BTreeSet;

impl Place {
    /// The command that leaves a note with this name.
    fn note(&self, name: &str) -> String {
        format!("{}/note {name}", self.root.display())
    }

    /// The notes that were left since the last call.
    fn notes(&self) -> BTreeSet<String> {
        let notes = fs::read_to_string(self.root.join("notes")).unwrap_or_default();
        let _ = fs::remove_file(self.root.join("notes"));
        notes.lines().map(str::to_string).collect()
    }
}

/// Git as a person would call it, for a call that may fail.
fn try_git(folder: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.args(args).current_dir(folder);
    for name in OF_GIT {
        git.env_remove(name);
    }
    git.output().unwrap();
}

fn configure(folder: &Path, settings: &[(&str, String)]) {
    for (name, value) in settings {
        run_git(folder, &["config", name, value]);
    }
}

/// A repository with changes in tracked, new and staged files and in a submodule, whose settings
/// name a program wherever Git takes one.
fn hostile() -> Place {
    let place = Place::with_submodule();
    let root = place.root.display();
    let script = format!("echo \"$1\" >>'{root}/notes'; cat 2>/dev/null");
    write_script(&place.root.join("note"), &script);
    place.write(
        ".gitattributes",
        "*.txt filter=one diff=one\n*.md filter=a.b\n*.rs filter=included\n",
    );
    for file in ["b.md", "c.rs", "sub/a.txt"] {
        place.write(file, "old\n");
    }
    place.commit("three");
    place.write("sub/.gitattributes", "* filter=inside\n");
    for file in ["a.txt", "b.md", "c.rs", "new.txt"] {
        place.write(file, "changed\n");
    }
    // Of the same size as before, or Git would not look into it.
    place.write("sub/a.txt", "A.TXT\n");
    place.write("staged.txt", "staged\n");
    place.git(&["add", "staged.txt"]);

    let app = place.app("");
    let note = |name: &str| place.note(name);
    let filter = |name: &str| format!("[filter \"included\"]\n\tclean = {}\n", note(name));
    fs::write(place.app(".git/more"), filter("included")).unwrap();
    configure(
        &app,
        &[
            ("core.fsmonitor", note("fsmonitor")),
            ("core.pager", note("pager")),
            ("core.sshCommand", note("ssh")),
            ("diff.external", note("external")),
            ("diff.one.command", note("command")),
            ("diff.one.textconv", note("textconv")),
            ("filter.one.clean", note("clean")),
            ("filter.one.process", note("process")),
            ("filter.a.b.required", "true".into()),
            ("filter.a.b.clean", note("dots")),
            ("gpg.program", note("gpg")),
            ("log.showSignature", "true".into()),
            ("include.path", "more".into()),
        ],
    );
    configure(&app.join("sub"), &[("filter.inside.clean", note("inside"))]);
    for hook in ["post-index-change", "fsmonitor-watchman"] {
        place.hook(hook, &note(hook));
    }
    place.notes();
    place
}

#[tokio::test]
async fn a_look_starts_none_of_them() {
    let place = hostile();
    // The programs are there: Git itself starts them.
    for args in [
        &["status"][..],
        &["diff", "--no-ext-diff"],
        &["diff", "HEAD", "--", "a.txt"],
    ] {
        try_git(&place.app(""), args);
    }
    let started = place.notes();
    for name in ["fsmonitor", "process", "dots", "included", "inside"] {
        assert!(started.contains(name), "{name} is not in {started:?}");
    }

    let rules = place.rules();
    let changes = place.changes().await;
    for file in [
        " M a.txt",
        " M b.md",
        " M c.rs",
        "A  staged.txt",
        "?? new.txt",
    ] {
        assert!(changes.contains(&file.to_string()), "{file}: {changes:?}");
    }
    assert!(place.diff("a.txt", false).await.contains("\n+changed\n"));
    assert!(place.diff("new.txt", false).await.contains("\n+changed\n"));
    assert!(place.diff("staged.txt", true).await.contains("\n+staged\n"));
    git::history(&rules, "app", None).await.unwrap();
    git::branches(&rules, "app").await.unwrap();
    let query = serde_json::json!({ "cwd": place.app(""), "query": "a" });
    let query: FsSearchParams = serde_json::from_value(query).unwrap();
    let found = FileSearch::default()
        .search(&rules, |_| false, query)
        .await
        .unwrap();
    assert!(!found.entries.is_empty());
    assert_eq!(place.notes(), BTreeSet::new());
}

/// Git would fetch the file that is missing, and the settings say with which program.
#[tokio::test]
async fn a_look_fetches_nothing() {
    let place = Place::with(&["a.txt"]);
    let script = format!("echo fetched >>'{}/notes'", place.root.display());
    write_script(&place.root.join("note"), &script);
    let blob = place.git(&["rev-parse", "HEAD:a.txt"]);
    fs::remove_file(place.app(".git/objects").join(&blob[..2]).join(&blob[2..])).unwrap();
    place.write("a.txt", "changed\n");
    configure(
        &place.app(""),
        &[
            ("core.repositoryFormatVersion", "1".into()),
            ("extensions.partialClone", "origin".into()),
            ("protocol.ext.allow", "always".into()),
            ("remote.origin.promisor", "true".into()),
            ("remote.origin.url", place.root.display().to_string()),
            ("remote.origin.uploadPack", place.note("")),
        ],
    );
    for url in [
        place.root.display().to_string(),
        format!("ext::{}", place.note("")),
    ] {
        configure(&place.app(""), &[("remote.origin.url", url)]);
        try_git(&place.app(""), &["diff"]);
        assert!(!place.notes().is_empty());

        assert!(git::diff(&place.rules(), "app", "a.txt", false)
            .await
            .is_err());
        assert_eq!(place.notes(), BTreeSet::new());
    }
}

#[tokio::test]
async fn a_filter_that_cannot_be_switched_off_is_an_error() {
    let place = Place::with(&["a.txt"]);
    place.git(&["config", "filter.a=b.clean", "cat"]);
    let error = failed(
        git::status(&place.rules(), "app").await,
        ErrorCode::CwdInvalid,
    );
    assert!(error.message.contains("the name a=b,"), "{}", error.message);
}

/// As Git LFS does it: what the person has set up on the computer stays.
#[tokio::test]
async fn a_filter_of_the_person_stays() {
    let place = Place::new();
    place.write(".gitattributes", "a.txt filter=own\n");
    place.write("a.txt", "one\n");
    place.commit("one");
    place.write("a.txt", "One\n");
    assert_eq!(place.changes().await, [""; 0]);
    place.write("a.txt", "two\n");
    assert!(place.diff("a.txt", false).await.contains("\n+TWO\n"));
}

/// What a person asks for runs the way it does on the computer.
#[tokio::test]
async fn a_commit_and_its_files_use_them() {
    let place = hostile();
    place.git(&["config", "--unset", "core.fsmonitor"]);
    place.git(&["config", "--unset", "filter.one.process"]);
    place.hook("pre-commit", &place.note("pre-commit"));
    place.notes();
    went_well(&place.stage("a.txt").await);
    let committed = git::commit(&place.rules(), "app", "four").await.unwrap();
    went_well(&committed.output);
    let started = place.notes();
    for name in ["clean", "pre-commit"] {
        assert!(started.contains(name), "{name} is not in {started:?}");
    }
}
