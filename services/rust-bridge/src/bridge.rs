//! Joins the parts of the bridge: the agents, the core on their connections, and the two edges on
//! the core.

use crate::{
    acp::process::reap_orphans,
    agents::{catalog::Catalog, supervisor::Supervisor, Env},
    clock,
    config::BridgeConfig,
    core::{hub::Hub, model::BridgeInfo, registry::Registry, session::loader},
    id::new_id,
    legacy,
    paths::PathRules,
    server::ws_v2::Sockets,
    services::{
        front::Front,
        git::tell_changed,
        preview::BrowserPreviewService,
        push::Push,
        terminal::Terminal,
        uploads::{folder, Uploads},
        GitService, TerminalService, UpdateService,
    },
    state_dir::StateDir,
    v2,
};
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};
use tokio::{join, task::spawn_blocking};

pub(crate) struct Bridge {
    supervisor: Arc<Supervisor>,
    registry: Arc<Registry>,
    pub(crate) old_apps: Arc<legacy::Edge>,
    /// Those of the new apps.
    pub(crate) sockets: Sockets,
}

impl Bridge {
    /// Waits for no agent. The error is a sentence for the person who started the bridge.
    pub(crate) async fn start(
        config: &BridgeConfig,
        (state, paths, uploads): (StateDir, PathRules, Uploads),
        preview: Arc<BrowserPreviewService>,
        ending: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let env = Env::current().map_err(|error| format!("no agent can run: {error}"))?;
        let catalog = Catalog::load(&env);
        for note in &catalog.notes {
            eprintln!("{note}");
        }
        let of_dead_bridge = state.clone();
        let reaped = spawn_blocking(move || reap_orphans(&of_dead_bridge)).await;
        if let Some(count) = reaped.ok().map(|agents| agents.len()).filter(|it| *it > 0) {
            eprintln!("ended {count} agents that a bridge had left behind");
        }
        let (hub, root) = (Hub::new(), paths.root().to_path_buf());
        let now: clock::Clock = Arc::new(clock::now);
        let supervisor = Supervisor::new(
            catalog,
            env,
            root.clone(),
            state.clone(),
            hub.clone(),
            now.clone(),
        );
        let load = loader(folder(&root));
        let agents = supervisor.clone();
        let registry = Registry::start(agents.clone(), hub.clone(), state.clone(), now, load);

        let front = Front::new();
        let push = Push::new(state.clone(), &root);
        let terminal = Terminal::new(
            !config.disable_terminal_exec,
            config.terminal_allowed_commands.iter().cloned(),
        );
        let services = v2::Services::new(
            paths.clone(),
            uploads.clone(),
            terminal,
            push.clone(),
            preview.clone(),
            clock::now(),
            ending,
        );
        let features = services.features().await;
        let info = BridgeInfo {
            id: state.bridge_id(),
            instance_id: new_id("in", clock::now()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            name: computer_name(),
            platform: platform(),
            now: clock::now(),
            root: root.to_string_lossy().into_owned(),
            allow_outside_root: config.allow_outside_root_cwd,
        };

        // Whoever listens to the hub is there before the agents say something.
        let core = registry.clone();
        let pushes = push.clone();
        let pushes = pushes.run(core, agents.clone(), &hub, front.clone(), info.clone());
        tokio::spawn(pushes);
        tokio::spawn(tell_changed(&hub, paths.clone()));
        let old = legacy::Services {
            git: Arc::new(GitService::new(&root, config.allow_outside_root_cwd)),
            terminal: Arc::new(TerminalService::new(
                root.clone(),
                config.terminal_allowed_commands.clone(),
                config.disable_terminal_exec,
                config.allow_outside_root_cwd,
            )),
            updater: Arc::new(UpdateService::discover()),
            preview,
            push,
            front: front.clone(),
            uploads,
            features: features.clone(),
            connected: services.shipped_apps.clone(),
            paths,
        };
        let old_apps = legacy::Edge::start(
            registry.clone(),
            agents.clone(),
            hub.clone(),
            old,
            Instant::now(),
        );
        let edge = Arc::new(v2::Edge {
            core: registry.clone(),
            agents,
            hub,
            front,
            bridge: info,
            features,
            services,
        });
        tokio::spawn(edge.clone().tell_updates());

        let core = registry.clone();
        supervisor.run(move |list| core.listed(list));
        Ok(Self {
            supervisor,
            registry,
            old_apps,
            sockets: Sockets::new(edge),
        })
    }

    /// Ends the turns, the agents and the sockets. Takes eight seconds at the most.
    pub(crate) async fn shutdown(self) {
        join!(self.supervisor.shutdown(), self.sockets.close());
        let index = self.registry.index.clone();
        if spawn_blocking(move || index.save_marks()).await.is_err() {
            eprintln!("writing the marks of the sessions failed");
        }
    }
}

/// The build target, as the packages of the bridge name it.
fn platform() -> String {
    let system = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let processor = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "arm" => "armv7l",
        other => other,
    };
    format!("{system}-{processor}")
}

#[cfg(unix)]
fn computer_name() -> String {
    let mut name = [0_u8; 256];
    // The last byte stays 0, whatever the system writes.
    let failed = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } != 0;
    let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
    let name = String::from_utf8_lossy(name);
    // macOS adds the domain of its own network.
    let name = name.trim_end_matches(".local");
    if failed || name.is_empty() {
        return "Computer".to_string();
    }
    name.to_string()
}

#[cfg(not(unix))]
fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Computer".to_string())
}
