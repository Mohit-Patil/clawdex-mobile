//! What goes into the index and into a commit.

use super::*;
use futures_util::future::join_all;

impl Place {
    async fn commit_staged(&self, message: &str) -> GitOutput {
        let committed = git::commit(&self.rules(), "app", message).await.unwrap();
        assert_eq!(committed.committed, committed.output.ok);
        committed.output
    }
}

#[tokio::test]
async fn a_subfolder_uses_the_names_of_the_status() {
    let place = Place::with(&["a.txt", "src/a.txt"]);
    place.write("a.txt", "x\n");
    let rules = place.rules();
    let staged = git::stage(&rules, "app/src", "a.txt").await.unwrap();
    went_well(&staged.output);
    assert_eq!(Path::new(&staged.output.cwd), place.app("src"));
    assert_eq!(place.changes().await, ["M  a.txt"]);
    let unstaged = git::unstage(&rules, "app/src", "a.txt").await.unwrap();
    went_well(&unstaged.output);
    assert_eq!(place.changes().await, [" M a.txt"]);

    place.write("b.txt", "x\n");
    let staged = git::stage_all(&rules, "app/src").await.unwrap();
    assert!(staged.staged);
    assert_eq!(place.changes().await, ["M  a.txt", "A  b.txt"]);
    let unstaged = git::unstage_all(&rules, "app/src").await.unwrap();
    assert!(unstaged.unstaged);
    assert_eq!(place.changes().await, [" M a.txt", "?? b.txt"]);
}

#[tokio::test]
async fn before_the_first_commit() {
    let place = Place::new();
    place.write("a.txt", "x\n");
    went_well(&place.stage("a.txt").await);
    assert_eq!(place.changes().await, ["A  a.txt"]);
    went_well(&place.unstage("a.txt").await);
    assert_eq!(place.changes().await, ["?? a.txt"]);
    let rules = place.rules();
    assert!(git::stage_all(&rules, "app").await.unwrap().staged);
    assert!(git::unstage_all(&rules, "app").await.unwrap().unstaged);
    assert_eq!(place.changes().await, ["?? a.txt"]);
    place.git(&["add", "a.txt"]);
    went_well(&place.commit_staged("one").await);
    assert!(place.status().await.clean);
}

#[tokio::test]
async fn both_names_of_a_renamed_file_go_together() {
    let place = Place::with(&["old.txt"]);
    place.write("old.txt", &"line\n".repeat(20));
    place.commit("two");
    place.git(&["mv", "old.txt", "new.txt"]);
    assert_eq!(place.changes().await, ["R  old.txt -> new.txt"]);
    // A change after the rename: only the new name is left to stage.
    place.write("new.txt", &"line\n".repeat(21));
    assert_eq!(place.changes().await, ["RM old.txt -> new.txt"]);
    went_well(&place.stage("new.txt").await);
    assert_eq!(place.changes().await, ["R  old.txt -> new.txt"]);

    let diff = place.diff("new.txt", true).await;
    assert!(
        diff.contains("rename from old.txt\nrename to new.txt\n"),
        "{diff}"
    );
    assert_eq!(diff.matches("\n+line\n").count(), 1, "{diff}");

    went_well(&place.unstage("new.txt").await);
    assert_eq!(place.changes().await, [" D old.txt", "?? new.txt"]);

    // A rename that Git knows of but that is not staged.
    place.git(&["add", "--intent-to-add", "new.txt"]);
    assert_eq!(place.changes().await, [" R old.txt -> new.txt"]);
    went_well(&place.stage("new.txt").await);
    assert_eq!(place.changes().await, ["R  old.txt -> new.txt"]);
}

#[tokio::test]
async fn a_deleted_file_and_a_new_mode() {
    let place = Place::with(&["gone.txt", "run.sh"]);
    fs::remove_file(place.app("gone.txt")).unwrap();
    write_script(&place.app("run.sh"), "");
    place.write("run.sh", "run.sh\n");
    for file in ["gone.txt", "run.sh"] {
        went_well(&place.stage(file).await);
    }
    assert_eq!(place.changes().await, ["D  gone.txt", "M  run.sh"]);
    let diff = place.diff("run.sh", true).await;
    assert!(
        diff.ends_with("old mode 100644\nnew mode 100755\n"),
        "{diff}"
    );
    for file in ["gone.txt", "run.sh"] {
        went_well(&place.unstage(file).await);
    }
    assert_eq!(place.changes().await, [" D gone.txt", " M run.sh"]);
}

#[tokio::test]
async fn a_submodule_is_staged_like_a_file() {
    let place = Place::with_submodule();
    assert_eq!(place.changes().await, [" M sub"]);
    let diff = place.diff("sub", false).await;
    assert!(diff.contains("\n+Subproject commit "), "{diff}");
    went_well(&place.stage("sub").await);
    assert_eq!(place.changes().await, ["M  sub"]);
}

#[tokio::test]
async fn a_conflict_comes_first_and_is_staged_when_solved() {
    let place = Place::with_conflict();
    place.write("a.txt", "x\n");
    let status = place.status().await;
    assert_eq!(
        place.changes().await,
        ["UU ours.txt", " M a.txt", "A  merged.txt"]
    );
    let conflict = &status.files[0];
    assert!(!conflict.staged && conflict.unstaged && !conflict.untracked);
    assert_eq!((status.counts.staged, status.counts.unstaged), (1, 2));
    let diff = place.diff("ours.txt", false).await;
    assert!(diff.contains("\n ours\n+=======\n+theirs\n"), "{diff}");

    place.write("ours.txt", "solved\n");
    let unstaged = git::unstage_all(&place.rules(), "app").await.unwrap();
    assert!(unstaged.unstaged);
    for file in ["ours.txt", "merged.txt"] {
        went_well(&place.stage(file).await);
    }
    // Git still knows that this is a merge.
    went_well(&place.commit_staged("merged").await);
    assert_eq!(place.git(&["rev-list", "--merges", "--count", "HEAD"]), "1");
}

#[tokio::test]
async fn a_commit_takes_what_is_staged_and_the_message_as_it_is() {
    let place = Place::with(&["a.txt", "b.txt"]);
    place.write("a.txt", "x\n");
    place.write("b.txt", "x\n");
    place.git(&["add", "a.txt"]);
    let message = "--amend \"this\" 'one' $HOME\n\n# not a comment\n- `last`";
    went_well(&place.commit_staged(message).await);
    assert_eq!(place.git(&["log", "-1", "--format=%B"]), message);
    assert_eq!(place.changes().await, [" M b.txt"]);

    let output = place.commit_staged("nothing is staged").await;
    assert_eq!((output.ok, output.code), (false, Some(1)));
    assert!(
        output.stdout.contains("no changes added to commit"),
        "{output:?}"
    );
    place.git(&["add", "b.txt"]);
    refused(&place.commit_staged("").await, "empty commit message");
}

#[tokio::test]
async fn a_hook_can_refuse_a_commit() {
    let place = Place::with(&["a.txt"]);
    place.write("a.txt", "x\n");
    place.git(&["add", "a.txt"]);
    place.hook(
        "pre-commit",
        "seq 1 20000 >&2; echo 'a line is too long' >&2; exit 7",
    );
    let output = place.commit_staged("two").await;
    refused(&output, "20000\na line is too long\n");
    assert_eq!((output.code, output.stderr.len()), (Some(1), 65_536));
}

#[tokio::test]
async fn a_hook_that_asks_a_person_gets_no_answer() {
    let place = Place::with(&["a.txt"]);
    place.write("a.txt", "x\n");
    place.git(&["add", "a.txt"]);
    place.hook(
        "pre-commit",
        "read answer || true; read answer </dev/tty && exit 0; exit 1",
    );
    refused(&place.commit_staged("two").await, "/dev/tty");
}

/// What the bridge asks of Git for its own calls, Git asks of its hooks too.
#[tokio::test]
async fn a_hook_works_as_in_a_terminal() {
    let place = Place::with(&["a.txt", "b.txt"]);
    place.write("a.txt", "x\n");
    place.git(&["add", "a.txt"]);
    let patterns = "test \"$(git diff --cached --name-only -- '*.txt')\" = a.txt";
    let new_date = "touch -t 200101010000 b.txt && git diff --quiet";
    place.hook("pre-commit", &format!("{patterns} && {new_date}"));
    went_well(&place.commit_staged("two").await);
}

/// Git refuses to touch the index while another Git does.
#[tokio::test]
async fn calls_for_one_repository_wait_for_each_other() {
    let place = Place::new();
    // Every Git that adds a file works on the index for a while.
    place.write(".git/info/attributes", "* filter=slow\n");
    place.git(&["config", "filter.slow.clean", "sleep 0.2; cat"]);
    let names = ["1.txt", "2.txt", "3.txt"];
    for name in names {
        place.write(name, "x\n");
    }
    for output in join_all(names.map(|name| place.stage(name))).await {
        went_well(&output);
    }
    assert_eq!(place.status().await.counts.staged, 3);
}
