use super::*;
use std::os::unix::fs::symlink;

#[tokio::test]
async fn staged_and_not_staged_changes_apart() {
    let place = Place::with(&["a.txt"]);
    place.write("a.txt", "a.txt\n\nstaged\n");
    place.git(&["add", "a.txt"]);
    place.write("a.txt", "a.txt\n\nstaged\nnot staged\n");
    let head = "--- a/a.txt\n+++ b/a.txt\n";
    let staged = place.diff("a.txt", true).await;
    assert!(
        staged.starts_with("diff --git a/a.txt b/a.txt\nindex "),
        "{staged}"
    );
    assert!(
        staged.ends_with(&format!("{head}@@ -1 +1,3 @@\n a.txt\n+\n+staged\n")),
        "{staged}"
    );
    let not_staged = place.diff("a.txt", false).await;
    let end = format!("{head}@@ -1,3 +1,4 @@\n a.txt\n \n staged\n+not staged\n");
    assert!(not_staged.ends_with(&end), "{not_staged}");
}

#[tokio::test]
async fn a_file_without_changes_has_none() {
    let place = Place::with(&["a.txt", "staged.txt"]);
    place.write("staged.txt", "x\n");
    place.git(&["add", "staged.txt"]);
    place.write("new.txt", "x\n");
    for path in ["a.txt", "missing.txt", "../outside.txt"] {
        assert_eq!(place.diff(path, false).await, "");
        assert_eq!(place.diff(path, true).await, "");
    }
    assert_eq!(place.diff("staged.txt", false).await, "");
    assert_eq!(place.diff("new.txt", true).await, "");
}

#[tokio::test]
async fn a_subfolder_uses_the_names_of_the_status() {
    let place = Place::with(&["a.txt", "src/a.txt"]);
    place.write("a.txt", "x\n");
    place.write("new.txt", "x\n");
    for path in ["a.txt", "new.txt"] {
        let diff = git::diff(&place.rules(), "app/src", path, false)
            .await
            .unwrap();
        assert_eq!(
            (Path::new(&diff.cwd), diff.path.as_str()),
            (&*place.app("src"), path)
        );
        assert!(diff.diff.ends_with("+x\n"), "{}", diff.diff);
    }
}

#[tokio::test]
async fn new_files_of_every_kind() {
    let place = Place::new();
    place.write("empty", "");
    place.write("no break", "x");
    place.write("-", "x\n");
    fs::write(place.app("binary"), [0, 1, 2]).unwrap();
    symlink("no break", place.app("link")).unwrap();
    symlink("/tmp", place.app("link to a folder")).unwrap();
    let end = [
        ("empty", "new file mode 100644\nindex 0000000..e69de29\n"),
        (
            "no break",
            "@@ -0,0 +1 @@\n+x\n\\ No newline at end of file\n",
        ),
        ("-", "+++ b/./-\n@@ -0,0 +1 @@\n+x\n"),
        ("binary", "Binary files /dev/null and b/binary differ\n"),
        (
            "link",
            "@@ -0,0 +1 @@\n+no break\n\\ No newline at end of file\n",
        ),
        (
            "link to a folder",
            "new file mode 120000\n--- /dev/null\n+++ b/link to a folder\n\
             @@ -0,0 +1 @@\n+/tmp\n\\ No newline at end of file\n",
        ),
    ];
    for (path, end) in end {
        let diff = place.diff(path, false).await;
        assert!(
            diff.starts_with("diff --git a/") && diff.ends_with(end),
            "{diff}"
        );
    }
}

/// The name is in the last commit and on the disk, but not in the index.
#[tokio::test]
async fn a_file_that_was_taken_out_of_the_index() {
    let place = Place::with(&["a.txt"]);
    place.git(&["rm", "--quiet", "--cached", "a.txt"]);
    place.write("a.txt", "kept\n");
    assert_eq!(place.changes().await, ["D  a.txt", "?? a.txt"]);
    let status = place.status().await;
    assert_eq!((status.files[1].added, status.files[1].removed), (0, 0));
    assert!(place
        .diff("a.txt", true)
        .await
        .ends_with("@@ -1 +0,0 @@\n-a.txt\n"));
    assert!(place
        .diff("a.txt", false)
        .await
        .ends_with("@@ -0,0 +1 @@\n+kept\n"));
}

#[tokio::test]
async fn a_large_one_is_cut_at_the_end_of_a_line() {
    let place = Place::with(&["a.txt"]);
    let lines: String = (0..40_000)
        .map(|number| format!("line {number:05}\n"))
        .collect();
    place.write("a.txt", &lines);
    place.write("new.txt", &lines);
    // Every character takes two bytes in the answer.
    place.write("quotes.txt", &"\"\"\"\"\"\"\"\n".repeat(20_000));
    for path in ["a.txt", "new.txt", "quotes.txt"] {
        let diff = git::diff(&place.rules(), "app", path, false).await.unwrap();
        assert!(diff.too_large && diff.bytes > diff.diff.len() as u64);
        assert!(diff.diff.len() <= 196_608 && diff.diff.ends_with('\n'));
        assert!((150_000..262_144).contains(&serde_json::to_vec(&diff).unwrap().len()));
    }
    let diff = git::diff(&place.rules(), "app", "a.txt", false)
        .await
        .unwrap();
    let whole = place.git(&[
        "diff",
        "--no-ext-diff",
        "--no-color",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ]);
    assert_eq!(diff.bytes, whole.len() as u64 + 1);
    assert!(whole.starts_with(&diff.diff));
}
