//! Branches and the history.

use super::*;

impl Place {
    async fn switch(&self, branch: &str) -> GitOutput {
        let switched = git::switch(&self.rules(), "app", branch).await.unwrap();
        assert_eq!(switched.switched, switched.output.ok);
        switched.output
    }

    /// The branches as an app shows them: a star for the current one, remote ones in brackets.
    async fn branches(&self) -> Vec<String> {
        let answer = git::branches(&self.rules(), "app").await.unwrap();
        let current = answer.branches.iter().find(|branch| branch.current);
        assert_eq!(answer.current, current.map(|branch| branch.name.clone()));
        let names = answer.branches.into_iter().map(|branch| match branch {
            branch if branch.current => format!("*{}", branch.name),
            branch if branch.remote => format!("({})", branch.name),
            branch => branch.name,
        });
        names.collect()
    }

    /// A repository with the branches `main` and `topic`, and a clone of it in `app`.
    fn cloned() -> Self {
        let place = Self::with(&["a.txt"]);
        place.git(&["switch", "--quiet", "--create", "topic"]);
        place.git(&[
            "commit",
            "--quiet",
            "--allow-empty",
            "--message",
            "on topic",
        ]);
        place.git(&["switch", "--quiet", "main"]);
        fs::rename(place.root.join("app"), place.root.join("origin")).unwrap();
        run_git(&place.root, &["clone", "--quiet", "origin", "app"]);
        place
    }
}

#[tokio::test]
async fn the_current_one_comes_first() {
    let place = Place::cloned();
    place.git(&["branch", "a/first"]);
    let all = ["*main", "a/first", "(origin/main)", "(origin/topic)"];
    assert_eq!(place.branches().await, all);
    place.git(&["switch", "--quiet", "--detach"]);
    let all = ["a/first", "main", "(origin/main)", "(origin/topic)"];
    assert_eq!(place.branches().await, all);
    assert!(Place::new().branches().await.is_empty());
}

#[tokio::test]
async fn a_remote_branch_becomes_a_local_one() {
    let place = Place::cloned();
    went_well(&place.switch("origin/topic").await);
    let status = place.status().await;
    assert_eq!(
        (status.branch.as_str(), status.upstream.as_deref()),
        ("topic", Some("origin/topic"))
    );
    assert_eq!(place.git(&["log", "-1", "--format=%s"]), "on topic");

    went_well(&place.switch(" main ").await);
    // The local one exists now.
    went_well(&place.switch("origin/topic").await);
    assert_eq!(place.status().await.branch, "topic");

    // Without the name of the remote, Git finds the branch itself.
    went_well(&place.switch("main").await);
    place.git(&["branch", "--quiet", "--delete", "--force", "topic"]);
    went_well(&place.switch("topic").await);
    assert_eq!(
        place.status().await.upstream.as_deref(),
        Some("origin/topic")
    );
}

#[tokio::test]
async fn a_branch_is_never_an_option_or_a_tag() {
    let place = Place::cloned();
    for name in ["", "  ", "--detach", "-", "-ftopic"] {
        let switched = git::switch(&place.rules(), "app", name).await;
        let error = failed(switched, ErrorCode::InvalidParams);
        assert_eq!(error.data.field.as_deref(), Some("branch"));
    }
    refused(&place.switch("missing").await, "invalid reference: missing");
    place.git(&["branch", "both"]);
    place.git(&["tag", "both"]);
    assert!(place.branches().await.contains(&"both".to_string()));
    went_well(&place.switch("both").await);
    assert_eq!(place.status().await.branch, "both");
}

#[tokio::test]
async fn changes_that_a_switch_would_lose_stop_it() {
    let place = Place::with(&["a.txt"]);
    place.git(&["switch", "--quiet", "--create", "topic"]);
    place.write("a.txt", "topic\n");
    place.commit("two");
    place.write("a.txt", "mine\n");
    refused(&place.switch("main").await, "would be overwritten");
    assert_eq!(
        (
            place.read("a.txt").as_str(),
            place.status().await.branch.as_str()
        ),
        ("mine\n", "topic")
    );
}

#[tokio::test]
async fn the_history_starts_with_the_newest_commit() {
    let place = Place::with(&["a.txt"]);
    let subject = "zwei: \"Größe\" 'quotes' \u{1f} and %s";
    let two = [
        "commit",
        "--quiet",
        "--allow-empty",
        "--message",
        subject,
        "--message",
        "Body.",
    ];
    let two = [
        &two[..],
        &[
            "--author",
            "Ann, B. <ann@example.com>",
            "--date",
            "2026-01-02T03:04:05+0200",
        ],
    ];
    place.git(&two.concat());
    place.git(&["tag", "v1"]);
    let history = git::history(&place.rules(), "app", None).await.unwrap();
    let [two, one] = &history.commits[..] else {
        panic!("{history:?}");
    };
    assert_eq!(two.hash, place.git(&["rev-parse", "HEAD"]));
    assert_eq!(two.short_hash, place.git(&["rev-parse", "--short", "HEAD"]));
    assert_eq!(
        (two.subject.as_str(), two.author_name.as_str()),
        (subject, "Ann, B.")
    );
    assert_eq!(two.authored_at, 1_767_315_845_000);
    assert_eq!(two.ref_names, ["HEAD -> main", "tag: v1"]);
    assert!(two.is_head && !one.is_head);
    assert_eq!((one.subject.as_str(), one.ref_names.len()), ("one", 0));
}

/// Git can say what it thinks of the signature, in front of the commit.
#[tokio::test]
async fn a_signed_commit_is_one_like_any_other() {
    let place = Place::with(&["a.txt"]);
    let person = "Ann <ann@example.com> 1 +0000";
    let commit = format!(
        "tree {}\nauthor {person}\ncommitter {person}\n\
         gpgsig -----BEGIN PGP SIGNATURE-----\n \n x\n -----END PGP SIGNATURE-----\n\nsigned\n",
        place.git(&["rev-parse", "HEAD^{tree}"])
    );
    fs::write(place.root.join("commit"), commit).unwrap();
    let hash = place.git(&["hash-object", "-t", "commit", "-w", "../commit"]);
    place.git(&["reset", "--quiet", "--hard", &hash]);
    let history = git::history(&place.rules(), "app", None).await.unwrap();
    let commits = history.commits.iter();
    let commits: Vec<_> = commits.map(|one| (&one.hash, &*one.subject)).collect();
    assert_eq!(commits, [(&hash, "signed")]);
}

#[tokio::test]
async fn the_history_has_a_limit() {
    let place = Place::new();
    let history = |limit| {
        let rules = place.rules();
        async move {
            git::history(&rules, "app", limit)
                .await
                .unwrap()
                .commits
                .len()
        }
    };
    assert_eq!(history(None).await, 0);
    let commit = "commit refs/heads/main\ncommitter A <a@example.com> 1 +0000\ndata 1\nx\n";
    fs::write(place.root.join("commits"), commit.repeat(120)).unwrap();
    place.git(&[
        "config",
        "alias.fill",
        "!git fast-import --quiet <../commits",
    ]);
    place.git(&["fill"]);
    assert_eq!(history(None).await, 12);
    assert_eq!(history(Some(0)).await, 1);
    assert_eq!(history(Some(40)).await, 40);
    assert_eq!(history(Some(5000)).await, 100);
}
