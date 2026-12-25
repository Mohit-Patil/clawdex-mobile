//! What a person did to sessions and no agent keeps (design, section 8.2).

use super::Index;
use crate::{
    core::model::{Ms, SessionId},
    state_dir::StateFile,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ops::Not,
    sync::{Arc, PoisonError},
    time::Duration,
};
use tokio::{task::spawn_blocking, time::sleep};

/// Between two writes. A client that shows a session marks it as seen again and again.
const PAUSE: Duration = Duration::from_secs(2);

/// The content of `marks.json`. A session without a mark has the default one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    pub sessions: BTreeMap<SessionId, Mark>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mark {
    #[serde(skip_serializing_if = "Not::not")]
    pub archived: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<Ms>,
    /// For agents that store no title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl Index {
    /// Writes the marks when they changed: at once, and then not again for a while. Never returns.
    pub async fn keep_marks(self: Arc<Self>) {
        loop {
            self.marked.notified().await;
            let index = self.clone();
            if spawn_blocking(move || index.save_marks()).await.is_err() {
                eprintln!("writing the marks of the sessions failed");
            }
            sleep(PAUSE).await;
        }
    }

    /// Also for the moment before the bridge ends. It leaves the file alone when it has nothing new:
    /// the next bridge may already be there.
    pub fn save_marks(&self) {
        let mut saved = self.saved.lock().unwrap_or_else(PoisonError::into_inner);
        let marks = self.held().marks.clone();
        if *saved == marks {
            return;
        }
        match self.state.write(StateFile::Marks, &marks) {
            Ok(()) => *saved = marks,
            Err(error) => eprintln!("cannot write the marks of the sessions: {error}"),
        }
    }
}
