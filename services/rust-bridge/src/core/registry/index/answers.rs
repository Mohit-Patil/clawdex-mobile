//! What the apps ask of the list.

use super::{Held, Index};
use crate::{
    core::{
        api::ListQuery,
        error::{CoreError, Result},
        model::{
            AgentId, ErrorCode, Ms, Request, RequestState, Rev, SessionId, SessionOrigin,
            SessionRow, SessionsChanged, SessionsPage, Workspace,
        },
        timeline::{json_len, FRAME_BYTES},
    },
    id::instance,
    paths::{normalize_path, real_path},
};
use std::{cmp::Reverse, collections::HashMap, path::Path};

/// Left in the frame of a page for what stands around the rows.
const ENVELOPE_BYTES: usize = 1_024;

impl Index {
    pub fn row(&self, id: &SessionId) -> Option<SessionRow> {
        let held = self.held();
        held.entries.get(id).map(|entry| entry.row.clone())
    }

    /// Whether the agent gave its list since the bridge started.
    pub fn was_listed(&self, agent_id: &AgentId) -> bool {
        self.held().listed.contains(agent_id)
    }

    /// The mark of a page is the place of its last row in the order, so the next one goes on there
    /// whatever changed in between.
    pub fn list(&self, query: &ListQuery) -> Result<SessionsPage> {
        let after = query.cursor.as_deref().map(place_of).transpose()?;
        let text = query.query.as_deref().unwrap_or_default().to_lowercase();
        let held = self.held();
        let rows = held.rows().filter(|row| matches(query, &text, row));
        let mut rows: Vec<_> = rows.collect();
        rows.sort_by_key(|row| place(row));
        let start = after.map_or(0, |(time, id)| {
            rows.partition_point(|row| place(row) <= (Reverse(time), id))
        });
        let mut room = FRAME_BYTES - ENVELOPE_BYTES;
        let fits = |row: &&&SessionRow| {
            let size = json_len(row) + 1;
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        };
        let page: Vec<_> = rows[start..]
            .iter()
            .take(query.limit.max(1))
            .take_while(fits)
            .collect();
        let is_last = start + page.len() == rows.len();
        Ok(SessionsPage {
            rev: held.rev,
            next_cursor: page.last().filter(|_| !is_last).map(|row| cursor(row)),
            sessions: page.into_iter().map(|row| (*row).clone()).collect(),
        })
    }

    pub fn rows_since(&self, rev: Rev, max: usize) -> Option<SessionsChanged> {
        let held = self.held();
        if rev > held.rev || (rev > 0 && rev < held.forgotten) {
            return None;
        }
        let mut changed = held.since(rev);
        if rev == 0 {
            changed.removed.clear();
        }
        (changed.sessions.len() + changed.removed.len() <= max).then_some(changed)
    }

    /// Folders that no longer exist are left out: nobody can start a session there.
    pub fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace> {
        let mut folders: HashMap<String, (u64, Ms)> = HashMap::new();
        for row in self.held().rows() {
            if !row.archived && agents.is_none_or(|agents| agents.contains(&row.agent_id)) {
                let (sessions, updated_at) = folders.entry(row.cwd.clone()).or_default();
                *sessions += 1;
                *updated_at = row.updated_at.max(*updated_at);
            }
        }
        let folders = folders
            .into_iter()
            .map(|(path, (sessions, updated_at))| Workspace {
                path,
                sessions,
                updated_at,
            });
        let mut folders: Vec<_> = folders.collect();
        folders.sort_by(|a, b| (b.updated_at, &a.path).cmp(&(a.updated_at, &b.path)));
        let exist = folders
            .into_iter()
            .filter(|folder| Path::new(&folder.path).is_dir());
        exist.take(limit).collect()
    }

    /// `path` has no links. The agents name the folders as somebody typed them.
    pub fn in_session_folder(&self, path: &Path) -> bool {
        let folders = self.folders(|_| true);
        folders.iter().any(|folder| path.starts_with(folder))
            || folders
                .iter()
                .filter_map(|folder| real_path(Path::new(folder)).ok())
                .any(|folder| path.starts_with(folder))
    }

    /// Whether the person has a session in this folder, or in one below it, that comes from the
    /// agent's own program. `folder` has no links. One in which the bridge ran a turn does not count:
    /// this decides about trust.
    pub fn was_used_in(&self, folder: &Path, agent_id: &AgentId) -> bool {
        let is_own = |row: &SessionRow| {
            row.agent_id == *agent_id
                && row.origin == SessionOrigin::Elsewhere
                && !self.ledger.knows(&row.id)
        };
        let folders = self.folders(is_own);
        folders.iter().map(Path::new).any(|own| {
            let own = real_path(own).unwrap_or_else(|_| normalize_path(own));
            own.starts_with(folder)
        })
    }

    /// The folders of some sessions, each once.
    fn folders(&self, of: impl Fn(&SessionRow) -> bool) -> Vec<String> {
        let held = self.held();
        let rows = held.rows().filter(|row| of(row));
        let mut folders: Vec<_> = rows.map(|row| row.cwd.clone()).collect();
        drop(held);
        folders.sort();
        folders.dedup();
        folders
    }

    /// The oldest first.
    pub fn open_requests(&self) -> Vec<Request> {
        let held = self.held();
        let open = held.requests.values();
        open.filter(|request| request.state == RequestState::Open)
            .cloned()
            .collect()
    }

    pub fn request(&self, id: &str) -> Option<Request> {
        self.held().requests.get(id).cloned()
    }
}

impl Held {
    fn rows(&self) -> impl Iterator<Item = &SessionRow> {
        self.entries.values().map(|entry| &entry.row)
    }
}

fn matches(query: &ListQuery, text: &str, row: &SessionRow) -> bool {
    row.archived == query.archived
        && (query.agents.as_ref()).is_none_or(|agents| agents.contains(&row.agent_id))
        && (query.cwd.as_ref()).is_none_or(|cwd| Path::new(cwd) == Path::new(&row.cwd))
        && [&row.title, &row.cwd, &row.preview]
            .iter()
            .any(|field| field.to_lowercase().contains(text))
}

/// The list is in the order of this.
fn place(row: &SessionRow) -> (Reverse<Ms>, &str) {
    (Reverse(row.updated_at), &row.id.0)
}

fn cursor(row: &SessionRow) -> String {
    format!("{}.{}.{}", instance(), row.updated_at, row.id.0)
}

fn place_of(cursor: &str) -> Result<(Ms, &str)> {
    let place = cursor
        .strip_prefix(instance())
        .and_then(|place| place.strip_prefix('.')?.split_once('.'))
        .and_then(|(time, id)| Some((time.parse().ok()?, id)));
    place.ok_or_else(|| {
        CoreError::new(
            ErrorCode::CursorExpired,
            "That page is no longer available. Load the list again.",
        )
    })
}
