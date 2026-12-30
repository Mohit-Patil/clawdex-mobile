//! What discarding a change does, and what it must never touch.

use super::*;
use codex_rust_bridge::core::model::RestoreAction::{self, Deleted, Restored};
use std::os::unix::fs::symlink;

impl Place {
    async fn restore(&self, path: &str) -> (GitOutput, RestoreAction) {
        let restored = git::restore(&self.rules(), "app", path).await.unwrap();
        assert_eq!(
            (restored.restored, restored.path.as_str()),
            (restored.output.ok, path)
        );
        (restored.output, restored.action)
    }

    async fn discards(&self, path: &str, action: RestoreAction) {
        let (output, done) = self.restore(path).await;
        went_well(&output);
        assert_eq!(done, action);
    }

    /// Discarding `path` would also delete `other`, so nothing may happen.
    async fn protects(&self, path: &str, other: &str) {
        let before = self.changes().await;
        let (output, _) = self.restore(path).await;
        refused(&output, &format!("This would also delete {other}, "));
        assert_eq!(self.changes().await, before);
    }
}

#[tokio::test]
async fn a_changed_file_is_back_at_the_last_commit() {
    let place = Place::with(&[
        "changed.txt",
        "gone.txt",
        "staged.txt",
        "run.sh",
        "link.txt",
    ]);
    place.write("staged.txt", "staged\n");
    place.git(&["add", "staged.txt"]);
    place.write("staged.txt", "staged and changed\n");
    place.write("changed.txt", "x\n");
    fs::remove_file(place.app("gone.txt")).unwrap();
    write_script(&place.app("run.sh"), "");
    fs::remove_file(place.app("link.txt")).unwrap();
    symlink("changed.txt", place.app("link.txt")).unwrap();
    for file in [
        "changed.txt",
        "gone.txt",
        "staged.txt",
        "run.sh",
        "link.txt",
    ] {
        place.discards(file, Restored).await;
        assert_eq!(place.read(file), format!("{file}\n"));
    }
    assert!(place.status().await.clean);
}

#[tokio::test]
async fn a_new_file_is_deleted_and_the_answer_says_so() {
    let place = Place::with(&["a.txt"]);
    place.write("folder/new.txt", "x\n");
    place.write("staged.txt", "x\n");
    place.git(&["add", "staged.txt"]);
    place.write("staged.txt", "changed\n");
    place.write("gone.txt", "x\n");
    place.git(&["add", "gone.txt"]);
    fs::remove_file(place.app("gone.txt")).unwrap();
    for file in ["folder/new.txt", "staged.txt", "gone.txt"] {
        place.discards(file, Deleted).await;
    }
    assert!(place.status().await.clean);
    assert!(!place.app("staged.txt").exists());

    // The same before the first commit.
    let place = Place::new();
    place.write("a.txt", "x\n");
    place.git(&["add", "a.txt"]);
    place.discards("a.txt", Deleted).await;
    assert!(place.status().await.clean);
}

#[tokio::test]
async fn a_renamed_file_gets_its_old_name_back() {
    let place = Place::with(&["old.txt"]);
    place.git(&["mv", "old.txt", "new.txt"]);
    place.discards("new.txt", Restored).await;
    assert!(place.status().await.clean);
    assert_eq!(place.read("old.txt"), "old.txt\n");

    // Also when the file is gone under both names.
    place.git(&["mv", "old.txt", "new.txt"]);
    fs::remove_file(place.app("new.txt")).unwrap();
    place.discards("new.txt", Restored).await;
    assert!(place.status().await.clean);
}

#[tokio::test]
async fn patterns_and_folders_are_refused() {
    let place = Place::with(&["src/a.txt", "src/b.txt"]);
    place.write("src/a.txt", "x\n");
    place.write("src/new.txt", "x\n");
    let before = place.changes().await;
    for path in ["*", "src", "src/", "src/*", ".", "", "src/b.txt", "missing"] {
        let restored = git::restore(&place.rules(), "app", path).await;
        let error = failed(restored, ErrorCode::PathNotFound);
        assert_eq!(error.data.path.as_deref(), Some(path));
    }
    assert_eq!(place.changes().await, before);
}

#[tokio::test]
async fn a_repository_inside_is_refused() {
    let place = Place::with_submodule();
    run_git(&place.root, &["init", "--quiet", "app/nested"]);
    place.write("nested/work.txt", "x\n");
    let before = [" M sub", "?? nested/"];
    assert_eq!(place.changes().await, before);
    for path in ["sub", "nested/", "nested"] {
        let restored = git::restore(&place.rules(), "app", path).await;
        failed(restored, ErrorCode::PathNotFound);
    }
    assert_eq!(place.changes().await, before);
    assert!(place.app("nested/work.txt").exists());
}

#[tokio::test]
async fn a_subfolder_uses_the_names_of_the_status() {
    let place = Place::with(&["a.txt", "src/a.txt"]);
    place.write("a.txt", "x\n");
    place.write("src/a.txt", "x\n");
    let restored = git::restore(&place.rules(), "app/src", "a.txt")
        .await
        .unwrap();
    went_well(&restored.output);
    assert_eq!(place.changes().await, [" M src/a.txt"]);
}

#[tokio::test]
async fn a_conflict_goes_back_to_our_side() {
    let place = Place::with_conflict();
    place.discards("ours.txt", Restored).await;
    assert_eq!(place.read("ours.txt"), "ours\n");
    assert_eq!(place.changes().await, ["A  merged.txt"]);
}

#[tokio::test]
async fn a_conflict_about_a_deleted_file_goes_back_to_our_side() {
    let place = Place::with(&["ours.txt", "theirs.txt"]);
    let delete_and_change = |deleted: &str, changed: &str| {
        fs::remove_file(place.app(deleted)).unwrap();
        place.write(changed, "changed\n");
        place.commit("two");
    };
    place.git(&["switch", "--quiet", "--create", "topic"]);
    delete_and_change("ours.txt", "theirs.txt");
    place.git(&["switch", "--quiet", "main"]);
    delete_and_change("theirs.txt", "ours.txt");
    place.git(&["config", "alias.join", "!git merge --quiet topic || true"]);
    place.git(&["join"]);
    assert_eq!(place.changes().await, ["UD ours.txt", "DU theirs.txt"]);

    place.discards("ours.txt", Restored).await;
    place.discards("theirs.txt", Deleted).await;
    assert!(place.status().await.clean);
    assert_eq!(place.read("ours.txt"), "changed\n");
    assert!(!place.app("theirs.txt").exists());
}

#[tokio::test]
async fn only_the_link_is_deleted_and_not_its_target() {
    let place = Place::with(&["a.txt"]);
    let target = place.root.join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("kept.txt"), "x").unwrap();
    symlink(&target, place.app("link")).unwrap();
    place.discards("link", Deleted).await;
    assert!(!place.app("link").is_symlink() && target.join("kept.txt").exists());
}

#[tokio::test]
async fn a_folder_in_the_place_of_a_file_stays() {
    let place = Place::with(&["notes"]);
    fs::remove_file(place.app("notes")).unwrap();
    place.write("notes/new.txt", "x\n");
    place.protects("notes", "notes").await;
}

#[tokio::test]
async fn a_file_or_a_link_in_the_place_of_a_folder_stays() {
    let place = Place::with(&["notes/a.txt"]);
    fs::remove_dir_all(place.app("notes")).unwrap();
    place.write("notes", "new\n");
    place.protects("notes/a.txt", "notes").await;

    let target = place.root.join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("a.txt"), "x").unwrap();
    fs::remove_file(place.app("notes")).unwrap();
    symlink(&target, place.app("notes")).unwrap();
    place.protects("notes/a.txt", "notes").await;
    assert!(target.join("a.txt").exists());
}

#[tokio::test]
async fn a_file_behind_a_link_stays() {
    let place = Place::with(&["a.txt"]);
    place.write("notes/b.txt", "x\n");
    place.git(&["add", "notes/b.txt"]);
    fs::rename(place.app("notes"), place.root.join("moved")).unwrap();
    symlink("../moved", place.app("notes")).unwrap();
    place.protects("notes/b.txt", "notes").await;
    assert!(place.root.join("moved/b.txt").exists());
}

/// Somebody took a file out of Git, let Git ignore it, and kept it on the disk.
#[tokio::test]
async fn a_file_that_git_ignores_stays() {
    let place = Place::with(&[".env"]);
    place.git(&["rm", "--quiet", "--cached", ".env"]);
    place.write(".gitignore", "# mine\n.env\n");
    place.git(&["add", ".gitignore"]);
    place.write(".env", "secret\n");
    assert_eq!(place.changes().await, ["D  .env", "A  .gitignore"]);
    place.protects(".env", ".env").await;
    assert_eq!(place.read(".env"), "secret\n");

    // The same after a rename.
    let place = Place::with(&[".env"]);
    place.git(&["mv", ".env", ".env.example"]);
    place.write(".gitignore", "# mine\n.env\n");
    place.git(&["add", ".gitignore"]);
    place.write(".env", "secret\n");
    place.protects(".env.example", ".env").await;
    assert_eq!(place.read(".env"), "secret\n");
}
