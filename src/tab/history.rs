//! The session's says, which the shell button shows, and which a reply quotes by its `at`, until
//! #456 gives the say its own place. Sessions holds the whole record of a session (`journal.rs`).
//! Beside them, whether the agent's message is applied, which the journal's `by` reads.

use serde_json::{Value, json};

use crate::journal::{Event, now_ms};

/// One say, with its time in ms since the epoch.
pub(crate) struct Row {
    at: u64,
    /// The agent's markdown.
    body: String,
    /// Laura's HTML of `body`.
    html: String,
}

impl Row {
    /// The say as the `history` frame carries it, so the web app paints it as it is.
    pub(crate) fn json(&self) -> Value {
        json!({"kind": "say", "at": self.at, "html": self.html})
    }
}

#[derive(Default)]
pub(super) struct History {
    rows: Vec<Row>,
    /// The says over the tab's life, so a front-end tells a new say from the last one it showed.
    says: u64,
    /// Counts each change, so the web app sends the says only when they changed.
    seq: u64,
    /// The `seq` of the last change that was not an append (a new session's `ready`): until the
    /// next one, a view that holds the rows needs only the new ones.
    full: u64,
    /// A message from the agent is being applied. The user's close or link click runs the same
    /// functions, and the journal's `by` tells them apart.
    agent: bool,
}

impl History {
    /// A journaled event: a say adds a row.
    pub(super) fn push(&mut self, event: &Event) {
        let Event::Say { body } = event else {
            return;
        };
        self.says += 1;
        self.rows.push(Row {
            at: now_ms(),
            body: body.clone(),
            html: crate::render::markdown_html(body),
        });
        self.seq += 1;
    }

    pub(super) fn set_agent(&mut self, on: bool) {
        self.agent = on;
    }

    pub(super) fn is_agent(&self) -> bool {
        self.agent
    }

    /// `ready`: a new session after an earlier one drops the earlier session's says; the first
    /// `ready` keeps the says before it, which belong to the same work.
    pub(super) fn ready(&mut self, new_session: bool) {
        if !new_session {
            return;
        }
        self.rows.clear();
        self.seq += 1;
        self.full = self.seq;
    }

    /// The session's latest say, with its count.
    pub(super) fn latest_say(&self) -> Option<(u64, &str)> {
        self.rows.last().map(|r| (self.says, r.body.as_str()))
    }

    /// The say with the time `at`, which the web app sends with a reply. Two says in one
    /// millisecond share `at`: the newest wins, as the web app's `latestSay` picks it.
    pub(super) fn say_at(&self, at: u64) -> Option<&str> {
        self.rows
            .iter()
            .rev()
            .find(|r| r.at == at)
            .map(|r| r.body.as_str())
    }

    pub(super) fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub(super) fn seq(&self) -> u64 {
        self.seq
    }

    pub(super) fn full(&self) -> u64 {
        self.full
    }
}
