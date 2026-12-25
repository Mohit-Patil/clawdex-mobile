//! Updates and restarts the bridge (docs/bridge-protocol.md, section 8.1). The script
//! `bridge-self-update.js` does the work, because it goes on when this bridge has ended. It writes
//! how far it is into a file, which the old bridge and the new one read.

use super::legacy;
use crate::{
    core::{
        error::{CoreError, Result},
        model::{BridgeView, ErrorCode, InstallKind, Job, JobState, Ms},
    },
    state_dir::replace_file,
};
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::{Mutex, PoisonError},
    time::Duration,
};
use tokio::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const REGISTRY: &str = "https://registry.npmjs.org/-/package/clawdex-mobile/dist-tags";

const SCRIPT: &str = "scripts/bridge-self-update.js";

/// About the last job.
const STATUS: &str = ".bridge-update-status.json";

/// A job that wrote nothing for so long died with its script.
const SILENCE: TimeDelta = TimeDelta::minutes(15);

pub struct Updater {
    /// The folder of the package that this program lies in.
    package: Option<PathBuf>,
    /// Where `clawdex init` was run.
    workspace: Option<PathBuf>,
    node: OsString,
    registry: String,
    /// The latest version, as the registry last answered.
    latest: Mutex<Option<String>>,
    /// Held while a job starts: two of them would install over each other.
    starting: Mutex<()>,
}

impl Updater {
    pub fn discover() -> Self {
        Self::new(&env::current_exe().unwrap_or_default(), |name| {
            env::var_os(name)
        })
    }

    /// The updater of the bridge `program`. The launcher `start-bridge-secure.js` sets both
    /// variables.
    fn new(program: &Path, variable: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name| variable(name).filter(|value| !value.is_empty());
        let package = program.ancestors().find(|folder| {
            folder.join("package.json").is_file()
                && folder.join("scripts/start-bridge-secure.js").is_file()
        });
        Self {
            package: package.map(Path::to_path_buf),
            workspace: set("CLAWDEX_WORKSPACE_ROOT").map(PathBuf::from),
            node: set("CLAWDEX_NODE_BIN").unwrap_or_else(|| "node".into()),
            registry: REGISTRY.to_string(),
            latest: Mutex::default(),
            starting: Mutex::default(),
        }
    }

    /// Asks the registry for the latest version. Without an answer, what it said before stays.
    pub async fn look_for_update(&self) {
        #[derive(Deserialize)]
        struct Tags {
            latest: String,
        }
        let tags = async {
            let client = reqwest::Client::builder().timeout(Duration::from_secs(4));
            let answer = client.build()?.get(&self.registry).send().await?;
            answer.error_for_status()?.json::<Tags>().await
        };
        if let Ok(tags) = tags.await {
            *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(tags.latest);
        }
    }

    /// The answer to `bridge.status`, at once. The params are what only the server knows.
    pub fn status(&self, shutting_down: bool, started_at: Ms, clients: u64) -> BridgeView {
        let latest = self.latest();
        BridgeView {
            version: VERSION.to_string(),
            update_available: latest.as_deref().is_some_and(|one| is_newer(one, VERSION)),
            latest_version: latest,
            install_kind: self.install_kind(),
            can_update: self.can_update(),
            can_restart: self.usable_package().is_some(),
            update: self.last_job().map(JobFile::job),
            shutting_down,
            started_at,
            clients,
        }
    }

    /// Installs a version, or the latest one, and starts the bridge again. While a job runs, the
    /// answer is that job.
    pub async fn start_update(&self, version: Option<&str>) -> Result<Job> {
        self.update(version).await.map(JobFile::job)
    }

    /// Starts the bridge again. While a job runs, the answer is that job.
    pub fn start_restart(&self) -> Result<Job> {
        self.restart().map(JobFile::job)
    }

    async fn update(&self, version: Option<&str>) -> Result<JobFile> {
        let Some(package) = self.usable_package().filter(|_| self.can_update()) else {
            let message =
                "This bridge cannot update itself. Run `clawdex upgrade` on the computer.";
            return Err(not_supported("update", message));
        };
        let version = match version.map(str::trim) {
            None | Some("" | "latest") => {
                self.look_for_update().await;
                // Without an answer, npm finds out. It may be set up for another registry.
                self.latest().unwrap_or_else(|| "latest".to_string())
            }
            Some(version) => version.to_string(),
        };
        let fits = |char: char| char.is_ascii_alphanumeric() || matches!(char, '.' | '-' | '_');
        if !version.chars().all(fits) {
            let error = CoreError::new(ErrorCode::InvalidParams, "A version looks like 6.0.1.");
            return Err(error.with(|data| data.field = Some("version".to_string())));
        }
        let message = format!("Installing clawdex-mobile@{version}");
        self.start(package, "update", version, message)
    }

    fn restart(&self) -> Result<JobFile> {
        let Some(package) = self.usable_package() else {
            let message = "This bridge cannot restart itself. Restart it on the computer.";
            return Err(not_supported("restart", message));
        };
        let message = "Restarting the bridge".to_string();
        self.start(package, "restart", VERSION.to_string(), message)
    }

    fn start(
        &self,
        package: &Path,
        action: &str,
        version: String,
        message: String,
    ) -> Result<JobFile> {
        let _one = self.starting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = self.last_job().filter(|job| job.completed_at.is_none()) {
            return Ok(running);
        }
        let now = Utc::now();
        let log = package.join(".bridge-updater.log");
        let job = JobFile {
            state: "scheduled".to_string(),
            job_id: format!(
                "bridge-{action}-{}-{}",
                now.timestamp_millis(),
                process::id()
            ),
            target_version: version,
            message,
            updated_at: iso(now),
            started_at: Some(iso(now)),
            completed_at: None,
            log_path: Some(log.to_string_lossy().into_owned()),
        };
        let started = self.run_script(package, action, &job, &log);
        started.map_err(|error| {
            let message = format!("The bridge cannot start the {action}: {error}.");
            CoreError::new(ErrorCode::Internal, message)
        })?;
        Ok(job)
    }

    fn run_script(
        &self,
        package: &Path,
        action: &str,
        job: &JobFile,
        log: &Path,
    ) -> io::Result<()> {
        let output = OpenOptions::new().create(true).append(true).open(log);
        let output = output.map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{} cannot be written: {error}", log.display()),
            )
        })?;
        let errors = output.try_clone()?;
        // Before the script starts: it writes the file too, and the last word must be its own.
        let status = package.join(STATUS);
        replace_file(&status, &serde_json::to_vec(job)?)?;
        let mut command = Command::new(&self.node);
        command
            .arg(package.join(SCRIPT))
            .args(["--action", action])
            .args(["--job-id", &job.job_id])
            .args(["--bridge-pid", &process::id().to_string()])
            .args(["--version", &job.target_version])
            .arg("--status-path")
            .arg(&status)
            .arg("--log-path")
            .arg(log)
            .args(["--started-at", &job.updated_at])
            .current_dir(package)
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors);
        // The script stops this bridge. It must not end with it.
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        {
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        command.spawn().map(drop).map_err(|error| {
            // Otherwise it would say that the job runs.
            let _ = fs::remove_file(&status);
            match error.kind() {
                io::ErrorKind::NotFound => {
                    io::Error::new(error.kind(), "Node.js was not found on this computer")
                }
                _ => error,
            }
        })
    }

    /// The running job or the last one.
    fn last_job(&self) -> Option<JobFile> {
        // The script does not replace the file in one step, so for a moment it can be unreadable.
        let file = fs::read(self.package.as_ref()?.join(STATUS)).ok()?;
        let mut job: JobFile = serde_json::from_slice(&file).ok()?;
        let updated = DateTime::parse_from_rfc3339(&job.updated_at).unwrap_or_default();
        if job.completed_at.is_none() && Utc::now() - updated.to_utc() > SILENCE {
            job.state = "failed".to_string();
            job.message = "This did not finish. The log on the computer says more.".to_string();
            job.completed_at = Some(job.updated_at.clone());
        }
        Some(job)
    }

    fn latest(&self) -> Option<String> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn can_update(&self) -> bool {
        self.install_kind() == InstallKind::PublishedCli && self.usable_package().is_some()
    }

    /// The package, when its script is able to start the bridge again.
    fn usable_package(&self) -> Option<&Path> {
        let package = self.package.as_deref()?;
        let mut folders = self.workspace.as_deref().into_iter().chain([package]);
        let is_set_up = folders.any(|folder| folder.join(".env.secure").is_file());
        (is_set_up && package.join(SCRIPT).is_file()).then_some(package)
    }

    fn install_kind(&self) -> InstallKind {
        let Some(package) = &self.package else {
            return InstallKind::Unknown;
        };
        if package.join("services/rust-bridge/src").is_dir() && package.join("apps/mobile").is_dir()
        {
            InstallKind::SourceCheckout
        } else if package.join("bin/clawdex.js").is_file() && package.join(SCRIPT).is_file() {
            InstallKind::PublishedCli
        } else {
            InstallKind::Unknown
        }
    }
}

/// The file about the last job. The released apps get it as it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobFile {
    state: String,
    job_id: String,
    target_version: String,
    message: String,
    updated_at: String,
    started_at: Option<String>,
    /// Missing while the job runs.
    completed_at: Option<String>,
    log_path: Option<String>,
}

impl JobFile {
    fn job(self) -> Job {
        let ms = |time: &str| {
            let time = DateTime::parse_from_rfc3339(time);
            time.map(|time| time.timestamp_millis()).ok()
        };
        let is_restart = self.job_id.starts_with("bridge-restart");
        Job {
            state: match (self.state.as_str(), &self.completed_at) {
                (_, None) => JobState::Running,
                ("completed", _) => JobState::Succeeded,
                _ => JobState::Failed,
            },
            target_version: (!is_restart).then_some(self.target_version),
            started_at: self.started_at.as_deref().and_then(ms).unwrap_or_default(),
            finished_at: self.completed_at.as_deref().and_then(ms),
            message: self.message,
            job_id: self.job_id,
        }
    }
}

/// Whether version `one` comes after `other`. A pre-release comes before its release.
fn is_newer(one: &str, other: &str) -> bool {
    let parts = |version: &str| {
        let (numbers, pre) = version.split_once('-').unwrap_or((version, ""));
        let numbers: Option<Vec<u64>> = numbers.split('.').map(|part| part.parse().ok()).collect();
        Some((numbers?, pre.is_empty()))
    };
    matches!((parts(one), parts(other)), (Some(one), Some(other)) if one > other)
}

fn iso(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn not_supported(capability: &str, message: &str) -> CoreError {
    let error = CoreError::new(ErrorCode::NotSupported, message);
    error.with(|data| data.capability = Some(capability.to_string()))
}

/// The same for the released apps.
pub(crate) struct UpdateService(Updater);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeRuntimeInfo {
    version: String,
    install_kind: InstallKind,
    self_update_supported: bool,
    safe_restart_supported: bool,
    latest_version: Option<String>,
    updater_status: Option<JobFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUpdateStartResponse {
    ok: bool,
    job_id: String,
    target_version: String,
    message: String,
    log_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeRestartStartResponse {
    ok: bool,
    job_id: String,
    message: String,
    log_path: Option<String>,
}

impl UpdateService {
    pub(crate) fn discover() -> Self {
        Self(Updater::discover())
    }

    pub(crate) fn is_self_update_supported(&self) -> bool {
        self.0.can_update()
    }

    pub(crate) async fn runtime_info(&self) -> BridgeRuntimeInfo {
        self.0.look_for_update().await;
        BridgeRuntimeInfo {
            version: VERSION.to_string(),
            install_kind: self.0.install_kind(),
            self_update_supported: self.0.can_update(),
            safe_restart_supported: self.0.usable_package().is_some(),
            latest_version: self.0.latest(),
            updater_status: self.0.last_job(),
        }
    }

    pub(crate) async fn start_update(
        &self,
        version: Option<&str>,
    ) -> legacy::Result<BridgeUpdateStartResponse> {
        let job = self.0.update(version).await.map_err(legacy::error)?;
        Ok(BridgeUpdateStartResponse {
            ok: true,
            message: format!(
                "Bridge update scheduled for {}. The bridge will disconnect briefly and should restart automatically.",
                job.target_version
            ),
            job_id: job.job_id,
            target_version: job.target_version,
            log_path: job.log_path,
        })
    }

    pub(crate) fn start_restart(&self) -> legacy::Result<BridgeRestartStartResponse> {
        let job = self.0.restart().map_err(legacy::error)?;
        Ok(BridgeRestartStartResponse {
            ok: true,
            job_id: job.job_id,
            message: "Bridge restart scheduled. The bridge will disconnect briefly and should restart automatically."
                .to_string(),
            log_path: job.log_path,
        })
    }
}

#[cfg(all(test, unix))]
mod tests;
