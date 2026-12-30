//! Pane titles, file pane rows, and the hint, help, and notice text a front-end draws.

use std::path::Path;

use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::editor::Nvim;
use crate::panel::DECOR;
use crate::protocol::{PTY_PANE, PaneId};
use crate::render::CODE_BG;
use crate::tab::{Draft, Mode};
use crate::{ChangeKind, Panel, PanelLayout, Tab};

/// The border's `+N -M` colors.
const ADDED: Color = Color::Rgb(56, 166, 96); // #38a660
const REMOVED: Color = Color::Rgb(179, 89, 107); // #b3596b

/// A row's gutter spans in [`panel_lines`]: the number and the space after it.
pub(crate) const GUTTER_SPANS: usize = 2;

/// The cursor row's gray band (nord3) and the slightly-lighter gray code chips read on top of it.
const BAND: Color = Color::Rgb(67, 76, 94);
const CODE_ON_BAND: Color = Color::Rgb(82, 92, 110);

/// Warning yellow (nord13).
pub const WARN: Color = Color::Rgb(235, 203, 139);

/// A highlighted row's gutter number: soft white (nord4), brighter than the dimmed rest, so the
/// gutter itself marks which rows the spotlight is on — regardless of the row's content.
const HL_NUMBER: Color = Color::Rgb(216, 222, 233);

/// A pane's border title: `#id` and its name — a tail pane's `--title`, else a file pane's
/// path — its lines added and removed vs HEAD, `● unsaved` while an editor pane's Neovim has
/// unsaved edits, then ` · editor`/` · file` on an editor pane, ` · paused` and the thread
/// count.
pub fn pane_title(id: PaneId, panel: &Panel, editor: Option<&Nvim>) -> Line<'static> {
    let shown = panel
        .tail_title
        .clone()
        .unwrap_or_else(|| display_path(&panel.path));
    let mut spans = vec![Span::raw(format!("#{id} {shown}"))];
    let (added, removed) = panel.diff_stat;
    if added > 0 {
        spans.push(Span::styled(
            format!(" +{added}"),
            Style::default().fg(ADDED),
        ));
    }
    if removed > 0 {
        spans.push(Span::styled(
            format!(" -{removed}"),
            Style::default().fg(REMOVED),
        ));
    }
    if editor.is_some_and(Nvim::modified) {
        spans.push(Span::styled(" ● unsaved", Style::default().fg(WARN)));
    }
    let review = panel.thread_count();
    let mut tail = String::new();
    if editor.is_some_and(|e| e.editor_view) {
        tail += " · editor";
        if review > 0 {
            tail += &format!("  [review: {review}]");
        }
    } else {
        if editor.is_some() {
            tail += " · file";
        }
        if panel.paused {
            tail += " · paused";
        }
        if review > 0 {
            let (above, below) = panel.thread_split();
            tail += &format!("  [review: {review} ↑{above} ↓{below}]");
        }
    }
    spans.push(Span::raw(tail));
    Line::from(spans)
}

/// A pane title's path: relative to Laura's cwd, so `[review: N]` fits a half-width pane.
pub(crate) fn display_path(path: &str) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| {
            Path::new(path)
                .strip_prefix(cwd)
                .ok()
                .map(Path::to_path_buf)
        })
        .map_or_else(|| path.to_string(), |p| p.display().to_string())
}

/// Blend an RGB color toward white by `t` (0..1). Non-RGB colors pass through.
fn brighten(c: Color, t: f32) -> Color {
    match c {
        Color::Rgb(r, g, b) => {
            let up = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * t).round() as u8;
            Color::Rgb(up(r), up(g), up(b))
        }
        other => other,
    }
}

/// Brighten a highlighted row's span so it reads above the full-color rest without a band. A span
/// with no fg (default prose) starts from light gray.
fn bright_span(mut s: Span<'static>) -> Span<'static> {
    // Inline-code caps (fg = CODE_BG, no box) must keep matching the chip's dark bg, which brighten
    // leaves alone — lifting their fg would make the caps read lighter than the box they edge.
    if s.style.fg == Some(CODE_BG) {
        return s;
    }
    // HTML-block spans carry DIM (render.rs uses it to detect them) — leaving it on cancels the
    // brighten, so the row looks untouched. Drop it before lifting fg.
    s.style.add_modifier.remove(Modifier::DIM);
    let base = s.style.fg.unwrap_or(Color::Rgb(200, 200, 200));
    s.style.fg = Some(brighten(base, 0.3));
    s
}

/// Color-emoji glyphs ignore SGR DIM (the terminal paints them from the emoji font), so a dimmed
/// callout glyph would still pop. Replace each with two spaces, not nothing, so the text after it
/// keeps its columns. The `Note`/`Warning` word carries the callout.
///
/// ponytail: callout emoji render 2 cells wide (VS16 presentation); the fixed 2-space swap matches
/// that. A rare width-1 emoji would over-pad by one — widen this if a non-callout glyph shows up.
fn strip_emoji(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let u = c as u32;
        if u == 0xFE0F {
            // variation selector — width 0, the base glyph's spaces already cover it
        } else if u == 0x2139 || (0x2600..=0x27BF).contains(&u) || (0x1F000..=0x1FAFF).contains(&u)
        {
            out.push_str("  ");
        } else {
            out.push(c);
        }
    }
    out
}

/// Spotlight dim for a non-highlighted row: strip BOLD (else it beats DIM), drop the code bg box
/// (it ignores DIM), drop color emoji (DIM can't touch them), then add DIM.
fn dim_span(mut s: Span<'static>) -> Span<'static> {
    // Inline-code caps (fg = CODE_BG, no box) would dim to a stray dark block once the chip's bg
    // is stripped, so drop the glyph — the run then reads as plain dimmed prose.
    if s.style.fg == Some(CODE_BG) {
        s.content = "".into();
    }
    s.style.add_modifier.remove(Modifier::BOLD);
    s.style.bg = None;
    s.style = s.style.add_modifier(Modifier::DIM);
    s.content = strip_emoji(&s.content).into();
    s
}

/// A file pane's styled rows over `layout` (pre-wrapped to `width`): gutter, agent-highlight
/// spotlight, and the cursor band when `focused`. `web` keeps a highlighted row's colors, since the web
/// app's highlight is a light band that brightened text washes out, and leaves the band's padding to
/// the browser, which paints the band across the row.
pub fn panel_lines(
    panel: &Panel,
    layout: &PanelLayout,
    focused: bool,
    width: usize,
    web: bool,
) -> Vec<Line<'static>> {
    let gw = layout.gutter_width;
    let spotlight = panel.highlight.is_some();
    layout
        .rows
        .iter()
        .map(|r| {
            let number = match r.gutter {
                Some(n) => format!("{n:>gw$}"),
                None => format!("{:>gw$}", ""),
            };
            // The web app tints a row from its `data-change`.
            let tint = r.change.filter(|_| !web).map(tint).unwrap_or_default();
            if r.comment {
                // Card/gap rows emit at column 0; the blank gutter lands them under the code.
                let mut spans = vec![Span::raw(number), Span::raw(" ".repeat(DECOR))];
                spans.extend(r.spans.iter().cloned());
                Line::from(spans).style(tint)
            } else {
                let highlighted = panel
                    .highlight
                    .is_some_and(|(lo, hi)| (lo..=hi).contains(&r.line));
                let on_cursor = focused && r.line == panel.cursor;

                let mut spans = gutter_spans(number, highlighted);
                let mut body: Vec<Span> = r.spans.to_vec();
                if !on_cursor {
                    if highlighted {
                        if !web {
                            body = body.into_iter().map(bright_span).collect();
                        }
                    } else if spotlight {
                        body = body.into_iter().map(dim_span).collect();
                    }
                }

                // Pad to the pane edge so a row that shrinks between frames overwrites the old
                // cells, and so the cursor band's bg reaches the edge.
                let used = layout.text_col()
                    + body
                        .iter()
                        .map(|s| s.content.chars().count())
                        .sum::<usize>();
                let pad = width.saturating_sub(used);
                if on_cursor {
                    spans.extend(body);
                    band_line(spans, pad, web)
                } else {
                    spans.extend(body);
                    if let Some(bg) = tint.bg {
                        repaint_code(&mut spans, bg);
                    }
                    if pad > 0 {
                        spans.push(Span::styled(" ".repeat(pad), tint));
                    }
                    Line::from(spans).style(tint)
                }
            }
        })
        .collect()
}

/// The cursor row's gray band. Code chips and inline caps repaint a shade lighter so they read as
/// raised chips on the band, not holes. `web` leaves the band's padding to the browser.
fn band_line(mut spans: Vec<Span<'static>>, pad: usize, web: bool) -> Line<'static> {
    repaint_code(&mut spans, CODE_ON_BAND);
    if pad > 0 && !web {
        spans.push(Span::styled(" ".repeat(pad), Style::default().bg(BAND)));
    }
    Line::from(spans).bg(BAND)
}

/// Repaint a row's code chips and inline caps in `color`, the row's own bg, so the row's band or
/// tint runs through its code instead of stopping at a `CODE_BG` box.
fn repaint_code(spans: &mut [Span<'static>], color: Color) {
    for s in spans.iter_mut() {
        if s.style.bg.is_some() {
            s.style.bg = Some(color);
        } else if s.style.fg == Some(CODE_BG) {
            s.style.fg = Some(color);
        }
    }
}

/// A text row's gutter, [`GUTTER_SPANS`] spans: the number and the `DECOR` space after it.
fn gutter_spans(number: String, highlighted: bool) -> Vec<Span<'static>> {
    let number = if highlighted {
        Span::styled(number, Style::default().fg(HL_NUMBER))
    } else {
        Span::raw(number).dim()
    };
    vec![number, Span::raw(" ".repeat(DECOR))]
}

/// A changed row's tint in the TUI, in the file view and the diff view: pale on the dark pane, as
/// the web app's on white.
fn tint(k: ChangeKind) -> Style {
    match k {
        ChangeKind::Added => Style::default().bg(Color::Rgb(37, 58, 44)), // #253a2c
        ChangeKind::Modified => Style::default().bg(Color::Rgb(36, 52, 74)), // #24344a
        ChangeKind::Removed(_) => Style::default()
            .bg(Color::Rgb(61, 38, 43)) // #3d262b
            .fg(Color::Rgb(255, 179, 184)), // #ffb3b8
    }
}

/// What the hint line describes.
pub enum Hint {
    Locked,
    Wizard,
    Quit,
    /// A comment draft `at` a source line (`L<n>`) or a browser pane's element (its selector);
    /// `edit` when it edits the user's existing comment.
    Comment {
        at: String,
        edit: bool,
    },
    Review,
    Panes,
    /// The web app's pane selector with a workspace's row selected.
    Workspace,
    /// The web app's pane selector with a file's row selected.
    File,
    /// No popup or draft: the focused pane's keystrokes.
    Pane,
    /// The web app's comment mode, on an HTML page or in a browser pane.
    CommentMode,
    /// The web app's comment mode on a file pane's lines.
    LineCommentMode,
    /// The web app's focused HTML page, which takes clicks in place of the arrows.
    Page,
    /// The web app's focused browser pane.
    Browser,
    /// A browser pane's page has the keystrokes: a field has the focus.
    BrowserTyping,
    /// A browser pane's address field has the keystrokes.
    BrowserUrl,
    /// A browser pane's page shows a dialog.
    BrowserDialog,
    /// A browser pane's page asks to leave: Chrome's `beforeunload` dialog.
    BrowserLeave,
    /// The web app's Reply field under the shell button's say has the keystrokes.
    Reply,
}

/// The hint of the first mode on that has one (`Tab::modes`); `None`: the focused pane's. The
/// help has none, so under it the hint line shows the mode below.
pub fn mode_hint(tab: &Tab) -> Option<Hint> {
    tab.modes().into_iter().find_map(|m| match m {
        Mode::Wizard => Some(Hint::Wizard),
        Mode::Help => None,
        Mode::Selector => Some(Hint::Panes),
        Mode::Quit => Some(Hint::Quit),
        Mode::Locked => Some(Hint::Locked),
        Mode::Draft => match tab.draft()? {
            // A browser pane's comment names its element.
            &Draft::Comment { line, edit, .. } => Some(Hint::Comment {
                at: tab
                    .draft_anchor()
                    .map_or_else(|| format!("L{line}"), |a| cut_left(&a.selector, 40)),
                edit,
            }),
            Draft::Review { .. } => Some(Hint::Review),
        },
    })
}

/// A hint line: `(keystroke, label)` pairs. An empty keystroke is plain text.
pub type Pairs = Vec<(&'static str, String)>;

/// The hint line's pairs for `mode`.
pub fn hint(tab: &Tab, mode: Hint) -> Pairs {
    let pty = tab.pane_pty(tab.focus).is_some();
    let newline = newline_key(tab.web);
    let editor_focused = pty && tab.focus != PTY_PANE;
    let editor = tab.editors.contains_key(&tab.focus);
    let pause = tab.focused_panel().filter(|p| p.pausable());
    let v: Vec<(&'static str, &str)> = match mode {
        Hint::Locked if editor_focused => vec![
            ("", "🔒 locked — every keystroke goes to Neovim"),
            ("F12", "unlock"),
        ],
        Hint::Locked => vec![
            ("", "🔒 locked — every keystroke goes to the shell"),
            ("F12", "unlock"),
        ],
        Hint::Wizard => vec![
            ("y", "yes, use Laura's theme"),
            ("n", "no, keep mine"),
            ("Esc", "not now"),
        ],
        Hint::Quit => vec![("", "quit? press y to confirm · any other keystroke cancels")],
        Hint::Comment { at, edit } => {
            let mut v: Pairs = vec![
                ("", format!("Comment {at}")),
                (
                    "Enter",
                    if edit {
                        "save (empty deletes)"
                    } else {
                        "comment"
                    }
                    .into(),
                ),
                (newline, "new line".into()),
                ("Esc", "cancel".into()),
            ];
            if tab.web {
                // With the hooks, `Ctrl+Enter` keeps the focus on the pane (`Tab::can_stay`).
                let label = if tab.can_stay() {
                    "quiet submit"
                } else {
                    "submit now"
                };
                v.insert(2, ("Ctrl+Enter", label.into()));
                v.push(("", "Click any pane to select text to paste".into()));
            }
            return v;
        }
        // `Ctrl+Enter` keeps the focus on the pane only while a hook tells the turn.
        Hint::Review if tab.web && tab.can_stay() => vec![
            ("", "Review body"),
            ("Ctrl+Enter", "quiet submit"),
            ("Enter", "submit and show the shell"),
            (newline, "new line"),
            ("Esc", "cancel"),
        ],
        Hint::Review => vec![
            ("", "Review body"),
            ("Enter", "submit"),
            (newline, "new line"),
            ("Esc", "cancel"),
        ],
        // The TUI's popup doesn't take the arrows.
        Hint::Panes if tab.web => vec![
            ("↑ ↓", "select"),
            ("Enter", "focus"),
            ("", "type an id to focus at once"),
            ("Esc", "close"),
        ],
        Hint::Workspace => vec![
            ("↑ ↓", "select"),
            ("Enter", "open"),
            ("Ctrl+Enter", "new tab"),
            ("Esc", "close"),
        ],
        Hint::File => vec![("↑ ↓", "select"), ("Enter", "open"), ("Esc", "close")],
        Hint::Panes => vec![
            ("Enter", "focus"),
            ("", "type an id to focus at once"),
            ("Esc", "close"),
        ],
        Hint::Page => [
            vec![("", "Click an element")],
            when(tab.agent || tab.web, vec![("c", "comment")]),
            vec![("n N", "threads")],
            when(tab.agent || tab.web, vec![("Shift+S", "submit")]),
            vec![
                ("d", "diff"),
                ("Ctrl+R", "refresh"),
                ("x", "close"),
                ("Esc", "shell"),
            ],
            when(!tab.agent && !tab.web, vec![("", READY)]),
        ]
        .concat(),
        Hint::Browser => [
            vec![("", "Click, scroll and type in the page")],
            when(tab.agent || tab.web, vec![("c", "comment")]),
            vec![("n N", "threads")],
            when(tab.agent || tab.web, vec![("Shift+S", "submit")]),
            vec![
                ("h", "clear highlight"),
                ("Ctrl+R", "refresh"),
                ("x", "close"),
                ("Esc", "shell"),
            ],
            when(!tab.agent && !tab.web, vec![("", READY)]),
        ]
        .concat(),
        Hint::BrowserTyping => vec![
            ("", "Keystrokes go to the page"),
            ("Esc", "give them back to Laura"),
        ],
        Hint::BrowserUrl => vec![("", "Type a URL"), ("Enter", "go"), ("Esc", "cancel")],
        Hint::BrowserDialog => vec![("", "The page asks"), ("Enter", "OK"), ("Esc", "cancel")],
        Hint::BrowserLeave => vec![("", "The page asks"), ("Enter", "leave"), ("Esc", "stay")],
        // Beside the say's card the hint line keeps the first pairs that fit, and the field's
        // label already names the send keys.
        Hint::Reply if tab.can_stay() => vec![
            ("Ctrl+Enter", "quiet send"),
            ("Esc", "fold the say"),
            ("Enter", "send and show the shell"),
            (newline, "new line"),
        ],
        Hint::Reply => vec![
            ("Enter", "send"),
            ("Esc", "fold the say"),
            (newline, "new line"),
        ],
        Hint::Pane if !pty => [
            // The web app's arrows scroll; the TUI's move the cursor.
            vec![("↑ ↓", if tab.web { "scroll" } else { "move" })],
            when(tab.agent || tab.web, vec![("c", "comment")]),
            vec![("n N", "threads"), ("r", "collapse")],
            when(tab.agent || tab.web, vec![("Shift+S", "submit")]),
            if editor {
                vec![("Ctrl+L", "editor view")]
            } else {
                vec![("d", "diff"), ("h", "clear highlight")]
            },
            pause.map_or(vec![], |p| {
                vec![("p", if p.paused { "resume" } else { "pause" })]
            }),
            vec![("Ctrl+R", "refresh"), ("x", "close"), ("Esc", "shell")],
            when(!tab.agent && !tab.web, vec![("", READY)]),
        ]
        .concat(),
        Hint::Pane if editor_focused => editor_hint(),
        Hint::Pane => shell_hint(tab),
        Hint::CommentMode => vec![
            ("", "Click an element to comment"),
            ("Esc", "leave comment mode"),
        ],
        Hint::LineCommentMode => vec![
            ("", "Click a line to comment"),
            ("Esc", "leave comment mode"),
        ],
    };
    v.into_iter().map(|(k, l)| (k, l.to_string())).collect()
}

/// The hint line of a focused editor pane's editor view.
fn editor_hint() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Ctrl+L", "file view"),
        ("]d [d", "threads"),
        (":w", "save"),
        ("Ctrl+P", "find a pane"),
    ]
}

/// The hint line of the focused shell.
fn shell_hint(tab: &Tab) -> Vec<(&'static str, &'static str)> {
    [
        when(
            tab.drawer_in_use(),
            vec![(
                "Ctrl+`",
                if tab.drawer_open() {
                    "hide the drawer"
                } else {
                    "show the drawer"
                },
            )],
        ),
        // The web app's shell holds the History too. Minimized, `Ctrl+.` opens the drawer, as
        // `Ctrl+`` says.
        when(
            tab.web && !(tab.drawer_in_use() && !tab.drawer_open()),
            vec![(
                "Ctrl+.",
                if tab.drawer_shows_shell() {
                    "the history"
                } else {
                    "the shell"
                },
            )],
        ),
        when(tab.drawer_open(), vec![("Ctrl+Shift+↑ ↓", "drawer height")]),
        vec![("Ctrl+P", "find a pane"), ("Ctrl+H", "keystrokes")],
    ]
    .concat()
}

/// `s`, cut from the left to `n` characters with `…`: a selector's end names its element.
pub fn cut_left(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        return s.to_string();
    }
    let tail: String = s.chars().skip(count + 1 - n).collect();
    format!("…{tail}")
}

/// The TUI's hint line note before the agent runs `laura ready`; the web app dims `c` and
/// `Shift+S` instead.
const READY: &str = "inline review: run `laura ready`";

/// `pairs` when `on`, else none.
fn when<T>(on: bool, pairs: Vec<T>) -> Vec<T> {
    if on { pairs } else { Vec::new() }
}

/// The TUI's hint line: `key label · key label`.
pub fn hint_text(pairs: &Pairs) -> String {
    let items: Vec<String> = pairs
        .iter()
        .map(|(k, l)| {
            if k.is_empty() {
                l.clone()
            } else {
                format!("{k} {l}")
            }
        })
        .collect();
    format!("  {}", items.join(" · "))
}

/// A draft's newline keystroke: the browser has `Shift+Enter`; a terminal can't tell it from `Enter`.
fn newline_key(web: bool) -> &'static str {
    if web { "Shift+Enter" } else { "\\+Enter" }
}

/// The draft box titles.
pub const DRAFT_COMMENT: &str = "comment";
pub const DRAFT_REVIEW: &str = "review body";

/// The help's keystrokes, grouped by context and mirroring the hint line: `(group, [(keystroke,
/// description)])`. A keystroke's space separates keys. `web` for the web app's keystrokes.
pub fn help(web: bool) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let mut typing = vec![
        ("Enter", "Add the comment or submit"),
        ("Enter", "On an empty edit, delete your comment"),
        (newline_key(web), "New line"),
        ("Esc", "Cancel"),
    ];
    if web {
        typing.splice(
            2..2,
            [
                ("Ctrl+Enter", "Add the comment and submit its thread now"),
                (
                    "Ctrl+Enter",
                    "Submit the review body and stay on the pane, with the laura plugin's hooks",
                ),
            ],
        );
    } else {
        // The browser's text box moves and deletes on its own.
        typing.splice(
            0..0,
            [
                ("← →", "Move the cursor"),
                ("Home End", "Jump to the start or end of the line"),
                ("Backspace Delete", "Delete before or after the cursor"),
            ],
        );
    }
    let mut groups = vec![
        (
            "Workspace",
            vec![
                ("Ctrl+P", "Find a pane and focus it"),
                ("Ctrl+H", "Show this list"),
                (
                    "F12",
                    "Lock every keystroke to the shell or the editor pane",
                ),
                ("drag", "Select text in a pane and copy it on release"),
                (
                    "drag",
                    "On the line between panes: resize them; double-click to give the size back to Laura",
                ),
                ("Ctrl+Q", "Quit, then y"),
            ],
        ),
        (
            "In a focused file pane",
            vec![
                ("↑ ↓", "Move the cursor"),
                ("n N", "Next / previous thread"),
                ("← →", "Scroll pre-formatted lines sideways"),
                ("c", "Comment on the cursor"),
                ("r", "Collapse or expand a thread"),
                ("Shift+S", "Submit the inline review"),
                ("Ctrl+R", "Refresh the pane"),
                ("d", "Diff against git HEAD"),
                ("h", "Clear the highlight"),
                ("p", "Pause or resume a tail pane"),
                ("x", "Close the pane"),
                ("Esc", "Leave the pane"),
            ],
        ),
        (
            "In an editor pane",
            vec![
                ("Ctrl+L", "Flip between the editor view and the file view"),
                ("]d [d", "Next / previous thread, in the editor view"),
                (
                    "Ctrl+P",
                    "Leave the pane: the editor view passes Esc to Neovim",
                ),
            ],
        ),
        ("Typing a comment or review body", typing),
    ];
    if web {
        groups[0].1.insert(1, ("Ctrl+`", "Show or hide the drawer"));
        groups[0].1.insert(
            2,
            (
                "Ctrl+.",
                "Flip the drawer between the History and the shell",
            ),
        );
        groups[0]
            .1
            .insert(3, ("Ctrl+Shift+↑ ↓", "Make the drawer taller or shorter"));
        // After the line between panes.
        groups[0].1.insert(
            8,
            (
                "← → ↑ ↓ Home",
                "On a focused line: move the line 5%, or give the size back to Laura",
            ),
        );
        groups.push((
            "In the Reply field under a say",
            vec![
                (
                    "Ctrl+Enter",
                    "Send and stay on the pane, with the laura plugin's hooks",
                ),
                ("Enter", "Send and show the shell"),
                ("Shift+Enter", "New line"),
                ("Esc", "Fold the say"),
            ],
        ));
        // The web app's file pane scrolls, and `c` comments under the pointer, as on a page.
        let file = &mut groups[1].1;
        file[0] = ("↑ ↓", "Scroll the pane");
        file[3] = ("c", COMMENT_AT_POINTER);
        groups.push((
            "In comment mode",
            vec![
                ("click", "Comment on a line or an element"),
                ("Esc", "Leave comment mode"),
            ],
        ));
        groups.push((
            "In a browser pane",
            vec![
                (
                    "click",
                    "Click in the page; a click on a field gives it the keystrokes",
                ),
                (
                    "Esc",
                    "Give the keystrokes back to Laura, else leave the pane",
                ),
                ("Alt+← Alt+→", "Back / forward"),
                ("↑ ↓ PgUp PgDn Space", "Scroll the page"),
                ("drag", "Select text in the page and copy it on release"),
                ("c", COMMENT_AT_POINTER),
                ("n N", "Next / previous thread"),
                ("r", "Collapse or expand a thread"),
                ("Shift+S", "Submit the inline review"),
                ("h", "Clear the highlight"),
                ("Ctrl+R", "Refresh the pane"),
                ("x", "Close the pane"),
                (
                    "Enter Esc",
                    "Answer the page's dialog: OK / Cancel, or Leave / Stay",
                ),
            ],
        ));
    }
    groups
}

const COMMENT_AT_POINTER: &str =
    "Comment on the line or element under the pointer, else turn on comment mode";

/// The web app's note below the help.
pub const HELP_NOTE: &str =
    "Every action also has a button in the pane header. Hover a button to see its keystroke.";

/// The TUI's help popup lines: [`help`], a bold line per group and a blank line between groups.
pub fn help_lines() -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (group, keys) in help(false) {
        if !lines.is_empty() {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(group.bold()));
        lines.extend(keys.into_iter().map(|(k, desc)| {
            Line::from(vec![
                Span::raw("  "),
                k.bold().cyan(),
                Span::raw("  "),
                desc.dim(),
            ])
        }));
    }
    lines
}

/// The notice when a diff found no `git` binary; shown once.
pub const NO_GIT: &str = "diff views not available — install `git`";

/// The web app's overlay on a browser tab another tab took the workspace from.
pub const MOVED: &str = "The workspace is open in another tab.";

/// The TUI's line in place of a terminal too small for the workspace.
pub const TOO_SMALL: &str = "Make the window larger to show the workspace.";

/// The web app's overlay once the workspace ended (the shell exited or the user quit).
pub const ENDED: &str = "The workspace stopped. To use Laura again, start Laura in the terminal.";

/// A path's file name (last `/`- or `\`-separated segment).
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The frozen-pane notice for file `name`, shortened when the full text won't fit in `width`.
pub fn frozen_notice(name: &str, width: u16) -> String {
    // Trailing space: ⚠ (U+26A0) renders width-2 under VS16, so pad or the box clips ~1 cell.
    let full = format!(
        "⚠ {name} changed on disk — Shift+S submit · Ctrl+R refresh (discards unsubmitted inline review) "
    );
    // The TUI's notice box pads by 2 and keeps a 1-cell right margin.
    if full.chars().count() + 3 <= width as usize {
        full
    } else {
        // No filename: a long one overflows 80 cols, and the pane title already names the file.
        "⚠ Shift+S submit · Ctrl+R discards inline review ".to_string()
    }
}
