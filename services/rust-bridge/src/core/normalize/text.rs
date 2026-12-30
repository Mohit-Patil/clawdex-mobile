//! What the agent writes and thinks, and what a person writes in another client (section 7.2).

use super::{
    edits::with_slashes, facts::PROVIDER_ERROR, message_item, string, NoTurn, Step, StoreBlob,
};
use crate::{
    acp::profile::AgentProfile,
    core::model::{
        Item, ItemBody, ItemStatus, NoticeLevel, ShownBlock, UserBody, UserIntent, UserOrigin,
    },
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Whether the agent wrote this message of the person itself, to remember that it was stopped.
pub(super) fn is_own_message(profile: &AgentProfile, update: &Value) -> bool {
    let text = update.pointer("/content/text").and_then(Value::as_str);
    text.is_some_and(|text| profile.own_messages.contains(&text.trim()))
}

/// The two kinds of text that an agent streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Voice {
    Assistant,
    Thought,
}

impl Voice {
    pub(super) fn of(item: &Item) -> Option<Self> {
        match item.body {
            ItemBody::Assistant => Some(Self::Assistant),
            ItemBody::Thought => Some(Self::Thought),
            _ => None,
        }
    }
}

impl Step<'_> {
    /// `agent_message_chunk` and `agent_thought_chunk`.
    pub(super) fn agent_text(&mut self, voice: Voice, update: &Value) -> Result<(), NoTurn> {
        let text = self.shown(update.get("content").unwrap_or(&Value::Null));
        if text.is_empty() {
            return Ok(());
        }
        let message = string(update, "messageId");
        if self.memory.provider_failed && voice == Voice::Assistant && message.is_none() {
            self.provider_error(&text);
            return Ok(());
        }
        let known = match message {
            Some(message) => self.item_of_message(voice, message),
            None => self.open_text(voice),
        };
        if let Some(id) = known {
            if self.memory.retried.contains(&id) {
                // It goes on where it was.
                self.memory.retried.clear();
            }
            if self.in_active_turn(&id) {
                self.open(&id);
            }
            self.timeline.append_text(&id, &text);
            return Ok(());
        }

        let turn = self.turn()?;
        let id = match self.start_again(voice, &text) {
            Some(id) => id,
            None => {
                let (letter, title, body) = match voice {
                    Voice::Assistant => ("a", self.ctx.agent_name, ItemBody::Assistant),
                    Voice::Thought => ("th", "Thinking", ItemBody::Thought),
                };
                let id = self.free_id(turn, message, letter);
                let mut item = self.new_item(id.clone(), title, ItemStatus::Running, body);
                item.text = text;
                self.put(item);
                id
            }
        };
        if let Some(message) = message.filter(|message| *message != id) {
            let message = (voice, message.to_string());
            self.memory.messages.insert(message, id);
        }
        Ok(())
    }

    /// The item that a message goes on in. A message of an earlier turn that goes on in the active
    /// one gets a new item there.
    fn item_of_message(&self, voice: Voice, message: &str) -> Option<String> {
        let id = match self.memory.messages.get(&(voice, message.to_string())) {
            Some(id) => id,
            None => message,
        };
        let item = self.timeline.item(id)?;
        let here = self.ctx.active_turn.is_none() || self.in_active_turn(id);
        (Voice::of(item) == Some(voice) && here).then(|| id.to_string())
    }

    /// The text that a chunk without a message id goes on with.
    fn open_text(&self, voice: Voice) -> Option<String> {
        let mut own = self
            .turn_items()
            .filter(|item| item.parent_item_id == self.parent);
        let open =
            own.find(|item| Voice::of(item) == Some(voice) && item.status == ItemStatus::Running)?;
        // One that the agent sends again starts from its beginning.
        (!self.memory.retried.contains(&open.id)).then(|| open.id.clone())
    }

    /// A text goes on. The one that was open until now is complete.
    fn open(&mut self, item_id: &str) {
        let status = self.timeline.item(item_id).map(|item| item.status);
        if status != Some(ItemStatus::Running) {
            self.close_texts();
            self.set_status(item_id, ItemStatus::Running);
        }
    }

    fn in_active_turn(&self, item_id: &str) -> bool {
        let turn = self.timeline.item(item_id).map(|item| &item.turn_id);
        matches!((turn, self.ctx.active_turn), (Some(Some(turn)), Some(active)) if turn == active)
    }

    /// The agent tries again. It sends the open text once more under a new id, and the thought
    /// before it as well.
    pub(super) fn expect_text_again(&mut self) {
        let newest = self
            .turn_items()
            .filter(|item| item.parent_item_id == self.parent)
            .filter(|item| !matches!(item.body, ItemBody::Notice { .. }));
        let newest: Vec<&Item> = newest.take(2).collect();
        let is_open = |item: &Item| Voice::of(item).is_some() && item.status == ItemStatus::Running;
        self.memory.retried = match newest[..] {
            [open, thought] if is_open(open) && Voice::of(thought) == Some(Voice::Thought) => {
                vec![open.id.clone(), thought.id.clone()]
            }
            [open, ..] if is_open(open) => vec![open.id.clone()],
            _ => Vec::new(),
        };
    }

    /// The text that the agent sends once more takes the place of what it said before.
    fn start_again(&mut self, voice: Voice, text: &str) -> Option<String> {
        let at = self.memory.retried.iter().position(|id| {
            let item = self.timeline.item(id);
            item.and_then(Voice::of) == Some(voice) && self.in_active_turn(id)
        })?;
        self.close_texts();
        let id = self.memory.retried[at].clone();
        // What stands before it is not sent any more.
        self.memory.retried.truncate(at);
        let mut item = self.timeline.item(&id)?.clone();
        item.status = ItemStatus::Running;
        item.text = text.to_string();
        self.timeline.put_item(item);
        Some(id)
    }

    /// The reason why the provider failed. The error that ends the turn says it again.
    fn provider_error(&mut self, text: &str) {
        match self.last_notice(PROVIDER_ERROR).map(|item| item.id.clone()) {
            Some(id) => self.timeline.append_text(&id, text),
            None => self.notice("Turn failed", text, NoticeLevel::Error, PROVIDER_ERROR),
        }
    }

    /// `user_message_chunk` while the agent works: somebody writes in another client.
    pub(super) fn user_text(&mut self, update: &Value) -> Result<(), NoTurn> {
        let turn = self.turn()?;
        if is_own_message(self.ctx.profile, update) {
            return Ok(());
        }
        let id = format!("{turn}:user");
        let held = self.timeline.item(&id);
        if let Some(ItemBody::User { user }) = held.map(|item| &item.body) {
            if user.origin == UserOrigin::Client {
                // The agent repeats what came through the bridge.
                return Ok(());
            }
        }
        let at = held.map_or(Some(self.ctx.now), |item| item.created_at);
        let more = self.shown(update.get("content").unwrap_or(&Value::Null));
        if more.is_empty() {
            return Ok(());
        }
        let text = self.timeline.text(&id).to_string() + &more;
        let user = UserBody {
            message_id: None,
            intent: UserIntent::Turn,
            origin: UserOrigin::Elsewhere,
            content: vec![ShownBlock::Text {
                text,
                truncated: None,
            }],
        };
        self.put(message_item(id, turn, user, at));
        Ok(())
    }

    /// A content block as Markdown. "" for a type that is not known.
    pub(super) fn shown(&mut self, block: &Value) -> String {
        match string(block, "type") {
            Some("text") => string(block, "text").unwrap_or_default().to_string(),
            Some("resource_link") => {
                let uri = string(block, "uri").unwrap_or_default();
                format!("[{}]({uri})", string(block, "name").unwrap_or(uri))
            }
            Some("image") => {
                let image = self.image(block).map(|image| link_target(&image.path));
                image.map_or(String::new(), |link| format!("![image]({link})"))
            }
            _ => String::new(),
        }
    }

    /// Stores an image. The name of the file is made from its content, so an image that comes twice
    /// is stored once.
    pub(super) fn image(&mut self, block: &Value) -> Option<&StoreBlob> {
        let extension = match string(block, "mimeType")? {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            _ => return None,
        };
        let bytes = BASE64.decode(string(block, "data")?).ok()?;
        Some(self.keep(bytes, extension))
    }

    /// Stores what the agent sent, under a name made from its content.
    pub(super) fn keep(&mut self, bytes: Vec<u8>, extension: &str) -> &StoreBlob {
        let name = format!("{:x}", Sha256::digest(&bytes));
        let path = self
            .ctx
            .uploads
            .join(format!("{}.{extension}", &name[..16]));
        self.blobs.push(StoreBlob { path, bytes });
        &self.blobs[self.blobs.len() - 1]
    }
}

/// A path as the target of a Markdown link.
fn link_target(path: &Path) -> String {
    // A backslash would be read as an escape.
    let path = with_slashes(path);
    match path.contains([' ', '(', ')']) {
        true => format!("<{path}>"),
        false => path,
    }
}
