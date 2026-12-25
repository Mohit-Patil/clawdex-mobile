use super::FakeCore;
use crate::{
    core::model::HelloResult,
    legacy::{Edge, Services},
    paths::PathRules,
    services::{
        front::Front,
        git::tell_changed,
        preview::BrowserPreviewService,
        push::Push,
        uploads::{folder, Uploads},
        GitService, TerminalService, UpdateService,
    },
    state_dir::StateDir,
};
use std::{collections::HashSet, path::Path, sync::Arc, time::Instant};

/// The edge for the shipped apps on the fake core, for a bridge that works in `root`.
pub async fn old_edge(core: &FakeCore, root: &Path) -> Arc<Edge> {
    let uploads = folder(root);
    let paths = PathRules::new(root, false, &uploads, []);
    let hello: HelloResult = super::result("hello");
    let state = StateDir::at(root.join("state")).unwrap();
    let services = Services {
        git: Arc::new(GitService::new(root, false)),
        terminal: Arc::new(TerminalService::new(
            root.to_path_buf(),
            HashSet::new(),
            false,
            false,
        )),
        updater: Arc::new(UpdateService::discover()),
        preview: Arc::new(BrowserPreviewService::new(8787, 8788, None)),
        push: Push::new(state.clone(), root),
        front: Front::new(),
        uploads: Uploads::new(root, state),
        features: hello.features,
        connected: Arc::default(),
        paths: paths.clone(),
    };
    tokio::spawn(tell_changed(&core.hub(), paths));
    let agents = core.agents();
    Edge::start(
        Arc::new(core.clone()),
        agents,
        core.hub(),
        services,
        Instant::now(),
    )
}
