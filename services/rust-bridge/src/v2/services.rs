//! What the methods work with besides the core.

use super::Edge;
use crate::{
    core::{
        hub::Change,
        model::{BridgeView, Feature, JobState, Ms},
    },
    paths::PathRules,
    preview::BrowserPreviewService,
    services::{
        blocking, fs::FileSearch, push::Push, quiet_program, terminal::Terminal, update::Updater,
        uploads::Uploads,
    },
    voice::resolve_transcription_auth,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::Duration,
};
use tokio::{
    select,
    sync::{Mutex as Turn, Notify, OwnedMutexGuard},
    time::interval,
};

/// How often the bridge asks whether there is a newer version.
const LOOK: Duration = Duration::from_secs(6 * 60 * 60);
/// How often it reads how far a job is.
const READ: Duration = Duration::from_secs(1);

pub struct Services {
    pub paths: PathRules,
    pub uploads: Uploads,
    pub search: FileSearch,
    pub terminal: Terminal,
    pub updater: Updater,
    pub push: Push,
    pub(crate) preview: Arc<BrowserPreviewService>,
    pub started_at: Ms,
    /// The bridge stops.
    pub ending: Arc<AtomicBool>,
    /// How many shipped apps are connected.
    pub shipped_apps: Arc<AtomicU64>,
    /// By folder. Git refuses to change the index of a repository twice at the same time.
    git: Mutex<HashMap<String, Arc<Turn<()>>>>,
    /// A job was started.
    pub(super) job: Notify,
}

impl Services {
    /// Previews go to `preview`, which another port of the bridge serves.
    pub(crate) fn new(
        paths: PathRules,
        uploads: Uploads,
        terminal: Terminal,
        push: Push,
        preview: Arc<BrowserPreviewService>,
        started_at: Ms,
        ending: Arc<AtomicBool>,
    ) -> Self {
        Self {
            paths,
            uploads,
            search: FileSearch::default(),
            terminal,
            updater: Updater::discover(),
            push,
            preview,
            started_at,
            ending,
            shipped_apps: Arc::default(),
            git: Mutex::default(),
            job: Notify::new(),
        }
    }

    /// What this computer can do. `Edge::features` holds it from the start on.
    pub async fn features(&self) -> Vec<Feature> {
        // Git fails when nobody takes what it writes.
        let git = quiet_program("git").arg("--version").output().await;
        let has_voice = blocking(resolve_transcription_auth).await.is_ok();
        let has = [
            (Feature::Git, git.is_ok_and(|git| git.status.success())),
            (Feature::Terminal, self.terminal.is_enabled()),
            (Feature::Voice, has_voice),
            (Feature::Preview, self.preview.is_available()),
            (Feature::Push, true),
            (Feature::Update, self.updater.can_update()),
        ];
        let has = has.into_iter().filter(|(_, has)| *has);
        has.map(|(feature, _)| feature).collect()
    }

    /// Waits until nothing else changes the index in this folder.
    pub(super) async fn index(&self, cwd: &str) -> OwnedMutexGuard<()> {
        let turn = {
            let mut turns = self.git.lock().unwrap_or_else(PoisonError::into_inner);
            turns.retain(|_, turn| Arc::strong_count(turn) > 1);
            turns.entry(cwd.to_string()).or_default().clone()
        };
        turn.lock_owned().await
    }
}

impl Edge {
    /// The answer to `bridge.status`. It reads a file.
    pub fn status(&self) -> BridgeView {
        let services = &self.services;
        let shipped = services.shipped_apps.load(Ordering::Relaxed);
        services.updater.status(
            services.ending.load(Ordering::SeqCst),
            services.started_at,
            self.front.sockets().len() as u64 + shipped,
        )
    }

    /// Tells the apps of a newer version, and how far an update or a restart is, for as long as the
    /// future is polled. The script writes the result when the next bridge runs already.
    pub async fn tell_updates(self: Arc<Self>) {
        let (mut look, mut read) = (interval(LOOK), interval(READ));
        let mut told: Option<BridgeView> = None;
        loop {
            let runs = |view: &BridgeView| {
                let job = view.update.as_ref();
                job.is_some_and(|job| job.state == JobState::Running)
            };
            select! {
                _ = look.tick() => self.services.updater.look_for_update().await,
                _ = read.tick(), if told.as_ref().is_some_and(runs) => {}
                () = self.services.job.notified() => {}
            }
            let edge = self.clone();
            let Ok(view) = blocking(move || Ok(edge.status())).await else {
                continue;
            };
            let is_news = told.as_ref().is_none_or(|told| {
                (&told.update, &told.latest_version) != (&view.update, &view.latest_version)
            });
            if is_news {
                self.hub.publish(Change::Bridge(view.clone()));
                told = Some(view);
            }
        }
    }
}
