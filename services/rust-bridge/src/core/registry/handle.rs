//! The way to a session.

use super::{Loaded, Registry};
use crate::core::{
    api::{Guard, Outgoing, QueueChange, Reply, SessionApi, Whole},
    model::{
        HistoryPage, Lock, Opened, OptionValue, Part, PartChunk, QueueResult, Rev, SendResult,
        SessionDetail, SessionId, StopResult,
    },
};
use std::sync::Arc;

/// There is one for every id. When there is no such session, its calls say so.
pub struct Handle {
    pub registry: Arc<Registry>,
    pub id: SessionId,
}

impl Handle {
    fn call<T: Send + 'static>(
        &self,
        call: impl FnOnce(&dyn Loaded) -> Reply<T> + Send + 'static,
    ) -> Reply<T> {
        self.registry.call(&self.id, call)
    }
}

impl SessionApi for Handle {
    fn open(&self, have: Option<Rev>, limit: usize) -> Reply<(Opened, Guard)> {
        let registry = &self.registry;
        registry.call_now(&self.id, |session| session.open(have, limit))
    }

    fn detail(&self) -> Reply<SessionDetail> {
        self.call(|session| session.detail())
    }

    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>> {
        self.call(move |session| session.whole(have))
    }

    fn history(&self, before: &str, limit: usize) -> Reply<HistoryPage> {
        let before = before.to_string();
        self.call(move |session| session.history(&before, limit))
    }

    fn part(
        &self,
        item_id: &str,
        part: Part,
        path: Option<&str>,
        offset: u64,
        limit: u64,
    ) -> Reply<PartChunk> {
        let (item_id, path) = (item_id.to_string(), path.map(str::to_string));
        self.call(move |session| session.part(&item_id, part, path.as_deref(), offset, limit))
    }

    fn send(&self, message: Outgoing) -> Reply<SendResult> {
        self.call(move |session| session.send(message))
    }

    fn stop(&self) -> Reply<StopResult> {
        self.call(|session| session.stop())
    }

    fn queue(&self, change: QueueChange) -> Reply<QueueResult> {
        self.call(move |session| session.queue(change))
    }

    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue> {
        let option_id = option_id.to_string();
        self.call(move |session| session.set_option(&option_id, value))
    }

    fn rename(&self, title: &str) -> Reply<String> {
        let title = title.to_string();
        self.call(move |session| session.rename(&title))
    }

    fn release(&self) -> Reply<Lock> {
        self.call(|session| session.release())
    }

    fn delete(&self) -> Reply<()> {
        self.call(|session| session.delete())
    }
}
