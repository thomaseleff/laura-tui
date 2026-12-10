//! The agent's turn, as the `laura` plugin's hooks report it through `laura hook`: the agent works,
//! asks the user in the shell (a permission prompt or a question), or waits at its prompt. Laura
//! holds a paste into the shell while the agent asks, and the web app's shell button shows the turn.

use serde::Serialize;

/// The agent's turn. Only `Asking` holds a paste: `UserPromptSubmit` fires when Claude Code queues
/// a message, so `Working` and `Idle` can come out of order, and only change what the shell button
/// shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Turn {
    /// Laura can't tell the turn: no hook from the agent's session yet (an agent CLI without hooks,
    /// or before `laura ready`), the agent CLI ended, or a keystroke that may or may not end the
    /// turn. The next hook tells the turn again.
    #[default]
    Unknown,
    Working,
    /// A permission prompt or a question waits in the shell. Only the user's keystroke in the
    /// shell, `Stop` or `SessionEnd` ends it.
    Asking,
    Idle,
}

impl Turn {
    /// The hook `event` (its `hook_event_name`) came from the agent's session.
    pub(super) fn hook(&mut self, event: &str) {
        *self = match event {
            // `PermissionRequest` has no `tool_use_id`, so the end of a tool that runs in parallel
            // can't tell which prompt it answers: only the user's answer ends the prompt.
            "PostToolUse" | "ElicitationResult" if self.asking() => return,
            "PermissionRequest" | "Elicitation" => Turn::Asking,
            "UserPromptSubmit" | "PostToolUse" | "ElicitationResult" => Turn::Working,
            "Stop" => Turn::Idle,
            "SessionEnd" => Turn::Unknown,
            _ => return,
        };
    }

    /// The user typed `bytes` into the shell. No hook fires after `Esc` or "No" at a prompt, or
    /// after `Esc` or `Ctrl+C` during a turn, so the keystroke moves the turn on.
    pub(super) fn key(&mut self, bytes: &[u8]) {
        *self = match (*self, bytes) {
            (Turn::Working | Turn::Asking, b"\x1b") => Turn::Idle,
            // `Enter` or a digit picks a menu's answer: a "Yes" brings `PostToolUse`, a "No" brings
            // no hook. `Ctrl+C` may end the turn or only clear the input.
            (Turn::Asking, [b'\r' | b'0'..=b'9']) | (Turn::Working | Turn::Asking, b"\x03") => {
                Turn::Unknown
            }
            _ => return,
        };
    }

    pub(super) fn asking(self) -> bool {
        self == Turn::Asking
    }
}
