//! The workspace's status, which every list of workspaces and the browser tab's icon show: the
//! agent waits for the user (the bell's wait in `wait.rs`, or a prompt in the shell in `turn.rs`),
//! works, or idles.

use super::turn::Turn;
use serde::Serialize;

/// The record's, the `workspaces` frame's and the layout frame's `status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// No turn, or Laura can't tell the turn (`Turn::Unknown`).
    Idle,
    Working,
    /// The bell's wait holds, or a permission prompt or a question waits for the user's answer.
    Waiting,
}

impl Status {
    /// A prompt waits until the user answers it, not when the user moves to the shell.
    pub(super) fn new(waiting: bool, turn: Turn) -> Self {
        if waiting || turn.asking() {
            Status::Waiting
        } else if turn == Turn::Working {
            Status::Working
        } else {
            Status::Idle
        }
    }
}
