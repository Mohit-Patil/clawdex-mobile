//! One session in memory (design, chapter 5). An actor alone decides everything about it: the calls
//! of the apps, the messages of the agent and the time come to it one after the other. It never
//! waits for the agent: it writes a call, remembers what it waits for and goes on.

mod actor;
mod attach;
mod options;
mod queue;
mod requests;
#[cfg(test)]
mod tests;
mod turns;

use super::{
    api::{Answer, Guard, OptionChange, Outgoing, QueueChange, Reply, SessionApi, Whole},
    error::{CoreError, Result},
    model::{
        ErrorCode, HistoryPage, Lock, Opened, OptionValue, Part, PartChunk, QueueResult, Resolved,
        ResolvingClient, Rev, SendResult, SessionDetail, StopResult,
    },
    registry::{no_session, Load, Loaded},
};
use actor::Actor;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio::sync::{mpsc, oneshot};

/// A call in line. The actor runs it.
type Call = Box<dyn FnOnce(&mut Actor) + Send>;

/// Gets the answer to a call. When it is dropped, the session is gone. An error of `send` means that
/// nobody waits for the answer any more.
type Respond<T> = oneshot::Sender<Result<T>>;

struct Session {
    calls: mpsc::UnboundedSender<Call>,
    bytes: Arc<AtomicUsize>,
}

/// What the registry loads its sessions with. The images that an agent sends go to `uploads`, into a
/// folder for every month.
pub fn loader(uploads: PathBuf) -> Box<Load> {
    Box::new(move |registry, id, new| {
        let (calls, waiting) = mpsc::unbounded_channel();
        let bytes = Arc::new(AtomicUsize::new(0));
        let own_calls = (calls.clone(), waiting);
        let uploads = uploads.clone();
        let actor = Actor::new(registry.clone(), id, new, own_calls, bytes.clone(), uploads);
        if let Some(actor) = actor {
            tokio::spawn(actor.run());
        }
        Arc::new(Session { calls, bytes })
    })
}

impl Session {
    /// Puts a call in line that is answered later, or by somebody else.
    fn ask<T: Send + 'static>(
        &self,
        call: impl FnOnce(&mut Actor, Respond<T>) + Send + 'static,
    ) -> Reply<T> {
        let (respond, answer) = oneshot::channel();
        // An error means that the session is gone. `respond` is dropped then.
        let _ = self.calls.send(Box::new(move |actor| call(actor, respond)));
        Box::pin(async { answer.await.unwrap_or_else(|_| Err(no_session())) })
    }

    /// Reads what is in memory.
    fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&mut Actor) -> Result<T> + Send + 'static,
    ) -> Reply<T> {
        self.ask(|actor, respond| {
            // Text that is not published yet would come again as an event.
            actor.commit();
            let _ = respond.send(read(actor));
        })
    }

    fn not_supported<T: Send + 'static>(&self) -> Reply<T> {
        let error = CoreError::new(ErrorCode::NotSupported, "This is not possible yet.");
        Box::pin(async { Err(error) })
    }
}

impl SessionApi for Session {
    fn open(&self, have: Option<Rev>, limit: usize) -> Reply<(Opened, Guard)> {
        self.read(move |actor| Ok((actor.timeline.open(have, limit), Guard::new(|| ()))))
    }

    fn detail(&self) -> Reply<SessionDetail> {
        self.read(|actor| Ok(actor.timeline.detail()))
    }

    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>> {
        self.read(move |actor| Ok(actor.timeline.whole(have)))
    }

    fn history(&self, before: &str, limit: usize) -> Reply<HistoryPage> {
        let before = before.to_string();
        self.read(move |actor| actor.timeline.page_before(&before, limit))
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
        self.read(move |actor| {
            let timeline = &actor.timeline;
            timeline.part(&item_id, part, path.as_deref(), offset, limit)
        })
    }

    fn send(&self, message: Outgoing) -> Reply<SendResult> {
        self.ask(|actor, respond| actor.send(message, respond))
    }

    fn stop(&self) -> Reply<StopResult> {
        self.ask(|actor, respond| {
            let _ = respond.send(Ok(actor.stop()));
        })
    }

    fn queue(&self, change: QueueChange) -> Reply<QueueResult> {
        self.ask(|actor, respond| actor.change_queue(change, respond))
    }

    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue> {
        let option_id = option_id.to_string();
        self.ask(|actor, respond| actor.set_option(option_id, value, respond))
    }

    fn rename(&self, _title: &str) -> Reply<String> {
        self.not_supported()
    }

    fn release(&self) -> Reply<Lock> {
        self.not_supported()
    }

    fn delete(&self) -> Reply<()> {
        self.not_supported()
    }
}

impl Loaded for Session {
    fn row_changed(&self) {
        let _ = self.calls.send(Box::new(Actor::row_changed));
    }

    fn apply(&self, options: Vec<OptionChange>) -> Reply<()> {
        self.ask(|actor, respond| actor.apply(options, respond))
    }

    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved> {
        let request_id = request_id.to_string();
        self.ask(move |actor, respond| {
            let _ = respond.send(actor.resolve(&request_id, answer, by));
        })
    }

    fn bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    fn make_room(&self) {}
}
