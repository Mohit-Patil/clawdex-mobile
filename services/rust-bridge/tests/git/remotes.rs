use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::symlink,
    thread,
};

impl Place {
    /// `app` and `other` are clones of the bare repository `origin.git`.
    fn with_remote() -> Self {
        let place = Self::with(&["a.txt"]);
        run_git(
            &place.root,
            &["clone", "--quiet", "--bare", "app", "origin.git"],
        );
        fs::remove_dir_all(place.root.join("app")).unwrap();
        for name in ["app", "other"] {
            run_git(&place.root, &["clone", "--quiet", "origin.git", name]);
        }
        place
    }

    /// Somebody else pushes a commit.
    fn theirs(&self, message: &str) {
        let other = self.root.join("other");
        run_git(
            &other,
            &["commit", "--quiet", "--allow-empty", "--message", message],
        );
        run_git(&other, &["push", "--quiet"]);
    }

    fn ours(&self, message: &str) {
        self.git(&["commit", "--quiet", "--allow-empty", "--message", message]);
    }

    fn log(&self, folder: &str, branch: &str) -> String {
        run_git(&self.root.join(folder), &["log", "--format=%s", branch])
    }

    async fn push(&self) -> GitOutput {
        let pushed = git::push(&self.rules(), "app").await.unwrap();
        assert_eq!(pushed.pushed, pushed.output.ok);
        pushed.output
    }

    async fn pull(&self) -> GitOutput {
        let pulled = git::pull(&self.rules(), "app").await.unwrap();
        assert_eq!(pulled.pulled, pulled.output.ok);
        pulled.output
    }

    async fn fetch(&self) -> GitOutput {
        let fetched = git::fetch(&self.rules(), "app").await.unwrap();
        assert_eq!(fetched.fetched, fetched.output.ok);
        fetched.output
    }
}

#[tokio::test]
async fn push_sends_the_commits_of_the_branch() {
    let place = Place::with_remote();
    place.ours("two");
    went_well(&place.push().await);
    assert_eq!(place.log("origin.git", "main"), "two\none");
    assert_eq!(place.status().await.ahead, 0);
}

#[tokio::test]
async fn push_gives_a_new_branch_its_upstream() {
    let place = Place::with_remote();
    run_git(&place.root, &["init", "--quiet", "--bare", "fork.git"]);
    place.git(&["remote", "add", "a-fork", "../fork.git"]);
    place.git(&["switch", "--quiet", "--create", "topic"]);
    went_well(&place.push().await);
    let upstream = place.status().await.upstream;
    assert_eq!(upstream.as_deref(), Some("origin/topic"));
    assert_eq!(place.log("origin.git", "topic"), "one");

    // The person's own choice comes first.
    place.git(&["config", "remote.pushDefault", "a-fork"]);
    place.git(&["switch", "--quiet", "--create", "another"]);
    went_well(&place.push().await);
    let upstream = place.status().await.upstream;
    assert_eq!(upstream.as_deref(), Some("a-fork/another"));
    assert_eq!(place.log("fork.git", "another"), "one");

    // Without `origin`, the only remote is the one.
    let place = Place::with_remote();
    place.git(&["remote", "rename", "origin", "home"]);
    place.git(&["switch", "--quiet", "--create", "topic"]);
    went_well(&place.push().await);
    let upstream = place.status().await.upstream;
    assert_eq!(upstream.as_deref(), Some("home/topic"));
}

#[tokio::test]
async fn push_says_why_it_cannot() {
    let place = Place::with(&["a.txt"]);
    refused(
        &place.push().await,
        "No git remote configured for publishing this branch.",
    );

    let place = Place::with_remote();
    place.theirs("theirs");
    place.ours("ours");
    refused(&place.push().await, "[rejected]");
    assert_eq!(place.log("origin.git", "main"), "theirs\none");

    place.git(&["switch", "--quiet", "--detach"]);
    refused(&place.push().await, "You are not currently on a branch");
}

#[tokio::test]
async fn pull_only_moves_a_branch_forward() {
    let place = Place::with_remote();
    place.theirs("theirs");
    went_well(&place.pull().await);
    assert_eq!(place.log("app", "main"), "theirs\none");

    place.theirs("theirs too");
    place.ours("ours");
    let output = place.pull().await;
    refused(&output, "Not possible to fast-forward");
    assert_eq!(place.log("app", "main"), "ours\ntheirs\none");
    assert!(place.status().await.clean);
}

#[tokio::test]
async fn fetch_learns_what_is_new_and_what_is_gone() {
    let place = Place::with_remote();
    let other = place.root.join("other");
    run_git(&other, &["push", "--quiet", "origin", "main:topic"]);
    went_well(&place.fetch().await);
    assert_eq!(place.log("app", "origin/topic"), "one");

    run_git(&other, &["push", "--quiet", "origin", ":topic"]);
    place.theirs("theirs");
    went_well(&place.fetch().await);
    let remote = ["for-each-ref", "--format=%(refname:short)", "refs/remotes"];
    assert!(!place.git(&remote).contains("topic"));
    let status = place.status().await;
    assert_eq!((status.behind, status.ahead), (1, 0));
    assert_eq!(place.log("app", "main"), "one");
}

#[tokio::test]
async fn clone_makes_a_new_folder() {
    let place = Place::with_remote();
    let rules = place.rules();
    let url = place.root.join("origin.git").to_string_lossy().into_owned();
    let cloned = git::clone(&rules, &url, None, "copy").await.unwrap();
    went_well(&cloned.output);
    assert!(cloned.cloned);
    assert_eq!(Path::new(&cloned.output.cwd), place.root.join("copy"));
    assert!(place.root.join("copy/a.txt").exists());

    fs::create_dir(place.root.join("folder")).unwrap();
    let cloned = git::clone(&rules, &url, Some("folder"), "-n")
        .await
        .unwrap();
    went_well(&cloned.output);
    assert!(place.root.join("folder/-n/a.txt").exists());

    // An address is never an option either.
    for url in ["../nowhere.git", "--upload-pack=touch gone"] {
        let cloned = git::clone(&rules, url, None, "gone").await.unwrap();
        refused(&cloned.output, "does not exist");
        assert!(!cloned.cloned && !place.root.join("gone").exists());
    }
}

#[tokio::test]
async fn clone_leaves_alone_what_exists() {
    let place = Place::with_remote();
    fs::create_dir(place.root.join("empty")).unwrap();
    symlink("missing", place.root.join("link")).unwrap();
    for name in ["app", "empty", "link"] {
        let cloned = git::clone(&place.rules(), "origin.git", None, name)
            .await
            .unwrap();
        refused(&cloned.output, "already exists.");
    }
    assert_eq!(fs::read_dir(place.root.join("empty")).unwrap().count(), 0);
}

#[tokio::test]
async fn clone_takes_a_plain_name_inside_the_root() {
    let place = Place::with_remote();
    let rules = place.rules();
    for name in ["", " ", ".", "..", "../x", "a/b", "/tmp/x", "a/", "./a"] {
        let error = failed(
            git::clone(&rules, "origin.git", None, name).await,
            ErrorCode::InvalidParams,
        );
        assert_eq!(
            error.data.field.as_deref(),
            Some("directoryName"),
            "{name:?}"
        );
    }
    let error = failed(
        git::clone(&rules, " ", None, "x").await,
        ErrorCode::InvalidParams,
    );
    assert_eq!(error.data.field.as_deref(), Some("url"));
    let outside = git::clone(&rules, "origin.git", Some("/"), "x").await;
    failed(outside, ErrorCode::PathOutsideRoot);
    let missing = git::clone(&rules, "origin.git", Some("missing"), "x").await;
    failed(missing, ErrorCode::CwdInvalid);
}

/// A remote that wants a password fails at once, and no window opens on the computer.
#[tokio::test]
async fn nobody_is_asked_for_a_password() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/app.git", server.local_addr().unwrap());
    thread::spawn(move || {
        for client in server.incoming() {
            let mut client = client.unwrap();
            let _ = client.read(&mut [0; 4096]);
            let _ = client.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    let place = Place::with(&["a.txt"]);
    place.git(&["remote", "add", "origin", &url]);
    let words = "terminal prompts disabled";
    refused(&place.push().await, words);
    refused(&place.fetch().await, words);
    let cloned = git::clone(&place.rules(), &url, None, "copy")
        .await
        .unwrap();
    refused(&cloned.output, words);
    assert!(!HOME.join("asked").exists());
}
