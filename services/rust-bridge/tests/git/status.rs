use super::*;
use serde_json::json;
use std::time::SystemTime;

#[tokio::test]
async fn names_the_branch_and_every_change() {
    let place = Place::with(&["both.txt", "edited.txt", "gone.txt", "old.txt"]);
    run_git(&place.root, &["init", "--quiet", "--bare", "origin.git"]);
    place.git(&["remote", "add", "origin", "../origin.git"]);
    place.git(&["commit", "--quiet", "--allow-empty", "--message", "theirs"]);
    place.git(&["push", "--quiet", "--set-upstream", "origin", "main"]);
    place.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    for message in ["ours", "ours too"] {
        place.git(&["commit", "--quiet", "--allow-empty", "--message", message]);
    }
    place.write("both.txt", "both.txt\nstaged\n");
    place.write("added.txt", "1\n2\n");
    place.git(&["add", "both.txt", "added.txt"]);
    place.git(&["mv", "old.txt", "new.txt"]);
    place.write("both.txt", "both.txt\nstaged\nnot staged\n");
    place.write("edited.txt", "other\n");
    fs::remove_file(place.app("gone.txt")).unwrap();
    place.write("folder/untracked.txt", "1\n2\n3\n");

    let file = |path: &str, letters: [&str; 2], lines: [u64; 2]| {
        json!({
            "path": path,
            "originalPath": (path == "new.txt").then_some("old.txt"),
            "indexStatus": letters[0],
            "worktreeStatus": letters[1],
            "staged": "AMR".contains(letters[0]),
            "unstaged": "MD".contains(letters[1]),
            "untracked": letters[0] == "?",
            "added": lines[0],
            "removed": lines[1],
        })
    };
    assert_eq!(
        serde_json::to_value(place.status().await).unwrap(),
        json!({
            "cwd": place.root.join("app"),
            "topLevel": place.root.join("app"),
            "branch": "main",
            "detached": false,
            "upstream": "origin/main",
            "hasRemote": true,
            "clean": false,
            "ahead": 2,
            "behind": 1,
            "counts": { "staged": 3, "unstaged": 3, "untracked": 1 },
            "files": [
                file("added.txt", ["A", " "], [2, 0]),
                file("both.txt", ["M", "M"], [2, 0]),
                file("edited.txt", [" ", "M"], [1, 1]),
                file("gone.txt", [" ", "D"], [0, 1]),
                file("new.txt", ["R", " "], [0, 0]),
                file("folder/untracked.txt", ["?", "?"], [0, 0]),
            ],
            "truncated": false,
        })
    );
}

/// Git can be told to look for copies, too.
#[tokio::test]
async fn a_copy_is_a_new_file() {
    let place = Place::with(&["source.txt"]);
    place.git(&["config", "diff.renames", "copies"]);
    place.write("copy.txt", "source.txt\n");
    place.write("source.txt", "other\n");
    place.git(&["add", "."]);
    assert_eq!(place.changes().await, ["A  copy.txt", "M  source.txt"]);
}

#[tokio::test]
async fn a_repository_without_a_commit_has_a_status() {
    let place = Place::new();
    let status = place.status().await;
    assert_eq!(
        (status.branch.as_str(), status.detached, status.clean),
        ("main", false, true)
    );
    assert_eq!((status.upstream, status.has_remote), (None, false));

    place.write("a.txt", "1\n2\n");
    place.git(&["add", "a.txt"]);
    let status = place.status().await;
    assert_eq!((status.clean, status.files[0].added), (false, 2));
}

#[tokio::test]
async fn without_a_branch_it_names_the_commit() {
    let place = Place::with(&["a.txt"]);
    place.git(&["switch", "--quiet", "--detach"]);
    let status = place.status().await;
    let commit = place.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        (status.detached, status.branch.as_str()),
        (true, &commit[..7])
    );
}

#[tokio::test]
async fn an_upstream_that_is_gone_counts_no_commits() {
    let place = Place::with(&["a.txt"]);
    place.git(&["remote", "add", "origin", "../nowhere.git"]);
    place.git(&["config", "branch.main.remote", "origin"]);
    place.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let status = place.status().await;
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!((status.ahead, status.behind), (0, 0));
}

#[tokio::test]
async fn a_subfolder_gets_the_status_of_the_whole_repository() {
    let place = Place::with(&["a.txt", "src/b.txt"]);
    place.write("a.txt", "x\n");
    place.write("src/b.txt", "x\n");
    let status = git::status(&place.rules(), "app/src").await.unwrap();
    assert_eq!(Path::new(&status.cwd), place.app("src"));
    assert_eq!(Path::new(&status.top_level), place.root.join("app"));
    let paths: Vec<_> = status.files.iter().map(|file| &file.path).collect();
    assert_eq!(paths, ["a.txt", "src/b.txt"]);
}

#[tokio::test]
async fn a_linked_worktree_is_a_repository_too() {
    let place = Place::with(&["a.txt"]);
    place.git(&["worktree", "add", "--quiet", "../topic"]);
    fs::write(place.root.join("topic/a.txt"), "x\n").unwrap();
    let rules = place.rules();
    let staged = git::stage(&rules, "topic", "a.txt").await.unwrap();
    went_well(&staged.output);
    let committed = git::commit(&rules, "topic", "two").await.unwrap();
    went_well(&committed.output);
    let status = git::status(&rules, "topic").await.unwrap();
    assert_eq!((status.branch.as_str(), status.clean), ("topic", true));
    assert_eq!(place.git(&["log", "--format=%s", "topic"]), "two\none");
    assert_eq!(place.git(&["log", "--format=%s", "main"]), "one");
}

/// An agent may be about to write it.
#[tokio::test]
async fn a_look_does_not_write_the_index() {
    let place = Place::with(&["a.txt", "b.txt"]);
    let index = || fs::read(place.app(".git/index")).unwrap();
    let before = index();
    // The content is still the same, and Git would like to note the new date.
    let file = fs::File::options().write(true).open(place.app("a.txt"));
    file.unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    place.write("b.txt", "x\n");
    assert_eq!(place.changes().await, [" M b.txt"]);
    assert_eq!(place.diff("a.txt", false).await, "");
    assert!(place.diff("b.txt", false).await.ends_with("+x\n"));
    assert!(index() == before);
}

#[tokio::test]
async fn a_repository_of_100_000_files() {
    let place = Place::with(&["a.txt"]);
    // An index is enough: for Git all these files were deleted.
    let hash = place.git(&["rev-parse", "HEAD:a.txt"]);
    let entries = (0..100_000).map(|number| format!("100644 {hash}\tfolder/{number:06}.txt\n"));
    let entries: String = entries.collect();
    fs::write(place.root.join("entries"), entries).unwrap();
    run_git(
        &place.root,
        &[
            "-C",
            "app",
            "config",
            "alias.fill",
            "!git update-index --index-info <../entries",
        ],
    );
    place.git(&["fill"]);

    let status = place.status().await;
    assert_eq!(
        (status.counts.staged, status.counts.unstaged),
        (100_000, 100_000)
    );
    assert_eq!((status.files.len(), status.truncated), (500, true));
}

#[tokio::test]
async fn an_answer_fits_one_frame() {
    let place = Place::new();
    let folders = format!("{0}/{0}/{0}/{0}", "f".repeat(200));
    for number in 0..500 {
        place.write(&format!("{folders}/{number:03}.txt"), "");
    }
    let status = place.status().await;
    assert!(serde_json::to_vec(&status).unwrap().len() < 262_144);
    assert!(status.truncated && status.files.len() > 200);
    assert_eq!(status.counts.untracked, 500);
}

#[tokio::test]
async fn folders_that_git_cannot_use() {
    let place = Place::with(&["a.txt"]);
    let rules = place.rules();
    fs::create_dir(place.root.join("plain")).unwrap();
    let error = failed(git::status(&rules, "plain").await, ErrorCode::NotAGitRepo);
    let plain = place.root.join("plain").to_string_lossy().into_owned();
    assert_eq!(error.message, format!("{plain} is not a Git repository."));
    assert_eq!(error.data.cwd, Some(plain));

    failed(git::status(&rules, "missing").await, ErrorCode::CwdInvalid);
    failed(
        git::status(&rules, "app/a.txt").await,
        ErrorCode::CwdInvalid,
    );

    run_git(&place.root, &["init", "--quiet", "--bare", "bare.git"]);
    let error = failed(git::status(&rules, "bare.git").await, ErrorCode::CwdInvalid);
    assert!(
        error.message.contains("must be run in a work tree"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_repository_that_reaches_out_of_the_root_is_left_alone() {
    let place = Place::with(&["a.txt", "src/b.txt"]);
    let src = place.app("src");
    let rules = |outside_allowed| PathRules::new(&src, outside_allowed, &src, []);
    failed(
        git::status(&rules(false), ".").await,
        ErrorCode::PathOutsideRoot,
    );
    failed(
        git::stage_all(&rules(false), ".").await,
        ErrorCode::PathOutsideRoot,
    );
    assert!(git::status(&rules(true), ".").await.is_ok());
}
