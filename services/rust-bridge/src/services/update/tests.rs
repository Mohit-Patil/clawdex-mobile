//! The script is another one here. What it is started with and what it writes into its file is the
//! contract with `scripts/bridge-self-update.js`.

use super::*;
use crate::core::model::JobState::{Failed, Running, Succeeded};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread,
};
use tempfile::TempDir;

/// What `npm install -g` and `clawdex init` leave on a computer.
struct Install {
    updater: Updater,
    folder: TempDir,
}

impl Install {
    fn new() -> Self {
        Self::without(&[])
    }

    /// The npm registry cannot be reached. A shell stands for Node.js, and the script only writes
    /// down what it is asked to do and what the file says at that time.
    fn without(missing: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let files = [
            ("package/package.json", ""),
            ("package/bin/clawdex.js", ""),
            ("package/scripts/start-bridge-secure.js", ""),
            (
                "package/scripts/bridge-self-update.js",
                "printf '%s\\n' \"$0\" \"$@\" \"$(cat .bridge-update-status.json)\" >arguments",
            ),
            ("package/vendor/bridge", ""),
            ("workspace/.env.secure", ""),
        ];
        for (file, text) in files.iter().filter(|file| !missing.contains(&file.0)) {
            write(&folder.path().join(file), text);
        }
        make_pipe(&folder);
        let program = folder.path().join("package/vendor/bridge");
        let mut updater = Updater::new(&program, |name| match name {
            "CLAWDEX_WORKSPACE_ROOT" => Some(folder.path().join("workspace").into()),
            "CLAWDEX_NODE_BIN" => Some("/bin/sh".into()),
            _ => None,
        });
        updater.registry = String::new();
        Self { updater, folder }
    }

    fn package(&self, file: &str) -> String {
        let file = self.folder.path().join("package").join(file);
        file.to_string_lossy().into_owned()
    }

    /// What the script writes about a job.
    fn script_writes(&self, state: &str, updated_at: DateTime<Utc>, ended: bool) {
        let job = json!({
            "jobId": "bridge-update-1-2",
            "targetVersion": "6.1.0",
            "startedAt": "2026-01-02T03:04:05.006Z",
            "logPath": null,
            "state": state,
            "message": "In words.",
            "completedAt": ended.then(|| iso(updated_at)),
            "updatedAt": iso(updated_at),
        });
        fs::write(self.package(STATUS), job.to_string()).unwrap();
    }

    fn status(&self) -> BridgeView {
        self.updater.status(false, 1_000, 2)
    }

    fn job(&self) -> Option<Job> {
        self.status().update
    }
}

/// The script waits at this pipe until a test reads what it was started with.
fn make_pipe(folder: &TempDir) {
    let pipe = folder.path().join("package/arguments");
    let made = process::Command::new("mkfifo").arg(pipe).status();
    assert!(made.unwrap().success());
}

/// What the script was started with. Waits until it was.
fn arguments(folder: &TempDir) -> Vec<String> {
    let pipe = folder.path().join("package/arguments");
    let (send, receive) = mpsc::channel();
    let reader = pipe.clone();
    thread::spawn(move || send.send(fs::read_to_string(reader).unwrap()));
    let arguments = receive.recv_timeout(Duration::from_secs(20)).unwrap();
    // What this process has open, a program that another test starts has for a moment, too. The
    // next script would take it for the reader and not wait.
    fs::remove_file(pipe).unwrap();
    make_pipe(folder);
    arguments.lines().map(str::to_string).collect()
}

fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// Answers one question like the registry, with this latest version.
fn registry(latest: &str) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    let tags = format!("{{\"latest\":\"{latest}\",\"next\":\"100.0.0-next\"}}");
    thread::spawn(move || {
        let mut client = server.accept().unwrap().0;
        let _ = client.read(&mut [0; 4096]);
        let size = tags.len();
        let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n{tags}");
        client.write_all(answer.as_bytes()).unwrap();
    });
    url
}

#[test]
fn an_ordinary_install_can_update_itself() {
    let can = |install: Install| {
        let status = install.status();
        (status.install_kind, status.can_update, status.can_restart)
    };
    assert_eq!(can(Install::new()), (InstallKind::PublishedCli, true, true));

    // Nobody ran `clawdex init`, so there are no settings to start with.
    let install = Install::without(&["workspace/.env.secure"]);
    let error = install.updater.start_restart().unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);
    assert_eq!(error.data.capability.as_deref(), Some("restart"));
    assert_eq!(can(install), (InstallKind::PublishedCli, false, false));

    let install = Install::without(&["workspace/.env.secure"]);
    write(Path::new(&install.package(".env.secure")), "");
    assert_eq!(can(install), (InstallKind::PublishedCli, true, true));

    let install = Install::new();
    for folder in ["services/rust-bridge/src", "apps/mobile"] {
        fs::create_dir_all(install.package(folder)).unwrap();
    }
    assert_eq!(can(install), (InstallKind::SourceCheckout, false, true));

    let install = Install::without(&["package/package.json"]);
    assert_eq!(can(install), (InstallKind::Unknown, false, false));
}

#[tokio::test]
async fn one_job_at_a_time() {
    let install = Install::new();
    assert_eq!(install.job(), None);
    let update = install.updater.start_update(Some(" 6.1.0 ")).await.unwrap();
    assert_eq!((update.state, update.finished_at), (Running, None));
    assert_eq!(update.target_version.as_deref(), Some("6.1.0"));
    assert_eq!(update.message, "Installing clawdex-mobile@6.1.0");
    let expected = |action: &str, job: &Job, version: &str| {
        let started = DateTime::from_timestamp_millis(job.started_at).unwrap();
        let file = fs::read_to_string(install.package(STATUS)).unwrap();
        let arguments = [
            [&install.package(SCRIPT), "--action", action],
            ["--job-id", &job.job_id, "--bridge-pid"],
            [&process::id().to_string(), "--version", version],
            ["--status-path", &install.package(STATUS), "--log-path"],
            [
                &install.package(".bridge-updater.log"),
                "--started-at",
                &iso(started),
            ],
        ];
        format!("{}\n{file}", arguments.concat().join("\n"))
    };
    assert_eq!(
        arguments(&install.folder).join("\n"),
        expected("update", &update, "6.1.0")
    );

    // Nothing else starts while it runs. Every app hears of the same job.
    assert_eq!(install.job(), Some(update.clone()));
    assert_eq!(install.updater.start_restart().unwrap(), update);
    assert_eq!(install.updater.start_update(None).await.unwrap(), update);

    install.script_writes("completed", Utc::now(), true);
    let restart = install.updater.start_restart().unwrap();
    assert_eq!((restart.state, &restart.target_version), (Running, &None));
    assert_eq!(restart.message, "Restarting the bridge");
    assert_eq!(
        arguments(&install.folder).join("\n"),
        expected("restart", &restart, VERSION)
    );
}

#[test]
fn a_job_ends_in_one_of_two_ways() {
    let install = Install::new();
    let now = Utc::now();
    let cases = [
        ("upgrading", now, false, Running),
        (
            "waitingForHealth",
            now - TimeDelta::minutes(14),
            false,
            Running,
        ),
        ("completed", now, true, Succeeded),
        ("recovered", now, true, Failed),
        ("failed", now, true, Failed),
    ];
    for (word, updated, ended, state) in cases {
        install.script_writes(word, updated, ended);
        let job = Job {
            job_id: "bridge-update-1-2".to_string(),
            state,
            target_version: Some("6.1.0".to_string()),
            message: "In words.".to_string(),
            started_at: 1_767_323_045_006,
            finished_at: ended.then(|| updated.timestamp_millis()),
        };
        assert_eq!(install.job(), Some(job), "{word}");
    }
    fs::write(install.package(STATUS), "{\"jobId\":").unwrap();
    assert_eq!(install.job(), None);
}

/// It must not block the next one for ever.
#[tokio::test]
async fn a_job_that_fell_silent_has_failed() {
    let install = Install::new();
    let updated = Utc::now() - TimeDelta::minutes(16);
    install.script_writes("upgrading", updated, false);
    let job = install.job().unwrap();
    assert_eq!(job.state, Failed);
    assert_eq!(job.finished_at, Some(updated.timestamp_millis()));
    assert_eq!(
        job.message,
        "This did not finish. The log on the computer says more."
    );
    let next = install.updater.start_restart().unwrap();
    assert_eq!(next.state, Running);
    assert_eq!(arguments(&install.folder)[4], next.job_id);
}

#[test]
fn a_script_that_cannot_start_is_no_job() {
    let fails = |install: Install, reason: &str| {
        let error = install.updater.start_restart().unwrap_err();
        assert_eq!(error.code(), ErrorCode::Internal);
        let start = format!("The bridge cannot start the restart: {reason}");
        assert!(error.message.starts_with(&start), "{}", error.message);
        assert_eq!(install.job(), None);
    };
    let mut install = Install::new();
    install.updater.node = install.package("missing").into();
    fails(install, "Node.js was not found on this computer.");

    // As when the package belongs to another user.
    let install = Install::new();
    let log = install.package(".bridge-updater.log");
    fs::create_dir(&log).unwrap();
    fails(install, &format!("{log} cannot be written: "));
}

#[tokio::test]
async fn the_registry_names_the_latest_version() {
    let mut install = Install::new();
    install.updater.look_for_update().await;
    let status = install.status();
    assert_eq!(
        (status.latest_version, status.update_available),
        (None, false)
    );

    install.updater.registry = registry("99.0.0");
    install.updater.look_for_update().await;
    // It answers only once. After that, the bridge knows what it was told.
    install.updater.look_for_update().await;
    let status = install.status();
    assert_eq!(status.latest_version.as_deref(), Some("99.0.0"));
    assert!(status.update_available);
    let job = install.updater.start_update(None).await.unwrap();
    assert_eq!(job.target_version.as_deref(), Some("99.0.0"));
    assert_eq!(arguments(&install.folder)[8], "99.0.0");

    install.updater.registry = registry(VERSION);
    install.updater.look_for_update().await;
    assert!(!install.status().update_available);
}

#[tokio::test]
async fn a_version_is_a_plain_word() {
    let install = Install::new();
    for version in [
        "6.0.0 --force",
        "../6.0.0",
        "6.0.0;ls",
        "https://example.com/x",
    ] {
        let error = install
            .updater
            .start_update(Some(version))
            .await
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidParams);
        assert_eq!(error.data.field.as_deref(), Some("version"));
    }
    // Nobody can say which version is the latest, so npm has to.
    let job = install.updater.start_update(Some("")).await.unwrap();
    assert_eq!(job.target_version.as_deref(), Some("latest"));
    assert_eq!(arguments(&install.folder)[8], "latest");
}

#[test]
fn versions_are_compared_by_their_numbers() {
    let newer = [
        ("6.0.1", "6.0.0"),
        ("6.0.10", "6.0.9"),
        ("10.0.0", "9.9.9"),
        ("6.0.0", "6.0.0-next.1"),
        ("6.1.0-next.1", "6.0.0"),
    ];
    for (one, other) in newer {
        assert!(
            is_newer(one, other) && !is_newer(other, one),
            "{one} {other}"
        );
    }
    for same in ["6.0.0", "latest", ""] {
        assert!(!is_newer(same, same));
    }
    assert!(!is_newer("latest", "6.0.0"));
}

#[tokio::test]
async fn released_apps_get_the_fields_that_they_know() {
    let Install {
        mut updater,
        folder,
    } = Install::new();
    updater.registry = registry("99.0.0");
    let service = UpdateService(updater);
    assert!(service.is_self_update_supported());
    let runtime = serde_json::to_value(service.runtime_info().await).unwrap();
    let expected = json!({
        "version": VERSION,
        "installKind": "publishedCli",
        "selfUpdateSupported": true,
        "safeRestartSupported": true,
        "latestVersion": "99.0.0",
        "updaterStatus": null,
    });
    assert_eq!(runtime, expected);

    let update = service.start_update(None).await.unwrap();
    let update = serde_json::to_value(update).unwrap();
    arguments(&folder);
    let log = folder.path().join("package/.bridge-updater.log");
    let expected = json!({
        "ok": true,
        "jobId": update["jobId"],
        "targetVersion": "99.0.0",
        "message": "Bridge update scheduled for 99.0.0. The bridge will disconnect briefly \
                    and should restart automatically.",
        "logPath": log,
    });
    assert_eq!(update, expected);

    let runtime = serde_json::to_value(service.runtime_info().await).unwrap();
    let job = &runtime["updaterStatus"];
    let expected = json!({
        "state": "scheduled",
        "jobId": update["jobId"],
        "targetVersion": "99.0.0",
        "message": "Installing clawdex-mobile@99.0.0",
        "updatedAt": job["startedAt"],
        "startedAt": job["startedAt"],
        "completedAt": null,
        "logPath": log,
    });
    assert!(job["startedAt"].is_string());
    assert_eq!(*job, expected);

    let restart = serde_json::to_value(service.start_restart().unwrap()).unwrap();
    let expected = json!({
        "ok": true,
        "jobId": update["jobId"],
        "message": "Bridge restart scheduled. The bridge will disconnect briefly and should \
                    restart automatically.",
        "logPath": log,
    });
    assert_eq!(restart, expected);
}
