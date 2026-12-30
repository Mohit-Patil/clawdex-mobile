//! What the bridge still knows of its turns when it starts again: their ids, times and endings, and
//! the ids that the apps gave to messages and new sessions (design, section 8.3). The agents keep
//! the conversations, so no text is stored here.
//!
//! Every session has its own file of lines, which is read once, at the start. Nothing here fails:
//! on a full disk the bridge goes on, and knows less after its next start.

use super::{
    model::{
        EndReason, ErrorCode, LastTurn, Ms, SessionId, Turn, TurnError, TurnOrigin, TurnState,
    },
    normalize::{LedgerEnd, LedgerSteer, LedgerTurn},
};
use crate::state_dir::StateDir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

/// The format of the lines.
const VERSION: u64 = 1;

const FOLDER: &str = "turns";
const CREATES: &str = "creates.jsonl";

/// Files that are kept, the last written ones. Nobody tells the bridge when a session is deleted in
/// the agent's own program.
const KEEP_FILES: usize = 5_000;

pub struct Ledger {
    state: StateDir,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// By the name of the file. The turns are in the order in which they started.
    sessions: HashMap<String, Vec<LedgerTurn>>,
    /// The sessions by the `createId` that they were created with.
    creates: HashMap<String, SessionId>,
    /// The same sessions.
    created: HashSet<SessionId>,
}

/// A line in the file of a session.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    v: u64,
    turn_id: String,
    #[serde(flatten)]
    record: Record,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Record {
    Start {
        origin: TurnOrigin,
        #[serde(skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        user_hash: Option<String>,
        at: Ms,
    },
    Anchor {
        #[serde(skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_turn: Option<String>,
    },
    Steer {
        #[serde(skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
        hash: String,
        at: Ms,
    },
    Answer {
        request_id: String,
        at: Ms,
    },
    End {
        state: TurnState,
        end_reason: EndReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<TurnError>,
        at: Ms,
    },
}

/// A line in `creates.jsonl`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    create_id: String,
    session_id: SessionId,
    at: Ms,
}

impl Ledger {
    /// Reads what earlier bridges left. A turn without an end ran when the last one stopped: it
    /// failed now (T21).
    pub fn open(state: StateDir, now: Ms) -> Self {
        let mut known = Known::default();
        for created in state.read_lines::<Created>(CREATES) {
            known.add_create(created.create_id, created.session_id);
        }
        for name in newest_files(&state.path(FOLDER), KEEP_FILES) {
            let name = format!("{FOLDER}/{name}");
            let turns = known.sessions.entry(name.clone()).or_default();
            for line in state.read_lines::<Line>(&name) {
                line.apply(turns);
            }
            let open: Vec<_> = turns.iter().filter(|turn| turn.end.is_none()).collect();
            let ends: Vec<_> = open.iter().map(|turn| restarted(&turn.id, now)).collect();
            for line in ends {
                add_line(&state, &name, &line);
                line.apply(turns);
            }
        }
        Self {
            state,
            known: Mutex::new(known),
        }
    }

    /// The turns of the session, in the order in which they started.
    pub fn turns(&self, session: &SessionId) -> Vec<LedgerTurn> {
        let known = self.known();
        known
            .sessions
            .get(&file_of(session))
            .cloned()
            .unwrap_or_default()
    }

    /// The last turn that ended.
    pub fn last_turn(&self, session: &SessionId) -> Option<LastTurn> {
        let known = self.known();
        let turns = known.sessions.get(&file_of(session))?;
        turns.iter().rev().find_map(|turn| {
            let end = turn.end.as_ref()?;
            Some(LastTurn {
                id: turn.id.clone(),
                state: end.state,
                end_reason: end.reason,
                ended_at: Some(end.at),
                error_code: end.error.as_ref().map(|error| error.code),
            })
        })
    }

    /// When a turn last ended by itself: it was done or it failed.
    pub fn last_news(&self, session: &SessionId) -> Option<Ms> {
        let known = self.known();
        let turns = known.sessions.get(&file_of(session))?;
        let ends = turns.iter().filter_map(|turn| turn.end.as_ref());
        ends.filter(|end| end.state != TurnState::Interrupted)
            .map(|end| end.at)
            .max()
    }

    /// Whether the bridge created the session or ran a turn in it.
    pub fn knows(&self, session: &SessionId) -> bool {
        self.known().sessions.contains_key(&file_of(session))
    }

    /// Whether an app created the session. A session of the agent's own program in which the bridge
    /// ran a turn is known, but not created here.
    pub fn is_created_here(&self, session: &SessionId) -> bool {
        self.known().created.contains(session)
    }

    /// The turn that this message started or joined.
    pub fn seen_message(&self, session: &SessionId, message_id: &str) -> Option<String> {
        let known = self.known();
        let turns = known.sessions.get(&file_of(session))?;
        let is_it = |id: &Option<String>| id.as_deref() == Some(message_id);
        let turn = turns.iter().find(|turn| {
            is_it(&turn.message_id) || turn.steers.iter().any(|steer| is_it(&steer.message_id))
        });
        turn.map(|turn| turn.id.clone())
    }

    /// `user_hash` is `text_hash` of the message.
    pub fn start(&self, session: &SessionId, turn: &Turn, user_hash: Option<String>) {
        let record = Record::Start {
            origin: turn.origin,
            message_id: turn.message_id.clone(),
            user_hash,
            at: turn.started_at.unwrap_or_default(),
        };
        self.add(session, &turn.id, record);
    }

    /// The id of the first item that the agent made in this turn.
    pub fn anchor(&self, session: &SessionId, turn_id: &str, anchor: &str) {
        let record = Record::Anchor {
            anchor: Some(anchor.to_string()),
            agent_turn: None,
        };
        self.add(session, turn_id, record);
    }

    /// The agent's own id of this turn.
    pub fn agent_turn(&self, session: &SessionId, turn_id: &str, agent_turn: &str) {
        let record = Record::Anchor {
            anchor: None,
            agent_turn: Some(agent_turn.to_string()),
        };
        self.add(session, turn_id, record);
    }

    /// A message joined the running turn.
    pub fn steer(&self, session: &SessionId, turn_id: &str, steer: LedgerSteer) {
        let record = Record::Steer {
            message_id: steer.message_id,
            hash: steer.hash,
            at: steer.at,
        };
        self.add(session, turn_id, record);
    }

    /// A question of this turn was answered.
    pub fn answer(&self, session: &SessionId, turn_id: &str, request_id: &str, now: Ms) {
        let record = Record::Answer {
            request_id: request_id.to_string(),
            at: now,
        };
        self.add(session, turn_id, record);
    }

    pub fn end(&self, session: &SessionId, turn: &Turn) {
        let record = Record::End {
            state: turn.state,
            end_reason: turn.end_reason.unwrap_or(EndReason::Unknown),
            error: turn.error.clone(),
            at: turn.ended_at.unwrap_or_default(),
        };
        self.add(session, &turn.id, record);
    }

    /// The session that was created with this id.
    pub fn created(&self, create_id: &str) -> Option<SessionId> {
        self.known().creates.get(create_id).cloned()
    }

    pub fn record_create(&self, create_id: &str, session: &SessionId, now: Ms) {
        let line = Created {
            create_id: create_id.to_string(),
            session_id: session.clone(),
            at: now,
        };
        add_line(&self.state, CREATES, &line);
        self.known().add_create(line.create_id, line.session_id);
    }

    /// The session was deleted.
    pub fn forget(&self, session: &SessionId) {
        let name = file_of(session);
        remove(&self.state.path(&name));
        self.known().sessions.remove(&name);
    }

    fn add(&self, session: &SessionId, turn_id: &str, record: Record) {
        let line = Line {
            v: VERSION,
            turn_id: turn_id.to_string(),
            record,
        };
        let name = file_of(session);
        add_line(&self.state, &name, &line);
        line.apply(self.known().sessions.entry(name).or_default());
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Known {
    fn add_create(&mut self, create_id: String, session: SessionId) {
        self.sessions.entry(file_of(&session)).or_default();
        self.created.insert(session.clone());
        self.creates.insert(create_id, session);
    }
}

impl Line {
    /// A turn whose start is not there is not known: its other lines say nothing.
    fn apply(self, turns: &mut Vec<LedgerTurn>) {
        if self.v != VERSION {
            return;
        }
        let turn = turns.iter_mut().rev().find(|turn| turn.id == self.turn_id);
        match (self.record, turn) {
            (
                Record::Start {
                    origin,
                    message_id,
                    user_hash,
                    at,
                },
                None,
            ) => turns.push(LedgerTurn {
                id: self.turn_id,
                origin,
                started_at: at,
                message_id,
                user_hash,
                agent_turn: None,
                anchor: None,
                steers: Vec::new(),
                answered: false,
                end: None,
            }),
            (Record::Anchor { anchor, agent_turn }, Some(turn)) => {
                turn.anchor = turn.anchor.take().or(anchor);
                turn.agent_turn = turn.agent_turn.take().or(agent_turn);
            }
            (
                Record::Steer {
                    message_id,
                    hash,
                    at,
                },
                Some(turn),
            ) => turn.steers.push(LedgerSteer {
                message_id,
                hash,
                at,
            }),
            (Record::Answer { .. }, Some(turn)) => turn.answered = true,
            // The last one counts: another bridge on this folder may have taken the turn for one
            // that nobody runs any more.
            (
                Record::End {
                    state,
                    end_reason,
                    error,
                    at,
                },
                Some(turn),
            ) => {
                turn.end = Some(LedgerEnd {
                    state,
                    reason: end_reason,
                    error,
                    at,
                });
            }
            (Record::Start { .. }, Some(_)) | (_, None) => {}
        }
    }
}

/// The end of a turn that ran when the bridge stopped.
fn restarted(turn_id: &str, now: Ms) -> Line {
    Line {
        v: VERSION,
        turn_id: turn_id.to_string(),
        record: Record::End {
            state: TurnState::Failed,
            end_reason: EndReason::BridgeRestarted,
            error: Some(TurnError {
                code: ErrorCode::BridgeRestarted,
                message: "The bridge restarted while this turn was running.".to_string(),
                retryable: true,
                retry_at: None,
            }),
            at: now,
        },
    }
}

fn file_of(session: &SessionId) -> String {
    let hash = Sha256::digest(session.0.as_bytes());
    let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{FOLDER}/{name}.jsonl")
}

fn add_line<T: Serialize>(state: &StateDir, name: &str, line: &T) {
    if let Err(error) = state.add_line(name, line) {
        eprintln!("cannot write to {}: {error}", state.path(name).display());
    }
}

/// The names of the last written files. The others are deleted.
fn newest_files(folder: &Path, keep: usize) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let files = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let written = entry.metadata().and_then(|data| data.modified());
        let written = written.unwrap_or(SystemTime::UNIX_EPOCH);
        name.ends_with(".jsonl").then_some((written, name))
    });
    let mut files: Vec<_> = files.collect();
    files.sort();
    for (_, name) in files.drain(..files.len().saturating_sub(keep)) {
        remove(&folder.join(name));
    }
    files.into_iter().map(|(_, name)| name).collect()
}

fn remove(path: &Path) {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            eprintln!("cannot delete {}: {error}", path.display());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
