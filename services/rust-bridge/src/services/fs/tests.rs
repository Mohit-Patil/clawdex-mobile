use super::*;
use crate::services::testing::{example, Folder};
use serde_json::{json, Value};
use std::time::Instant;

impl Folder {
    fn with(files: &[impl AsRef<str>]) -> Self {
        let folder = Self::new();
        for file in files {
            folder.write(file.as_ref(), "x");
        }
        folder
    }

    fn git(&self, folder: &str, args: &[&str]) {
        let output = self.run_git(folder, args);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {error}");
    }

    fn run_git(&self, folder: &str, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git")
            .arg("-C")
            .arg(self.at(folder))
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "protocol.file.allow=always"])
            .args(args)
            .env("HOME", self.at(""))
            .env("GIT_CONFIG_GLOBAL", self.at("no-git-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    }

    /// An answer as on a computer whose top folder this is, like in the examples.
    fn shown(&self, answer: Value) -> Value {
        let folder = json!(self.at("")).to_string();
        let text = answer.to_string().replace(folder.trim_matches('"'), "");
        // On Windows the rest of a path has `\`.
        serde_json::from_str(&text.replace("\\\\", "/")).unwrap()
    }

    async fn list(&self, path: &str, all: bool) -> Result<FsListing> {
        let params = FsListParams {
            path: Some(path.to_string()),
            include_hidden: Some(all),
            directories_only: Some(!all),
        };
        list(&self.rules(false), params).await
    }

    /// The paths that a search finds.
    async fn find(&self, search: &FileSearch, cwd: &str, query: &str) -> Vec<String> {
        let params = FsSearchParams {
            cwd: cwd.to_string(),
            query: query.to_string(),
            limit: None,
        };
        let found = search
            .search(&self.rules(false), |_| false, params)
            .await
            .unwrap();
        assert_eq!(found.cwd, path_to_string(&self.at(cwd)));
        found.entries.into_iter().map(|entry| entry.path).collect()
    }
}

fn names(listing: &FsListing) -> Vec<&str> {
    listing
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect()
}

#[tokio::test]
async fn the_picker_gets_what_the_protocol_shows() {
    let computer = Folder::with(&[
        "home/dev/app/.git/HEAD",
        "home/dev/tools/.git/HEAD",
        "home/dev/.cache/x",
        "home/dev/notes.txt",
    ]);
    let rules = PathRules::new(&computer.at("home/dev"), true, &computer.at("uploads"), []);
    for params in [json!({}), json!({"path": computer.at("home/dev")})] {
        let params = serde_json::from_value(params).unwrap();
        let listing = list(&rules, params).await.unwrap();
        let shown = example("fs.list.response")["result"].take();
        assert_eq!(computer.shown(json!(listing)), shown);
    }
}

#[tokio::test]
async fn folders_come_first_and_the_case_of_a_name_does_not_matter() {
    let folder = Folder::with(&["b.txt", "A.txt", "c/x", "B/x", ".hidden/x", ".env"]);
    let listing = folder.list("", true).await.unwrap();
    assert_eq!(
        names(&listing),
        [".hidden", "B", "c", ".env", "A.txt", "b.txt"]
    );
    assert_eq!(listing.entries[1].path, path_to_string(&folder.at("B")));
    assert_eq!(listing.entries[1].kind, EntryKind::Directory);
    assert_eq!(listing.entries[4].kind, EntryKind::File);
    assert!(listing.entries[0].hidden && !listing.entries[1].hidden);
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_folder_is_a_folder_and_a_linked_worktree_is_a_repository() {
    let folder = Folder::with(&["app/.git", "docs/x", "file"]);
    std::os::unix::fs::symlink(folder.at("app"), folder.at("link")).unwrap();
    std::os::unix::fs::symlink(folder.at("file"), folder.at("no-folder")).unwrap();
    std::os::unix::fs::symlink(folder.at("gone"), folder.at("broken")).unwrap();
    let listing = folder.list("", false).await.unwrap();
    let shown = listing.entries.iter();
    let shown: Vec<_> = shown
        .map(|entry| (entry.name.as_str(), entry.is_git_repo))
        .collect();
    assert_eq!(shown, [("app", true), ("docs", false), ("link", true)]);
}

#[tokio::test]
async fn the_way_up_ends_where_a_client_may_go_no_higher() {
    let folder = Folder::with(&["app/src/x"]);
    let up = folder.list("app", false).await.unwrap().parent_path;
    assert_eq!(up, Some(path_to_string(&folder.at(""))));
    assert_eq!(folder.list("", false).await.unwrap().parent_path, None);

    let open = |path: &str| FsListParams {
        path: Some(path.to_string()),
        include_hidden: None,
        directories_only: None,
    };
    let above = list(&folder.rules(true), open(""))
        .await
        .unwrap()
        .parent_path;
    assert_eq!(above.as_deref().map(Path::new), folder.at("").parent());
    #[cfg(unix)]
    assert_eq!(
        list(&folder.rules(true), open("/"))
            .await
            .unwrap()
            .parent_path,
        None
    );
}

#[tokio::test]
async fn a_large_folder_is_cut_so_that_it_fits_one_frame() {
    let folder = Folder::new();
    // Six bytes in JSON. Windows does not have such names.
    let odd = if cfg!(windows) { "x" } else { "\u{1}" };
    for number in 0..1_001 {
        fs::create_dir_all(folder.at(&format!("short/{number:04}"))).unwrap();
        let name = format!("{number:04}{}", odd.repeat(100));
        fs::create_dir_all(folder.at(&format!("long/{name}"))).unwrap();
    }
    let short = folder.list("short", false).await.unwrap();
    assert_eq!(short.entries.len(), 1_000);
    assert_eq!(short.entries[999].name, "0999");
    assert!(short.truncated);

    let long = folder.list("long", false).await.unwrap();
    assert!(long.truncated && long.entries.len() > 100);
    let bytes = serde_json::to_vec(&long).unwrap().len();
    assert!((200_000..262_144).contains(&bytes), "{bytes}");
}

#[tokio::test]
async fn a_folder_that_cannot_be_shown_says_why() {
    let folder = Folder::with(&["file"]);
    for (path, code) in [
        ("gone", ErrorCode::PathNotFound),
        ("file", ErrorCode::PathNotFound),
        ("..", ErrorCode::PathOutsideRoot),
    ] {
        let error = folder.list(path, false).await.unwrap_err();
        assert_eq!(error.code(), code, "{path}: {}", error.message);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_without_permission_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::with(&["closed/x"]);
    let closed = folder.at("closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    // Nothing is closed to root.
    if fs::read_dir(&closed).is_err() {
        let error = folder.list("closed", false).await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::PathNotFound);
        assert!(error.message.contains("no permission"), "{}", error.message);
    }
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn a_search_finds_what_the_protocol_shows() {
    let files = ["src/upload.ts", "test/upload.spec.ts", "src/index.ts"];
    let computer = Folder::with(&files.map(|file| format!("app/{file}")));
    let mut call = example("fs.search.request")["params"].clone();
    call["cwd"] = json!("app");
    let call = serde_json::from_value(call).unwrap();
    let found = FileSearch::default()
        .search(&computer.rules(false), |_| false, call)
        .await;
    let found = json!(found.unwrap());
    let shown = example("fs.search.response")["result"].clone();
    assert_eq!(found["entries"], shown["entries"]);
    assert_eq!(found["truncated"], shown["truncated"]);
}

#[tokio::test]
async fn the_best_match_comes_first() {
    let folder = Folder::with(&[
        "README.md",
        ".github/main.yml",
        "src/main.rs",
        "src/app/main.py",
        "src/MainScreen.tsx",
        "src/AppMain.kt",
        "src/test_main.py",
        "src/domain.rs",
        "src/main/java/Tool.java",
        "src/mail_editor/index.ts",
        "src/mapping.ts",
    ]);
    let search = FileSearch::default();
    assert_eq!(
        folder.find(&search, "", "main").await,
        [
            "src/main.rs",
            "src/app/main.py",
            "src/main",
            "src/MainScreen.tsx",
            "src/AppMain.kt",
            "src/test_main.py",
            "src/domain.rs",
            "src/main/java/Tool.java",
            "src/main/java",
            "src/mapping.ts",
        ]
    );
    // A keyboard adds a space and a capital letter.
    assert_eq!(
        folder.find(&search, "", "Mainscr ").await,
        ["src/MainScreen.tsx"]
    );
    assert_eq!(
        folder.find(&search, "", "mscr").await,
        ["src/MainScreen.tsx"]
    );
    assert_eq!(
        folder.find(&search, "", "src/ma").await[..2],
        ["src/main.rs", "src/MainScreen.tsx"]
    );
    assert_eq!(folder.find(&search, "", "nothing").await, [""; 0]);
}

#[tokio::test]
async fn an_empty_query_shows_the_files_at_the_top() {
    let folder = Folder::with(&[
        "src/a/deep.rs",
        "src/lib.rs",
        "Cargo.toml",
        ".env",
        "build.rs",
    ]);
    assert_eq!(
        folder.find(&FileSearch::default(), "", "").await,
        [
            "build.rs",
            "Cargo.toml",
            "src/lib.rs",
            "src/a/deep.rs",
            "src",
            "src/a",
            ".env"
        ]
    );
}

#[tokio::test]
async fn a_search_returns_no_more_than_it_was_asked_for() {
    let folder = Folder::new();
    for number in 0..250 {
        folder.write(&format!("{number:03}.txt"), "");
    }
    let search = FileSearch::default();
    for (limit, expected) in [(None, 50), (Some(3), 3), (Some(1_000), 200)] {
        let params = FsSearchParams {
            cwd: String::new(),
            query: "txt".to_string(),
            limit,
        };
        let found = search
            .search(&folder.rules(false), |_| false, params)
            .await
            .unwrap();
        assert_eq!(found.entries.len(), expected);
        assert_eq!(found.entries[2].path, "002.txt");
        assert!(!found.truncated);
    }
}

#[tokio::test]
async fn in_a_repository_git_says_what_there_is() {
    let folder = Folder::with(&[
        "lib/inner.txt",
        "app/deleted.txt",
        "app/build/out.txt",
        "app/sub/näme 1.txt",
        "app/sub/tracked.txt",
        "app/other/x.txt",
    ]);
    folder.write("app/.gitignore", "build/\n");
    for repository in ["lib", "app/other", "app"] {
        folder.git(repository, &["init", "-q"]);
        folder.git(repository, &["add", "."]);
        folder.git(repository, &["commit", "-qm", "first"]);
    }
    let lib = path_to_string(&folder.at("lib")).replace('\\', "/");
    folder.git("app", &["submodule", "--quiet", "add", &lib, "module"]);
    fs::remove_file(folder.at("app/deleted.txt")).unwrap();
    folder.write("app/sub/new.txt", "");

    let search = FileSearch::default();
    assert_eq!(
        folder.find(&search, "app", "txt").await,
        [
            "module/inner.txt",
            "sub/new.txt",
            "sub/näme 1.txt",
            "sub/tracked.txt"
        ]
    );
    assert_eq!(folder.find(&search, "app", "other").await, ["other"]);
    assert_eq!(folder.find(&search, "app/sub", "new").await, ["new.txt"]);
    // Git has nothing to say about a folder that it ignores.
    assert_eq!(folder.find(&search, "app/build", "").await, ["out.txt"]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_search_does_not_run_the_program_that_a_repository_names() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::with(&["app/a.txt"]);
    let ran = folder.at("ran");
    let hook = folder.write("hook", &format!("#!/bin/sh\n: > '{}'\n", ran.display()));
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    folder.git("app", &["init", "-q"]);
    folder.git("app", &["add", "."]);
    folder.git("app", &["config", "core.fsmonitor", hook.to_str().unwrap()]);
    folder.git("app", &["ls-files", "--others"]);
    assert!(ran.exists(), "Git runs the program when nobody forbids it");
    fs::remove_file(&ran).unwrap();

    let search = FileSearch::default();
    assert_eq!(folder.find(&search, "app", "txt").await, ["a.txt"]);
    assert!(!ran.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn a_slow_git_costs_only_the_new_files() {
    let folder = Folder::with(&["tracked.txt", "new/a.txt"]);
    folder.git("", &["init", "-q"]);
    folder.git("", &["add", "tracked.txt"]);
    // Git waits for ever for what this pipe holds.
    let mut pipe = std::process::Command::new("mkfifo");
    let made = pipe.arg(folder.at("new/.gitignore")).status();
    assert!(made.unwrap().success());
    let params = FsSearchParams {
        cwd: String::new(),
        query: "txt".to_string(),
        limit: None,
    };
    let (search, rules) = (FileSearch::default(), folder.rules(false));
    let found = timeout(
        Duration::from_secs(10),
        search.search(&rules, |_| false, params),
    )
    .await;
    let found = found.expect("an answer in time").unwrap();
    let paths = found.entries.iter().map(|entry| entry.path.as_str());
    assert!(paths.eq(["tracked.txt"]) && found.truncated, "{found:?}");
}

#[tokio::test]
async fn a_file_with_a_merge_conflict_is_found_once() {
    let folder = Folder::with(&["a.txt"]);
    folder.git("", &["init", "-q", "-b", "one"]);
    folder.git("", &["add", "."]);
    folder.git("", &["commit", "-qm", "first"]);
    folder.git("", &["checkout", "-qb", "two"]);
    for (branch, text) in [("two", "2"), ("one", "1")] {
        folder.git("", &["checkout", "-q", branch]);
        folder.write("a.txt", text);
        folder.git("", &["commit", "-qam", text]);
    }
    let merge = folder.run_git("", &["merge", "-q", "two"]);
    assert!(
        !merge.status.success(),
        "the merge must stop at the conflict"
    );
    assert_eq!(
        folder.find(&FileSearch::default(), "", "a").await,
        ["a.txt"]
    );
}

#[cfg(unix)]
#[tokio::test]
async fn without_git_the_walk_leaves_out_what_nobody_means() {
    let folder = Folder::with(&[
        "src/a.txt",
        ".cache/b.txt",
        "node_modules/x/c.txt",
        "sub/node_modules/d.txt",
        ".txt",
    ]);
    std::os::unix::fs::symlink(folder.at(""), folder.at("src/loop")).unwrap();
    std::os::unix::fs::symlink(folder.at("gone"), folder.at("broken.txt")).unwrap();
    let search = FileSearch::default();
    assert_eq!(folder.find(&search, "", "txt").await, ["src/a.txt", ".txt"]);
    let found = folder.find(&search, "", "loop").await;
    assert_eq!(found, ["src/loop"]);
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn the_walk_leaves_out_a_folder_that_the_system_hides() {
    let folder = Folder::with(&["Library/a.txt", "b.txt"]);
    let (program, mark) = if cfg!(windows) {
        ("attrib", "+h")
    } else {
        ("chflags", "hidden")
    };
    let mut hide = std::process::Command::new(program);
    let hidden = hide.arg(mark).arg(folder.at("Library")).status();
    assert!(hidden.unwrap().success());
    let found = folder.find(&FileSearch::default(), "", "txt").await;
    assert_eq!(found, ["b.txt"]);
}

#[tokio::test]
async fn the_files_of_a_folder_are_remembered_for_ten_seconds() {
    let folder = Folder::with(&["a.txt"]);
    let search = FileSearch::default();
    assert_eq!(folder.find(&search, "", "txt").await, ["a.txt"]);
    folder.write("b.txt", "");
    assert_eq!(folder.find(&search, "", "txt").await, ["a.txt"]);

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::time::resume();
    // Lets the task run that forgets the list.
    tokio::task::yield_now().await;
    assert_eq!(folder.find(&search, "", "txt").await, ["a.txt", "b.txt"]);
    assert_eq!(search.lists.lock().await.len(), 1);
}

#[tokio::test]
async fn a_folder_with_very_many_files_is_searched_in_part_and_fast() {
    let folder = Folder::with(&["top.txt"]);
    for number in 0..20_100 {
        let path = folder.at(&format!("a/{}", number % 200));
        if number < 200 {
            fs::create_dir_all(&path).unwrap();
        }
        fs::write(path.join(format!("file{number}.txt")), "").unwrap();
    }
    let search = FileSearch::default();
    let mut times = Vec::new();
    for query in ["top", "t", "", "file123", "zzz"] {
        let params = FsSearchParams {
            cwd: String::new(),
            query: query.to_string(),
            limit: None,
        };
        let started = Instant::now();
        let found = search
            .search(&folder.rules(false), |_| false, params)
            .await
            .unwrap();
        times.push(started.elapsed());
        assert!(found.truncated);
        assert!(query != "top" || found.entries[0].path == "top.txt");
    }
    // The fastest of several, because the computer may have other work.
    let fastest = times[1..].iter().min().unwrap();
    assert!(*fastest < Duration::from_millis(200), "{times:?}");
}

#[tokio::test]
async fn a_search_needs_a_folder_that_is_allowed() {
    let folder = Folder::with(&["file"]);
    for (cwd, code) in [
        ("gone", ErrorCode::CwdInvalid),
        ("file", ErrorCode::CwdInvalid),
        ("..", ErrorCode::PathOutsideRoot),
    ] {
        let params = FsSearchParams {
            cwd: cwd.to_string(),
            query: String::new(),
            limit: None,
        };
        let search = FileSearch::default();
        let error = search
            .search(&folder.rules(false), |_| false, params)
            .await
            .unwrap_err();
        assert_eq!(error.code(), code, "{cwd}: {}", error.message);
    }
}
