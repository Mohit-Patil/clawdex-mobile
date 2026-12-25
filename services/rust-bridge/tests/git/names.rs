//! Names of files that mean something else to a shell, to Git or to a text.

use super::*;

/// Next to each file lies one that its name fits as a pattern, or that is easy to mistake for it.
const FILES: [(&str, &str); 12] = [
    ("app/[id].tsx", "app/d.tsx"),
    ("*", "any.txt"),
    ("a?.txt", "ab.txt"),
    (":(top)a.txt", "a.txt"),
    (":!a.txt", "a.txt"),
    ("-n", "n"),
    ("--force", "force"),
    (" two  blanks ", "two  blanks"),
    ("\"quoted\" 'names'", "quoted names"),
    ("line\nbreak\ttab", "line"),
    ("back\\slash", "backslash"),
    ("übergrößen-日本.txt", "bergrößen-日本.txt"),
];

#[tokio::test]
async fn a_new_file_is_found_by_its_exact_name() {
    for (name, other) in FILES {
        let place = Place::with(&["tracked"]);
        place.write(name, "new\n");
        place.write(other, "other\n");
        let untracked = format!("?? {other}");

        assert!(
            place.changes().await.contains(&format!("?? {name}")),
            "{name:?}"
        );
        assert!(
            place
                .diff(name, false)
                .await
                .ends_with("@@ -0,0 +1 @@\n+new\n"),
            "{name:?}"
        );
        went_well(&place.stage(name).await);
        assert_eq!(
            place.changes().await,
            [format!("A  {name}"), untracked.clone()]
        );
        assert!(
            place
                .diff(name, true)
                .await
                .ends_with("@@ -0,0 +1 @@\n+new\n"),
            "{name:?}"
        );
        went_well(&place.unstage(name).await);
        assert_eq!(place.changes().await.len(), 2, "{name:?}");
        let restored = git::restore(&place.rules(), "app", name).await.unwrap();
        went_well(&restored.output);
        assert_eq!(place.changes().await, [untracked], "{name:?}");
    }
}

#[tokio::test]
async fn a_changed_file_is_found_by_its_exact_name() {
    for (name, other) in FILES {
        let place = Place::with(&[name, other]);
        place.write(name, "changed\n");
        place.write(other, "changed\n");
        let untouched = format!(" M {other}");

        went_well(&place.stage(name).await);
        let mut changes = place.changes().await;
        changes.sort_by_key(|change| change.starts_with(' '));
        assert_eq!(changes, [format!("M  {name}"), untouched.clone()]);
        let diff = place.diff(name, true).await;
        assert_eq!(diff.matches("+changed\n").count(), 1, "{diff}");
        went_well(&place.unstage(name).await);
        let diff = place.diff(name, false).await;
        assert_eq!(diff.matches("+changed\n").count(), 1, "{diff}");
        let restored = git::restore(&place.rules(), "app", name).await.unwrap();
        went_well(&restored.output);
        assert_eq!(place.changes().await, [untouched], "{name:?}");
        assert_eq!(place.read(name), format!("{name}\n"));
    }
}

/// Only Linux allows such names. An app gets them as text, which is not the same any more.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_name_that_is_not_utf_8() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let place = Place::with(&["a.txt"]);
    let write = |name: &[u8]| fs::write(place.app("").join(OsStr::from_bytes(name)), "new\n");
    write(b"caf\xe9.txt").unwrap();
    let name = "caf\u{fffd}.txt";
    assert_eq!(place.changes().await, [format!("?? {name}")]);
    let diff = git::diff(&place.rules(), "app", name, false).await.unwrap();
    assert!(diff.diff.ends_with("+new\n"), "{diff:?}");
    went_well(&place.stage(name).await);
    assert_eq!(place.changes().await, [format!("A  {name}")]);
    went_well(&place.unstage(name).await);

    // Two names that become the same text: nobody knows which one is meant.
    write(b"caf\xe8.txt").unwrap();
    refused(&place.stage(name).await, "did not match any files");
    let restored = git::restore(&place.rules(), "app", name).await;
    failed(restored, ErrorCode::PathNotFound);
    assert_eq!(place.changes().await.len(), 2);
}

#[tokio::test]
async fn a_path_that_leads_out_of_the_repository() {
    let place = Place::with(&["a.txt"]);
    let outside = place.root.join("outside.txt");
    fs::write(&outside, "x").unwrap();
    for path in ["../outside.txt", outside.to_str().unwrap(), "/outside.txt"] {
        refused(&place.stage(path).await, "outside repository");
        refused(&place.unstage(path).await, "outside repository");
        let restored = git::restore(&place.rules(), "app", path).await;
        failed(restored, ErrorCode::PathNotFound);
    }
    assert!(outside.exists());
    let name = "zero\0byte";
    let staged = git::stage(&place.rules(), "app", name).await;
    failed(staged, ErrorCode::InvalidParams);
}
