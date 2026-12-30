//! What the apps hear when something changed.

use super::*;
use codex_rust_bridge::core::{
    hub::{Change, Hub},
    model::GitChanged,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::broadcast, time::timeout};

/// The next status on the hub.
async fn told(changes: &mut broadcast::Receiver<Arc<Change>>) -> GitChanged {
    loop {
        let change = timeout(Duration::from_secs(60), changes.recv()).await;
        let change = change.expect("no status came").unwrap();
        if let Change::GitStatus(changed) = &*change {
            return changed.clone();
        }
    }
}

#[tokio::test]
async fn changes_of_a_moment_are_told_as_one_status() {
    let place = Place::with(&["a.txt", "src/b.txt"]);
    run_git(&place.root, &["clone", "--quiet", "app", "other"]);
    fs::create_dir(place.root.join("no repository")).unwrap();
    let hub = Hub::new();
    let mut changes = hub.subscribe();
    tokio::spawn(git::tell_changed(&hub, place.rules()));

    let change = |cwd: &str| hub.publish(Change::Git { cwd: cwd.into() });
    change("app/src");
    change("no repository");
    change("app/src");
    change("other");
    place.write("a.txt", "x\n");

    // It is the status of the end, and names the folder as the change did.
    let changed = told(&mut changes).await;
    assert_eq!(changed.cwd, "app/src");
    let status = git::status(&place.rules(), "app/src").await.unwrap();
    assert_eq!(changed.status, status);
    assert!(!status.clean);
    // There is one for the folder that changed twice, and none for the one without Git.
    let changed = told(&mut changes).await;
    assert_eq!(changed.cwd, "other");
    assert!(changed.status.clean);

    place.write("a.txt", "a.txt\n");
    change("app/src");
    assert!(told(&mut changes).await.status.clean);
}
