//! The agent's turn, as the `laura` plugin's hooks report it through `laura hook`: the agent works,
//! with the tool it runs, asks the user in the shell (a permission prompt or a question), waits at
//! its prompt after its response, or ended its turn with no response. Laura holds a paste into the
//! shell while the agent asks, and the web app's bubble shows the turn (`Bubble`).

use serde::{Serialize, Serializer};

use crate::panel;

/// The agent's turn. Only `Asking` holds a paste: `UserPromptSubmit` fires when Claude Code queues
/// a message, so `Working` and `Idle` can come out of order, and only change what the bubble shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Turn {
    /// Laura can't tell the turn: no hook from the agent's session yet (an agent CLI without hooks,
    /// or before `laura ready`), the agent CLI ended, or a keystroke that may or may not end the
    /// turn. The next hook tells the turn again.
    #[default]
    Unknown,
    /// `tool`: the label of the latest tool call that the agent started (`laura hook`'s
    /// `tool_label`), until the next one or the turn's end. A parallel call's end keeps it; after a
    /// prompt, the ended call names itself.
    Working { tool: Option<String> },
    /// A permission prompt or a question waits in the shell, for the tool call or the question
    /// `call` (`laura hook`'s hash). The end of that call, the user's answer in the shell,
    /// `UserPromptSubmit`, `Stop` or `SessionEnd` ends it.
    Asking { call: Option<u64> },
    /// The agent waits at its prompt. `response`: the first line of the turn's response
    /// (`panel::first_line`), until the next hook; `None` for a `Stop` with no text.
    Idle { response: Option<String> },
    /// The turn ended with no response: the user interrupted it (`Interrupt`, `Esc`), or an API
    /// error ended it (`StopFailure`). The agent waits for the user's next prompt.
    Ended,
}

impl Turn {
    /// The hook `event` (its `hook_event_name`) about the tool call or question `call` came from
    /// the agent's session; `text` is the label of a tool call's tool, or the response of a `Stop`.
    pub(super) fn hook(&mut self, event: &str, call: Option<u64>, text: Option<&str>) {
        const ENDS: [&str; 3] = ["PostToolUse", "PostToolUseFailure", "ElicitationResult"];
        *self = match (event, &*self) {
            ("PermissionRequest" | "Elicitation", _) => Turn::Asking { call },
            // The agent may run another tool at the same time: only the asked call's end answers.
            (e, Turn::Asking { call: asked }) if ENDS.contains(&e) => {
                if call.is_none() || call != *asked {
                    return;
                }
                Turn::Working {
                    tool: text.map(str::to_string),
                }
            }
            // A parallel call that starts while the prompt waits: the prompt still waits.
            ("PreToolUse", Turn::Asking { .. }) => return,
            ("PreToolUse", _) => Turn::Working {
                tool: text.map(str::to_string),
            },
            // A queued prompt, or another call's end, keeps the tool at work.
            ("UserPromptSubmit", Turn::Working { .. }) => return,
            (e, Turn::Working { .. }) if ENDS.contains(&e) => return,
            ("UserPromptSubmit", _) => Turn::Working { tool: None },
            (e, _) if ENDS.contains(&e) => Turn::Working {
                tool: text.map(str::to_string),
            },
            ("Stop", _) => Turn::Idle {
                response: text.map(panel::first_line).filter(|l| !l.is_empty()),
            },
            ("Interrupt" | "StopFailure", _) => Turn::Ended,
            ("SessionEnd", _) => Turn::Unknown,
            _ => return,
        };
    }

    /// The user typed `bytes` into the shell. No hook fires after `Esc` or "No" at a prompt, or
    /// after `Esc` or `Ctrl+C` during a turn, so the keystroke moves the turn on.
    pub(super) fn key(&mut self, bytes: &[u8]) {
        *self = match (&*self, bytes) {
            (Turn::Working { .. } | Turn::Asking { .. }, b"\x1b") => Turn::Ended,
            // `Enter` or a digit picks a menu's answer: a "Yes" brings `PostToolUse`, a "No" brings
            // no hook. `Ctrl+C` may end the turn or only clear the input.
            (Turn::Asking { .. }, [b'\r' | b'0'..=b'9'])
            | (Turn::Working { .. } | Turn::Asking { .. }, b"\x03") => Turn::Unknown,
            _ => return,
        };
    }

    pub(super) fn asking(&self) -> bool {
        matches!(self, Turn::Asking { .. })
    }

    /// What the bubble shows, the first that applies: a prompt or a question that waits, the tool
    /// at work, the response's first line, a turn with no response or the bell's wait (`waiting`),
    /// else the shell's name.
    pub(crate) fn bubble(&self, waiting: bool) -> Bubble<'_> {
        match self {
            Turn::Asking { .. } => Bubble::Waiting,
            Turn::Working { tool } => Bubble::Working(tool.as_deref()),
            Turn::Idle {
                response: Some(line),
            } => Bubble::Response(line),
            Turn::Ended | Turn::Idle { response: None } => Bubble::Waiting,
            Turn::Unknown if waiting => Bubble::Waiting,
            Turn::Unknown => Bubble::Name,
        }
    }
}

/// The layout frame's `bubble`: `{"state", "text"}`, with the tool at work or the response's line
/// as `text`. The web app shows "Waiting for you", the tool or `Working…`, the line, or only the
/// shell's name.
#[derive(Serialize)]
#[serde(tag = "state", content = "text", rename_all = "lowercase")]
pub(crate) enum Bubble<'a> {
    Waiting,
    Working(Option<&'a str>),
    Response(&'a str),
    Name,
}

/// The frame's `turn`: the lowercase name, without the call or the tool.
impl Serialize for Turn {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            Turn::Unknown => "unknown",
            Turn::Working { .. } => "working",
            Turn::Asking { .. } => "asking",
            Turn::Idle { .. } => "idle",
            Turn::Ended => "ended",
        })
    }
}
