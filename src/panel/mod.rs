//! A file's review state: an opened file rendered beside the PTY, its cursor, comments, and live reload.
//! Its children read the file: [`render`] styles it, and [`gitdiff`] diffs it against git HEAD.
//! [`cursor`] finds the web app's cursor in its block. [`card`] draws a thread's card rows.

mod card;
pub(crate) mod cursor;
pub mod gitdiff;
pub mod render;

use std::cell::Cell;
use std::ops::{Range, RangeInclusive};
use std::path::Path;
use std::time::SystemTime;

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use serde::Serialize;
use serde_json::{Value, json};

use crate::browser::page_of;
use crate::gitdiff::{ChangeKind, DiffOutcome};
use crate::protocol::PaneId;
use crate::render::{Block, CODE_BG, RULE_SENTINEL, Rendered, plain, render};

/// The gutter's cells between the line number and the text: the space after the number
/// (`view::panel_lines`).
pub(crate) const DECOR: usize = 1;

/// The diff view's `+` and `-` text color.
const DIFF_ADD: Color = Color::Rgb(163, 190, 140); // nord green
const DIFF_DEL: Color = Color::Rgb(191, 97, 106); // nord red

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The lines belong to no markdown block: blank lines between blocks, or a reference definition.
    #[error("the lines show nothing to highlight")]
    NothingToHighlight,
}

/// What the next frame scrolls to, once. The TUI has a cursor for each kind but `Highlight`, so there
/// they are one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Recenter {
    /// A fresh highlight: its lines go to the middle.
    Highlight,
    /// The cursor's line goes to the middle when it is off screen.
    Line,
    /// `Line` for a link, which the web app also flashes: the line has no outline.
    Link,
    /// The diff view turned on or off: the web app keeps the lines that the user sees in place.
    View,
}

/// An opened file rendered beside the PTY. State logic lives here, off the render loop, so tests can build one directly.
pub struct Panel {
    pub path: String,
    /// Plain-text projection reviews and line counting work off, so `L<n>` quotes clean lines even when the display is styled.
    pub content: String,
    /// Styled display spans, 1:1 with `content.lines()` so a gutter number equals the review's `L<n>`.
    styled: Vec<Line<'static>>,
    /// Per-line: pre-formatted lines clip + h-scroll instead of wrapping. 1:1 with `styled`.
    nowrap: Vec<bool>,
    /// 0-based inclusive SOURCE line range each rendered row came from, 1:1 with `styled`.
    /// Identity `(i, i)` for code/diff/plain; a block's range for a collapsed markdown paragraph.
    /// Gutter/highlight/`L<n>` key off this so they match the file's real line numbers (#32).
    source: Vec<(usize, usize)>,
    /// The raw file split into lines — what diff-view renders as a `+`/`-` patch.
    /// `== content.lines()` for non-markdown; the un-joined source for markdown.
    source_lines: Vec<String>,
    /// Markdown's rendered blocks for the web app; see `Rendered::blocks`.
    blocks: Option<Vec<Block>>,
    /// Horizontal scroll offset (chars) applied to nowrap lines; clamped in `scroll_h`.
    pub h_offset: usize,
    /// Selected line, 0-based; where a new comment pins.
    pub cursor: usize,
    /// Agent-directed highlight: 0-based inclusive line range to spotlight (its rows stay
    /// full-color, the rest of the pane dims), centered once when set; `None` = no highlight.
    pub highlight: Option<(usize, usize)>,
    /// Viewport top as (line, rows past that line's first row), remembered across frames so the
    /// view only moves at its edges, and a card added or collapsed above it doesn't shift the lines
    /// on screen (#69). `Cell` because render holds `&Panel`; a panel never crosses threads.
    scroll: Cell<(usize, usize)>,
    /// The next `scroll_offset` scrolls to it and clears it. The web app takes it too: rows as a
    /// frame's `recenter`, an HTML page as `page`'s `jump`, a browser pane's page as `scene`'s `jump`.
    recenter: Cell<Option<Recenter>>,
    /// Review threads, keyed by rendered-line index (1:1 with `styled`); cleared on submit (#45).
    pub threads: Vec<Thread>,
    /// Autoscroll: pin the cursor to the last line on every reload (tail/`--follow`).
    pub follow: bool,
    /// Opened by `laura tail`: pausable whatever its spool path (#152).
    pub tail: bool,
    /// Last-seen source signature (mtime, byte len); drives `reload_if_changed`.
    sig: Option<(SystemTime, u64)>,
    /// Terse read error from the last render, or `None` if the file read cleanly. Drives the open-time stderr warning.
    pub read_error: Option<String>,
    /// Per-source-line git-diff marker vs HEAD, 1:1 with `content.lines()`.
    /// Empty when off (markdown, non-repo, clean). Recomputed on open + reload.
    pub changes: Vec<Option<ChangeKind>>,
    /// Latched once when a diff attempt found no `git` binary; drives the open-time
    /// agent warning. (The user-facing toast reads `gitdiff::git_missing`.)
    pub git_missing: bool,
    /// Deleted-line text keyed by the 0-based source line its gap sits *before*.
    /// Populated with `changes` (same git call); consumed only by the diff view.
    removed: Vec<(usize, Vec<String>)>,
    /// Lines added and removed vs HEAD, summed over the hunks; the border's `+N -M`. Populated with
    /// `changes`; `(0, 0)` when clean, untracked or without `git`.
    pub diff_stat: (usize, usize),
    /// #18: render the panel as an inline `+`/`-` diff vs HEAD instead of the file.
    /// Toggled via `set_diff_view`; recomputed data comes from `refresh_diff`.
    pub diff_view: bool,
    /// The source changed on disk while notes were open, so the pane holds its in-memory snapshot
    /// (a reload would move the lines the notes pin to). Cleared once the notes clear (#45).
    pub source_changed: bool,
    /// A browser pane: `path` is the page's URL, and Laura's browser draws the page.
    pub browser: bool,
    /// The user paused the pane (`p`), so it doesn't reload until resumed (#127).
    pub paused: bool,
    /// A browser pane's rows: the elements its threads sit on, one per row.
    pub anchors: Vec<Anchor>,
}

/// An element a browser pane's thread sits on: its CSS selector and quote, on the page at `url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub selector: String,
    pub quote: String,
    pub url: String,
    /// The page loaded, and browser.js found no element for it.
    pub lost: bool,
}

impl Anchor {
    /// The pane's row, which the inline review quotes.
    pub fn row(&self) -> String {
        format!("{}  \"{}\"", self.selector, self.quote)
    }
}

/// Who wrote a note. `Agent` carries its label; the human is always `User`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    User,
    Agent(String),
}

/// One note in a thread — an author and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub author: Author,
    pub body: String,
}

impl Note {
    fn user(body: String) -> Note {
        Note {
            author: Author::User,
            body,
        }
    }
}

/// A thread pinned to a rendered-line index; `assemble_review` maps it through `source` to file lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub line: usize,
    /// The card shows in full, or minimized to one row. Starts expanded.
    pub collapsed: bool,
    pub root: Note,
    /// Newest last, one level deep.
    pub replies: Vec<Note>,
    /// `n` or `N` found this thread last (`Panel::on_found_thread`).
    found: bool,
}

impl Thread {
    fn new(line: usize, root: Note) -> Thread {
        Thread {
            line,
            collapsed: false,
            root,
            replies: vec![],
            found: false,
        }
    }

    /// Newest note: the last reply, else the root.
    fn last(&self) -> &Note {
        self.replies.last().unwrap_or(&self.root)
    }

    fn last_mut(&mut self) -> &mut Note {
        self.replies.last_mut().unwrap_or(&mut self.root)
    }

    /// Root then replies, in order.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        std::iter::once(&self.root).chain(&self.replies)
    }
}

/// One decision shared by the `c` keypress prefill and its commit, so both agree.
enum UserIntent {
    New,
    Edit,
    Reply,
}

impl Panel {
    /// Read `path` into a panel; a read error becomes visible text, never a panic (the PTY input path must not crash).
    pub fn open(path: String) -> Panel {
        let rendered = render(&path);
        let sig = stat_sig(&path);
        let mut panel = Panel::new(path, rendered, sig);
        panel.refresh_diff();
        panel
    }

    /// A browser pane's panel for `url`: no content, no file to stat or diff.
    pub fn page(url: String) -> Panel {
        let mut panel = Panel::new(url, plain(String::new()), None);
        panel.browser = true;
        panel
    }

    fn new(path: String, rendered: Rendered, sig: Option<(SystemTime, u64)>) -> Panel {
        let Rendered {
            content,
            styled,
            nowrap,
            source,
            source_lines,
            error,
            blocks,
        } = rendered;
        Panel {
            path,
            content,
            styled,
            nowrap,
            source,
            source_lines,
            blocks,
            h_offset: 0,
            cursor: 0,
            highlight: None,
            scroll: Cell::default(),
            recenter: Cell::default(),
            threads: vec![],
            follow: false,
            tail: false,
            sig,
            read_error: error,
            changes: vec![],
            git_missing: false,
            removed: vec![],
            diff_stat: (0, 0),
            diff_view: false,
            source_changed: false,
            browser: false,
            paused: false,
            anchors: vec![],
        }
    }

    fn set_rendered(&mut self, rendered: Rendered) {
        let Rendered {
            content,
            styled,
            nowrap,
            source,
            source_lines,
            error,
            blocks,
        } = rendered;
        self.content = content;
        self.styled = styled;
        self.blocks = blocks;
        self.nowrap = nowrap;
        self.source = source;
        self.source_lines = source_lines;
        self.read_error = error;
    }

    /// A browser pane: the row of the element with `selector` and `quote` on `url`'s page, added
    /// when new. The quote must match too: a changed page can put another element at a thread's
    /// `nth-of-type` path.
    pub fn anchor(&mut self, selector: &str, quote: &str, url: &str) -> usize {
        // One row each, so the inline review stays one line per thread.
        let (selector, quote) = (
            selector.replace(['\n', '\r'], " "),
            quote.replace(['\n', '\r'], " "),
        );
        let page = page_of(url);
        if let Some(i) = self
            .anchors
            .iter()
            .position(|a| a.selector == selector && a.quote == quote && page_of(&a.url) == page)
        {
            return i;
        }
        self.anchors.push(Anchor {
            selector,
            quote,
            url: page.to_string(),
            lost: false,
        });
        let rows: Vec<String> = self.anchors.iter().map(Anchor::row).collect();
        self.set_rendered(plain(rows.join("\n")));
        self.anchors.len() - 1
    }

    /// browser.js's check of `url`'s page: the threads on `lines` (1-based) have no element. Returns
    /// the first comment of each thread that just lost its element.
    pub fn set_lost(&mut self, url: &str, lines: &[usize]) -> Vec<String> {
        let mut gone = vec![];
        for (i, a) in self.anchors.iter_mut().enumerate() {
            if a.url != page_of(url) {
                continue;
            }
            let lost = lines.contains(&(i + 1));
            if lost
                && !a.lost
                && let Some(t) = self.threads.iter().find(|t| t.line == i)
            {
                gone.push(t.root.body.clone());
            }
            a.lost = lost;
        }
        gone
    }

    /// Whether the web app outlines the cursor's line or element while the pane has the focus: it has a
    /// thread, or the user writes a comment on it (`commenting`: in this pane). The user never moves
    /// the cursor itself there, so a cursor alone shows nothing.
    pub(crate) fn outlined(&self, commenting: bool) -> bool {
        commenting || self.cursor_thread().is_some()
    }

    /// A browser pane's threads, cursor and highlight, for browser.js to draw. The cursor is `null`
    /// unless it is `outlined`; `line` is always its line, so the page tells a move from a new outline.
    /// `comment_mode`: a hover outlines the element under the pointer.
    pub(crate) fn scene(&self, focus: bool, commenting: bool, comment_mode: bool) -> Value {
        let at = |line: usize| {
            let a = self.anchors.get(line)?;
            Some(json!({"line": line + 1, "selector": a.selector, "quote": a.quote, "url": a.url}))
        };
        let threads: Vec<Value> = self
            .threads
            .iter()
            .filter_map(|t| {
                let mut v = at(t.line)?;
                // Each author once, as the web app's pins: an initial, and whether it's an agent.
                let mut who: Vec<(String, bool)> = vec![];
                for n in t.notes() {
                    let w = match &n.author {
                        Author::User => ("Y".to_string(), false),
                        Author::Agent(a) if a == "agent" => ("A".to_string(), true),
                        Author::Agent(a) => {
                            (a.chars().take(1).collect::<String>().to_uppercase(), true)
                        }
                    };
                    if !who.contains(&w) {
                        who.push(w);
                    }
                }
                v["n"] = t.notes().count().into();
                v["who"] = json!(who);
                Some(v)
            })
            .collect();
        let cursor = at(self.cursor).filter(|_| self.outlined(commenting));
        let highlight = self.highlight.and_then(|(row, _)| at(row));
        let jump = self.take_recenter();
        json!({"focus": focus, "cursor": cursor, "line": self.cursor_line(), "threads": threads,
               "highlight": highlight, "jump": jump, "comment": comment_mode})
    }

    /// Recompute per-source-line git-diff markers vs HEAD, in source-line space (what `line_changes`
    /// gives); `layout` maps them through `source` to rendered rows (#32). Missing `git` latches
    /// `git_missing`; any other failure clears markers.
    fn refresh_diff(&mut self) {
        match gitdiff::hunks(&self.path) {
            DiffOutcome::Ok(h) => {
                let n = self.source_lines.len();
                self.changes = gitdiff::line_changes(&h, n);
                self.removed = gitdiff::removed_lines(&h, n);
                self.diff_stat = h
                    .iter()
                    .fold((0, 0), |(a, r), h| (a + h.added.len(), r + h.removed.len()));
            }
            DiffOutcome::NoGit => {
                self.git_missing = true;
                self.changes = vec![];
                self.removed = vec![];
                self.diff_stat = (0, 0);
            }
            DiffOutcome::Unavailable => {
                self.changes = vec![];
                self.removed = vec![];
                self.diff_stat = (0, 0);
            }
        }
    }

    /// Enable/disable the inline diff view. Enabling is refused (with a warning to
    /// surface) when there's no diff to show — no `git` binary, or the file is clean
    /// / untracked — because a diff view with no diff is a lie. Returns the warning.
    pub fn set_diff_view(&mut self, on: bool) -> Result<(), String> {
        if !on {
            if self.diff_view {
                self.diff_view = false;
                self.show_view();
            }
            return Ok(());
        }
        if self.git_missing {
            return Err("diff view unavailable — install `git`".into());
        }
        if !self.changes.iter().any(Option::is_some) && self.removed.is_empty() {
            return Err("no changes vs HEAD — nothing to diff".into());
        }
        if !self.diff_view {
            self.diff_view = true;
            self.show_view();
        }
        Ok(())
    }

    /// Enable/disable autoscroll; enabling snaps the cursor to the last line now.
    pub fn set_follow(&mut self, on: bool) {
        self.follow = on;
        if on {
            self.cursor = self.line_count() - 1;
        }
    }

    /// Highlight the rows covering source lines `start..=end` (1-based); the next frame centers them once.
    /// An error leaves the highlight and the cursor as they were.
    pub fn set_highlight(&mut self, start: u32, end: u32) -> Result<(), Error> {
        let (lo, hi) = self.highlight_rows(start, end)?;
        self.highlight = Some((lo, hi));
        // Cursor on `lo`: in the TUI, `c` right after a highlight comments on its first line.
        self.cursor = lo;
        self.recenter.set(Some(Recenter::Highlight));
        Ok(())
    }

    /// Highlight a browser pane's element. The cursor stays where the user left it.
    pub(crate) fn highlight_element(&mut self, selector: &str, quote: &str, url: &str) {
        let row = self.anchor(selector, quote, url);
        self.highlight = Some((row, row));
        self.recenter.set(Some(Recenter::Highlight));
    }

    /// The first and last row that a highlight of source lines `start..=end` (1-based) lights:
    /// *every* rendered row whose source range intersects the request, so a collapsed block
    /// (table/list/alert — many rows sharing one range) lights whole, not just its first row.
    /// When no row is left, a hidden fence at either end lights the code line beside it, and a request
    /// past the end of the file lights the last row.
    pub(crate) fn highlight_rows(&self, start: u32, end: u32) -> Result<(usize, usize), Error> {
        let s0 = start.min(end).saturating_sub(1) as usize;
        let s1 = start.max(end).saturating_sub(1) as usize;
        // First and last rows intersecting [s0, s1]. `position`/`rposition` (not a single lookup per
        // bound) is what keeps a multi-row block whole: both its bounds would otherwise collapse to
        // the block's first row, since every row of it carries the same source range.
        let hit = |&(a, b): &(usize, usize)| a <= s1 && b >= s0;
        let rows = self.source.iter().position(hit);
        let last = self.line_count() - 1;
        rows.zip(self.source.iter().rposition(hit))
            .or_else(|| (s0 >= self.source_lines.len()).then_some((last, last)))
            .and_then(|(lo, hi)| self.trim_to_blocks(lo, hi))
            .or_else(|| {
                let r = self.fence_row(s0).or_else(|| self.fence_row(s1))?;
                Some((r, r))
            })
            .ok_or(Error::NothingToHighlight)
    }

    /// The row beside 0-based source `line`, when `line` is a code block's fence, which has no row:
    /// the block's first row for the opening fence, its last for the closing one.
    fn fence_row(&self, line: usize) -> Option<usize> {
        if self.source.iter().any(|&(a, b)| (a..=b).contains(&line)) {
            return None;
        }
        let blocks = self.blocks();
        let opens = blocks.iter().find(|b| b.l0 == line).map(|b| b.rows.start);
        opens.or_else(|| {
            let mut last = blocks.iter().map(|b| b.rows.end - 1);
            last.find(|&r| self.source[r].1 + 1 == line)
        })
    }

    /// Rows `lo..=hi` without the rows at both ends that belong to no markdown block, or `None` when
    /// no row is left. A file that isn't markdown keeps its rows.
    fn trim_to_blocks(&self, lo: usize, hi: usize) -> Option<(usize, usize)> {
        let shows = |r: &usize| {
            self.blocks
                .as_ref()
                .is_none_or(|bs| bs.iter().any(|b| b.rows.contains(r)))
        };
        Some(((lo..=hi).find(shows)?, (lo..=hi).rfind(shows)?))
    }

    /// Clear the agent-directed highlight; the pane returns to normal (undimmed) rendering.
    /// No viewport change — cursor/scroll stay put.
    pub fn clear_highlight(&mut self) {
        self.highlight = None;
        // A highlight cleared before its frame centers nothing; a pending jump stays.
        if self.recenter.get() == Some(Recenter::Highlight) {
            self.recenter.set(None);
        }
    }

    /// Row `i`'s source lines for diff marks. A code block's hidden fences have no row, so their
    /// changes show on the next row, or on the last row for a fence that ends the file.
    fn diff_span(&self, i: usize) -> Option<RangeInclusive<usize>> {
        let (a, b) = *self.source.get(i)?;
        let prev = i.checked_sub(1).and_then(|p| self.source.get(p));
        let end = if i + 1 == self.source.len() {
            b.max(self.changes.len().saturating_sub(1))
        } else {
            b
        };
        Some(prev.map_or(0, |&(_, pb)| pb + 1).min(a)..=end)
    }

    /// Row `i`'s tint: the highest-ranked added or modified line over its source range
    /// ([`ChangeKind::rank`]). A deletion shows on its removed-lines row ([`gap_row`]), not here.
    fn row_change(&self, i: usize) -> Option<ChangeKind> {
        self.diff_span(i)?
            .filter_map(|s| self.changes.get(s).copied().flatten())
            .filter(|k| !matches!(k, ChangeKind::Removed(_)))
            .max_by_key(|k| k.rank())
    }

    /// Deleted-line count surfacing above row `i`: deletions in its source range, counted on the
    /// range's first row only so a collapsed block shows one gap.
    fn removed_in_row(&self, i: usize) -> Option<usize> {
        let (a, b) = *self.source.get(i)?;
        if i > 0 && self.source.get(i - 1) == Some(&(a, b)) {
            return None; // a continuation row of the same block — gap already emitted
        }
        let n: usize = self
            .diff_span(i)?
            .filter_map(|s| match self.changes.get(s).copied().flatten() {
                Some(ChangeKind::Removed(k)) => Some(k),
                _ => None,
            })
            .sum();
        (n > 0).then_some(n)
    }

    /// Rendered row count, floored at 1 so the cursor always has a valid slot. `styled`, not
    /// `content.lines()`: the join drops a trailing blank markdown row.
    pub fn line_count(&self) -> usize {
        self.styled.len().max(1)
    }

    /// Move the line cursor by `delta`, clamped to `[0, line_count-1]`.
    pub fn move_cursor(&mut self, delta: isize) {
        let last = self.line_count() as isize - 1;
        self.cursor = (self.cursor as isize).saturating_add(delta).clamp(0, last) as usize;
    }

    /// Put the cursor on 1-based source `line`'s first row; `0` and past-EOF clamp to the ends.
    pub fn set_cursor_line(&mut self, line: u32) {
        self.cursor = self.source_line_to_row(line);
    }

    /// `set_cursor_line` for a jump (a shell link, a heading link, a History row): the next frame
    /// centers the line once, if it's off screen, and flashes it in the web app.
    pub fn jump_to_line(&mut self, line: u32) {
        self.set_cursor_line(line);
        self.recenter.set(Some(Recenter::Link));
    }

    /// The next frame centers the cursor's line once, if it's off screen. A fresh highlight's or a
    /// link's own recenter wins.
    pub(crate) fn show_cursor(&self) {
        if matches!(self.recenter.get(), None | Some(Recenter::View)) {
            self.recenter.set(Some(Recenter::Line));
        }
    }

    /// The next frame keeps the lines in view, unless it has another place to show.
    fn show_view(&self) {
        if self.recenter.get().is_none() {
            self.recenter.set(Some(Recenter::View));
        }
    }

    /// The cursor row's first source line, 1-based: the `L<n>` an inline review quotes.
    pub fn cursor_line(&self) -> u32 {
        self.source.get(self.cursor).map_or(self.cursor, |s| s.0) as u32 + 1
    }

    /// The highlight's first and last source lines, 1-based: the lines the pane header names.
    pub fn highlight_lines(&self) -> Option<[u32; 2]> {
        let line = |row: usize, end: bool| {
            self.source
                .get(row)
                .map_or(row, |s| if end { s.1 } else { s.0 }) as u32
                + 1
        };
        self.highlight
            .map(|(lo, hi)| [line(lo, false), line(hi, true)])
    }

    /// A layout row's first source line, 1-based. Diff view tags rows with 0-based source lines,
    /// not rendered lines, so `source` doesn't apply there.
    pub fn row_source_line(&self, row: &PanelRow) -> u32 {
        let line = if self.diff_view {
            row.line
        } else {
            self.source.get(row.line).map_or(row.line, |s| s.0)
        };
        line as u32 + 1
    }

    pub(crate) fn blocks(&self) -> &[Block] {
        self.blocks.as_deref().unwrap_or_default()
    }

    /// The 1-based line of the markdown heading `slug` names, in the content the pane shows.
    pub(crate) fn heading_line(&self, slug: &str) -> Option<u32> {
        crate::render::heading_line(&self.source_lines.join("\n"), slug)
    }

    /// The pending scroll request, cleared.
    pub(crate) fn take_recenter(&self) -> Option<Recenter> {
        self.recenter.take()
    }

    /// Mouse wheel: scroll the view and carry the cursor along, both by `delta` lines.
    pub fn scroll_view(&mut self, delta: isize) {
        let (line, _) = self.scroll.get();
        self.scroll.set((line.saturating_add_signed(delta), 0));
        self.move_cursor(delta);
    }

    /// Scroll pre-formatted lines horizontally by `delta` chars, clamped to `[0, max_width-1]`.
    ///
    /// ponytail: avail-independent clamp — a short nowrap line in a wide panel can over-scroll into
    /// its blank tail, but content can never scroll fully off. Make it avail-aware if the tail annoys.
    pub fn scroll_h(&mut self, delta: isize) {
        let max = self.max_nowrap_width().saturating_sub(1) as isize;
        self.h_offset = (self.h_offset as isize).saturating_add(delta).clamp(0, max) as usize;
    }

    /// Widest nowrap line in chars (0 if none), the horizontal-scroll extent.
    fn max_nowrap_width(&self) -> usize {
        self.styled
            .iter()
            .zip(&self.nowrap)
            .filter(|(_, nw)| **nw)
            .map(|(line, _)| line.spans.iter().map(|s| s.content.chars().count()).sum())
            .max()
            .unwrap_or(0)
    }

    /// The thread on rendered line `line`, if any.
    pub fn thread_at(&self, line: usize) -> Option<&Thread> {
        self.threads.iter().find(|t| t.line == line)
    }

    fn thread_at_mut(&mut self, line: usize) -> Option<&mut Thread> {
        self.threads.iter_mut().find(|t| t.line == line)
    }

    /// How many threads — gates the title and `S`, and the gutter shows them all.
    pub fn thread_count(&self) -> usize {
        self.threads.len()
    }

    /// Toggle collapse of the thread on `line`'s canonical row (no-op if none).
    pub fn toggle_collapsed(&mut self, line: usize) {
        let row = self.canonical_row(line);
        if let Some(t) = self.thread_at_mut(row) {
            t.collapsed = !t.collapsed;
        }
    }

    /// Set every thread's collapse to `v` (bulk `r`).
    pub fn set_all_collapsed(&mut self, v: bool) {
        for t in &mut self.threads {
            t.collapsed = v;
        }
    }

    /// What `c` does on the cursor line: new thread, edit your own newest note, or reply.
    fn user_intent(&self) -> UserIntent {
        match self.thread_at(self.canonical_row(self.cursor)) {
            None => UserIntent::New,
            Some(t) if matches!(t.last().author, Author::User) => UserIntent::Edit,
            Some(_) => UserIntent::Reply,
        }
    }

    /// `c` seam: expand the cursor's thread and return the edit-prefill seed (edited note, else empty).
    pub fn begin_comment(&mut self) -> String {
        let row = self.canonical_row(self.cursor);
        if let Some(t) = self.thread_at_mut(row) {
            t.collapsed = false;
        }
        match self.user_intent() {
            UserIntent::Edit => self
                .thread_at(row)
                .map(|t| t.last().body.clone())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Commit the human's draft on Enter (contextual new / edit / reply).
    pub fn author_note(&mut self, text: String) {
        let row = self.canonical_row(self.cursor);
        // No empty threads/replies; empty on your own comment deletes it. Esc cancels.
        if text.trim().is_empty() {
            if matches!(self.user_intent(), UserIntent::Edit)
                && let Some(t) = self.thread_at_mut(row)
                && t.replies.pop().is_none()
            {
                self.threads.retain(|t| t.line != row);
            }
            return;
        }
        match self.user_intent() {
            UserIntent::New => self.threads.push(Thread::new(row, Note::user(text))),
            UserIntent::Edit => {
                self.thread_at_mut(row).unwrap().last_mut().body = text;
            }
            UserIntent::Reply => {
                self.thread_at_mut(row)
                    .unwrap()
                    .replies
                    .push(Note::user(text));
            }
        }
    }

    /// The agent's write path. `line` is a 1-based file line; `body` starts a thread or appends a
    /// reply. `Err` on an empty body, and `Err` past EOF so a stale line can't clamp onto another thread.
    pub fn agent_note(
        &mut self,
        line: u32,
        body: Option<String>,
        author: Option<String>,
    ) -> Result<(), String> {
        let body = body
            .filter(|b| !b.trim().is_empty())
            .ok_or("comment needs a body")?;
        let n = self.source_lines.len();
        if (line.saturating_sub(1) as usize) >= n {
            return Err(format!("line {line} is past the file's {n} lines"));
        }
        let row = self.source_line_to_row(line);
        let name = author.unwrap_or_else(|| "agent".into());
        let note = Note {
            author: Author::Agent(name),
            body,
        };
        match self.thread_at_mut(row) {
            Some(t) => t.replies.push(note),
            None => self.threads.push(Thread::new(row, note)),
        }
        Ok(())
    }

    /// First rendered row at or after 1-based file `line`, so a hidden fence line goes to the next row;
    /// clamps to the last row past the end. ponytail: a closing fence goes to the row after its block,
    /// not the block's last row.
    fn source_line_to_row(&self, line: u32) -> usize {
        let s = line.saturating_sub(1) as usize;
        self.source
            .iter()
            .position(|&(_, b)| b >= s)
            .unwrap_or_else(|| self.source.len().saturating_sub(1))
    }

    /// A rendered `row` mapped to its block's first row — where both write paths key threads, so a
    /// comment on any row of a folded block hits one shared thread (#45).
    fn canonical_row(&self, row: usize) -> usize {
        match self.source.get(row) {
            Some(&(a, _)) => self.source_line_to_row(a as u32 + 1),
            None => row,
        }
    }

    /// The thread on the cursor's canonical row, if any (what `r`/`c` key off).
    pub fn cursor_thread(&self) -> Option<&Thread> {
        self.thread_at(self.canonical_row(self.cursor))
    }

    /// Threads at-or-above vs strictly below the cursor's canonical row — the title's ↑/↓ counter,
    /// so `a + b` equals the thread count (#45).
    pub fn thread_split(&self) -> (usize, usize) {
        let row = self.canonical_row(self.cursor);
        let below = self.threads.iter().filter(|t| t.line > row).count();
        (self.threads.len() - below, below)
    }

    /// Rendered row of the nearest thread after (`fwd`) or before the cursor — the `n`/`N` target,
    /// wrapping around the ends. A browser pane's thread whose element the page lost shows only in
    /// the thread list, so `n`/`N` skip it (#124). None with no other thread to stop on.
    pub fn thread_jump(&self, fwd: bool) -> Option<usize> {
        let row = self.canonical_row(self.cursor);
        let lines = self
            .threads
            .iter()
            .map(|t| t.line)
            .filter(|&l| !self.lost(l));
        if fwd {
            lines
                .clone()
                .filter(|&l| l > row)
                .min()
                .or_else(|| lines.min())
        } else {
            lines
                .clone()
                .filter(|&l| l < row)
                .max()
                .or_else(|| lines.max())
        }
    }

    /// `n` or `N`: the cursor on the thread that `thread_jump` finds, which is the found thread now.
    pub(crate) fn jump_thread(&mut self, fwd: bool) {
        let found = self.thread_jump(fwd);
        for t in &mut self.threads {
            t.found = Some(t.line) == found;
        }
        if let Some(row) = found {
            self.cursor = row;
            self.show_cursor();
        }
    }

    /// Expand the cursor's thread, and scroll to it.
    pub(crate) fn show_thread(&mut self) {
        let row = self.canonical_row(self.cursor);
        if let Some(t) = self.thread_at_mut(row) {
            t.collapsed = false;
        }
        self.show_cursor();
    }

    /// The cursor is still on the thread that `n` or `N` found last, and the page still has its element.
    pub(crate) fn on_found_thread(&self) -> bool {
        self.cursor_thread()
            .is_some_and(|t| t.found && !self.lost(t.line))
    }

    /// The page lost the element of row `line`, in a browser pane.
    fn lost(&self, line: usize) -> bool {
        self.anchors.get(line).is_some_and(|a| a.lost)
    }

    /// `Shift+S`: build the review, hand it to `send`, and clear the threads only once it's sent —
    /// a failed send keeps them so the user can retry (#72).
    pub fn submit_review(
        &mut self,
        pane: PaneId,
        overall: &str,
        send: impl FnOnce(&str) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        send(&self.assemble_review(pane, overall))?;
        self.threads.clear();
        Ok(())
    }

    /// `Ctrl+Enter`: the cursor's thread alone as a review, handed to `send`; only a sent one
    /// leaves the threads, and the others stay.
    pub fn submit_thread(
        &mut self,
        pane: PaneId,
        send: impl FnOnce(&str) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let row = self.canonical_row(self.cursor);
        let Some(t) = self.thread_at(row) else {
            return Ok(());
        };
        send(&self.assemble(pane, "", vec![t]))?;
        self.threads.retain(|t| t.line != row);
        Ok(())
    }

    /// A thread's 0-based source line range (a block's whole range for a markdown thread).
    pub fn thread_source(&self, t: &Thread) -> (usize, usize) {
        self.source.get(t.line).copied().unwrap_or((t.line, t.line))
    }

    /// PR-style review of every thread for PTY injection (`assemble`).
    pub fn assemble_review(&self, pane: PaneId, overall: &str) -> String {
        self.assemble(pane, overall, self.threads.iter().collect())
    }

    /// The review block over `threads`: each thread under a 1-based source header (`L<n>` or
    /// `L<a>-<b>` for a block), author-labeled; `overall` omitted when empty (#45).
    fn assemble(&self, pane: PaneId, overall: &str, mut threads: Vec<&Thread>) -> String {
        let mut out = format!("[laura review · pane #{pane} · {}]\n", self.path);
        // A frozen snapshot's line numbers are against the reviewed content, not disk — warn the agent.
        if self.source_changed {
            out.push_str(
                "⚠ file changed on disk since this inline review — line numbers are against the snapshot\n",
            );
        }
        if !overall.is_empty() {
            out.push_str(&format!("\n{overall}\n"));
        }
        threads.sort_by_key(|t| t.line);
        for t in threads {
            out.push('\n');
            // Header is the row's source range: `L<n>` for a 1:1 line, `L<a>-<b>` for a block (#32).
            let (a, b) = self.thread_source(t);
            let hdr = if a == b {
                format!("L{}", a + 1)
            } else {
                format!("L{}-{}", a + 1, b + 1)
            };
            // A browser pane's thread names its element, and its page when the pane moved on.
            if let Some(anchor) = self.anchors.get(t.line) {
                if anchor.url != page_of(&self.path) {
                    out.push_str(&format!("{}  ", anchor.url));
                }
                out.push_str(&format!("{}\n", anchor.row()));
            } else {
                // Raw source line, not the rendered row: a table/list thread carries `| c | 3 |`, not box glyphs.
                // In short: the agent finds the line by its number, and a minified line can be 100 KB (#332).
                match self.source_lines.get(a) {
                    Some(text) => out.push_str(&format!("{hdr}  {}\n", quote(text))),
                    None => out.push_str(&format!("{hdr}\n")),
                }
            }
            for note in t.notes() {
                // The agent wrote its comment and can read it whole in its journal (#332).
                if let Author::Agent(n) = &note.author {
                    out.push_str(&format!("      > [{n}] {}\n", quote(&note.body)));
                    continue;
                }
                // Quote every line, or the agent reads a multi-line comment's tail as outside the thread (#92).
                let mut lines = note.body.lines();
                out.push_str(&format!("      > [user] {}\n", lines.next().unwrap_or("")));
                for l in lines {
                    out.push_str(&format!("      > {l}\n"));
                }
            }
        }
        out
    }

    /// The digits of the gutter's line number, sized off the largest *source* line number (a
    /// collapsed block makes it exceed `styled.len()`). At least 2, so Neovim's 2-cell sign fits in
    /// the number column of a short file and the editor's text keeps its column.
    pub(super) fn gutter_width(&self) -> usize {
        self.source_lines.len().max(1).to_string().len().max(2)
    }

    /// Lay the panel into visual rows for an `inner_w`-wide area. Wrapping here (not the widget) keeps rows 1:1 so scroll, scrollbar, and `L<n>` stay exact.
    pub fn layout(&self, inner_w: usize) -> PanelLayout {
        if self.diff_view {
            return self.diff_layout(inner_w);
        }
        let gutter_width = self.gutter_width();
        let tw = inner_w.saturating_sub(gutter_width + DECOR).max(1);
        let mut rows = vec![];
        let mut starts = vec![];
        let mut block_start = 0;
        // An EOF deletion has no line below it, so its gap goes below the last line (#142). An emptied
        // file shows no gap.
        let eof_n: usize = self
            .removed
            .iter()
            .filter(|(at, _)| !self.source_lines.is_empty() && *at == self.source_lines.len())
            .map(|(_, texts)| texts.len())
            .sum();
        let mut eof = None;
        for (i, line) in self.styled.iter().enumerate() {
            // Rows of one block share a source range; its first row is where threads key.
            if i == 0 || self.source[i] != self.source[i - 1] {
                block_start = i;
            }
            // A deletion has no surviving line to tint, so emit a removed-lines row
            // *above* line `i`. Pushed before `starts[i]` so the row sits outside
            // line `i`'s selectable span and the `starts` invariant holds.
            if let Some(n) = self.removed_in_row(i) {
                rows.push(gap_row(n, i, tw));
            }
            starts.push(rows.len());
            let chunks = self.line_chunks(i, line, tw);
            for (k, chunk) in chunks.into_iter().enumerate() {
                rows.push(PanelRow {
                    line: i,
                    // Gutter shows the block's *first* source line, not the rendered index.
                    gutter: (k == 0).then_some(self.source[i].0 + 1),
                    spans: chunk,
                    comment: false,
                    // The tint runs every wrapped row of the changed paragraph; row_change folds
                    // the block's source range, identical for each row of line i (#35).
                    change: self.row_change(i),
                });
            }
            // The EOF gap sits between the last line and its card, as the web app orders them.
            if i + 1 == self.styled.len() && eof_n > 0 {
                eof = Some(rows.len()..rows.len() + 1);
                rows.push(gap_row(eof_n, i, tw));
            }
            // A folded block's card lands after its last row so it never splits the block (#70).
            if self.source.get(i + 1) != self.source.get(i) {
                rows.extend(self.thread_rows(block_start, i, inner_w));
            }
        }
        // Box fenced code into a rectangle once the rows are finished; it adds no rows, so `starts`
        // stays valid.
        box_fenced(&mut rows, &self.styled, &self.nowrap);
        PanelLayout {
            eof: eof.unwrap_or(rows.len()..rows.len()),
            rows,
            starts,
            gutter_width,
        }
    }

    /// Rendered line `i`'s rows at text width `tw`: a pre-formatted line clips to the horizontal
    /// window, anything else word-wraps.
    fn line_chunks(&self, i: usize, line: &Line<'static>, tw: usize) -> Vec<Vec<Span<'static>>> {
        let nowrap = self.nowrap.get(i).copied().unwrap_or(false);
        // A thematic-break sentinel stretches full-width; everything else word-wraps.
        if line.spans.len() == 1 && line.spans[0].content.as_ref() == RULE_SENTINEL {
            vec![vec![Span::styled("─".repeat(tw), line.spans[0].style)]]
        } else if nowrap {
            // Pre-formatted: clip to the horizontal window instead of wrapping. Judge fenced
            // from the source: a clipped row ends in a bg-less `›` and would drop out of the
            // box. Fenced rows clip 2 narrower for `box_fenced`'s 1-cell pad per side (#65).
            let fenced = is_fenced_row(&line.spans);
            let w = if fenced {
                tw.saturating_sub(2).max(1)
            } else {
                tw
            };
            let mut row = clip_spans(&line.spans, self.h_offset, w);
            if fenced
                && let Some(bg) = row.iter().find_map(|s| s.style.bg)
                && let Some(m) = row.last_mut().filter(|s| s.style.bg.is_none())
            {
                m.style.bg = Some(bg); // keep the `›` inside the box
            }
            vec![row]
        } else {
            wrap_spans(&cap_inline(&line.spans), tw)
        }
    }

    /// #18: lay the panel out as an inline diff vs HEAD — deleted lines as red `-` rows above green
    /// `+` added/modified lines, unchanged plain. A `-` row's `change` is `Removed(1)` and a `+`
    /// row's `Added`, also for a modified line, so both front-ends tint it as the file view does. Iterates the raw `source_lines`, so `changes`/
    /// `removed` index straight in and markdown shows a readable patch, not an overlay on prose (#32).
    ///
    /// ponytail: markdown's cursor is rendered-row space while these rows key to source lines, so the
    /// diff-view cursor anchor is approximate — a read mode, block-close.
    fn diff_layout(&self, inner_w: usize) -> PanelLayout {
        let gutter_width = self.gutter_width();
        // Match `layout`'s gutter, so the text keeps its column when the diff view turns on.
        let tw = inner_w.saturating_sub(gutter_width + DECOR).max(1);
        let green = Style::default().fg(DIFF_ADD);
        let red = Style::default().fg(DIFF_DEL);
        let line_count = self.source_lines.len().max(1);
        let lines: Vec<&str> = self.source_lines.iter().map(String::as_str).collect();
        let mut rows = vec![];
        let mut starts = vec![];
        let mut eof = 0..0;
        // Emit the red `-` rows queued *before* source line `at` (deletions key here).
        let removed_at = |rows: &mut Vec<PanelRow>, at: usize| {
            for (idx, texts) in self.removed.iter().filter(|(i, _)| *i == at) {
                for t in texts {
                    for chunk in wrap_line(&format!("-{t}"), tw) {
                        rows.push(PanelRow {
                            line: (*idx).min(line_count - 1),
                            gutter: None,
                            spans: vec![Span::styled(chunk, red)],
                            comment: false,
                            change: Some(ChangeKind::Removed(1)),
                        });
                    }
                }
            }
        };
        for i in 0..line_count {
            removed_at(&mut rows, i);
            starts.push(rows.len());
            let (prefix, style, change) = match self.changes.get(i).copied().flatten() {
                Some(ChangeKind::Added | ChangeKind::Modified) => {
                    ('+', Some(green), Some(ChangeKind::Added))
                }
                _ => (' ', None, None), // context, incl. the surviving line below a deletion gap
            };
            let text = lines.get(i).copied().unwrap_or("");
            for (k, chunk) in wrap_line(&format!("{prefix}{text}"), tw)
                .into_iter()
                .enumerate()
            {
                let span = match style {
                    Some(s) => Span::styled(chunk, s),
                    None => Span::raw(chunk),
                };
                rows.push(PanelRow {
                    line: i,
                    gutter: (k == 0).then_some(i + 1),
                    spans: vec![span],
                    comment: false,
                    change,
                });
            }
            // The EOF deletion sits between the last line and its card, as the web app orders them.
            if i + 1 == line_count {
                let start = rows.len();
                removed_at(&mut rows, line_count);
                eof = start..rows.len();
            }
            // A thread shows below its first source line, as the web app places its card.
            for t in self.threads.iter().filter(|t| self.thread_source(t).0 == i) {
                rows.extend(self.thread_rows(t.line, i, inner_w));
            }
        }
        PanelLayout {
            eof,
            rows,
            starts,
            gutter_width,
        }
    }

    /// Rows scrolled off the top. The offset is remembered and moves only when the cursor line
    /// (with its wrapped rows and card) leaves the view (#69). Idempotent for the same inputs, so
    /// render and copy read the same viewport.
    pub fn scroll_offset(&self, layout: &PanelLayout, view_h: usize) -> usize {
        let last_row = layout.rows.len().saturating_sub(1);
        // Clamps a stale offset after reload/resize/collapse.
        let max_off = layout.rows.len().saturating_sub(view_h);
        // Rows are sorted by `line` (gap, line, card rows all tag `i`), so a line's first row bisects.
        let first = |line: usize| layout.rows.partition_point(|r| r.line < line);
        let anchor = |off: usize| {
            layout
                .rows
                .get(off)
                .map_or((0, off), |r| (r.line, off - first(r.line)))
        };
        let (line, past) = self.scroll.get();
        let mut off = (first(line) + past).min(max_off);
        // Fresh agent highlight (`set_highlight` leaves the cursor on its first line), or a jump:
        // center the span once, or top-anchor it when it's taller than the pane (margin saturates
        // to 0) so the reader starts at its top. A jump to a line on screen keeps the view.
        if let Some(recenter) = self.take_recenter() {
            let hl = recenter == Recenter::Highlight;
            let (lo, hi) = self
                .highlight
                .filter(|_| hl)
                .unwrap_or((self.cursor, self.cursor));
            let start = layout.starts.get(lo).copied().unwrap_or(0);
            let end = line_end_row(layout, hi).unwrap_or(last_row);
            if hl || start < off || end >= off + view_h {
                let margin = view_h.saturating_sub(end - start + 1) / 2;
                let off = start.saturating_sub(margin).min(max_off);
                self.scroll.set(anchor(off));
                return off;
            }
        }
        let start = layout.starts.get(self.cursor).copied().unwrap_or(last_row);
        let end = line_end_row(layout, self.cursor).unwrap_or(last_row);
        if end >= off + view_h {
            off = (end + 1).saturating_sub(view_h);
        }
        if start < off {
            off = start; // a line taller than the view shows its top
        }
        self.scroll.set(anchor(off));
        off
    }

    /// Re-read `content` when the source's `(mtime, len)` changed; returns whether it reloaded. Errors surface as text but still update `sig`, so a missing file doesn't respin.
    ///
    /// ponytail: same-length edit within one mtime tick is missed — content hash or `notify` if it bites.
    /// ponytail: a comment past a shrunk file's EOF won't render; re-anchor on reload if it confuses.
    pub fn reload_if_changed(&mut self) -> bool {
        // A URL has no file to stat; Laura's browser shows the page live.
        if self.browser {
            return false;
        }
        // Keep `sig`, so the resume sees the change.
        if self.paused {
            // A submit ends the freeze; the pane keeps the content it holds until resumed.
            self.source_changed &= !self.threads.is_empty();
            return false;
        }
        let sig = stat_sig(&self.path);
        if sig == self.sig {
            return false;
        }
        if !self.threads.is_empty() {
            self.source_changed = true; // freeze: hold the snapshot the notes pin to, don't touch self.sig
            return false; // stays "dirty" so we keep noticing until the notes clear (submit/Ctrl+R)
        }
        self.set_rendered(render(&self.path));
        self.sig = sig;
        // Keep the scroll offset unless the new content is now too narrow to reach it.
        self.h_offset = self.h_offset.min(self.max_nowrap_width().saturating_sub(1));
        let last = self.line_count() - 1;
        // Autoscroll: the newest line stays selected, and a new one comes into view.
        if self.follow && self.cursor != last {
            self.cursor = last;
            self.show_cursor();
        }
        self.cursor = self.cursor.min(last);
        // Clamp a stored highlight so a shrunk file doesn't strand it past EOF, and clear one that no
        // longer shows: it would dim every block.
        if let Some((lo, hi)) = self.highlight {
            match self.trim_to_blocks(lo.min(last), hi.min(last)) {
                None => self.clear_highlight(),
                rows => self.highlight = rows,
            }
        }
        self.refresh_diff();
        self.source_changed = false;
        true
    }

    /// A tail pane, or a file pane with `--follow`, can pause (#127).
    pub fn pausable(&self) -> bool {
        !self.browser && (self.follow || self.tail)
    }

    /// `p`: pause or resume. A resume reloads; with threads, the reload freezes the pane instead.
    pub fn set_paused(&mut self, on: bool) {
        self.paused = on;
        if !on {
            self.reload_if_changed();
            // A resume with no new output still moves the cursor to the last line.
            if self.follow && !self.source_changed {
                self.cursor = self.line_count() - 1;
                self.show_cursor();
            }
        }
    }

    /// `Ctrl+R`: drop pending notes and refresh the pane to the on-disk file. A browser pane drops
    /// its rows too; the tab reloads its page.
    pub fn discard_and_reload(&mut self) {
        self.paused = false;
        self.threads.clear();
        if self.browser {
            // The highlight's row would name another element.
            self.highlight = None;
            self.anchors.clear();
            self.set_rendered(plain(String::new()));
            self.cursor = 0;
        }
        self.sig = None;
        self.reload_if_changed();
    }
}

/// One visual row of a laid-out panel. `gutter` is `Some(n)` on a line's first row, `None` on continuations/comments; `comment` marks a dimmed `<- …` row.
pub struct PanelRow {
    pub line: usize,
    pub gutter: Option<usize>,
    /// Styled, width-fit spans for this visual row (leading indent included).
    pub spans: Vec<Span<'static>>,
    pub comment: bool,
    /// The row's tint: Added or Modified on a text row, folded from its source range; Removed on a
    /// removed-lines row; `None` on a card row and in the diff view (#32, #215).
    pub change: Option<ChangeKind>,
}

impl PanelRow {
    /// The row's plain text, styling and indent flattened.
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.content.as_ref()).collect()
    }
}

/// A panel's rows, each source line's start row (scroll), and the gutter digit width.
pub struct PanelLayout {
    pub rows: Vec<PanelRow>,
    pub starts: Vec<usize>,
    pub gutter_width: usize,
    /// The rows of a deletion at the end of the file, below the last line. Empty, at `rows.len()`,
    /// when there is none.
    pub eof: Range<usize>,
}

impl PanelLayout {
    /// The column a row's text starts at, past the gutter.
    pub fn text_col(&self) -> usize {
        self.gutter_width + DECOR
    }

    /// Whether row `j` is one of a thread's card rows, which the TUI draws and the web app doesn't.
    /// A removed-lines row sits before its line's start, or in `eof`.
    pub(crate) fn is_card(&self, j: usize) -> bool {
        let row = &self.rows[j];
        row.comment && j > self.starts[row.line] && !self.eof.contains(&j)
    }
}

/// A removed-lines row for `n` lines, tagged `line`, its dashes reaching the edge of text width `tw`.
fn gap_row(n: usize, line: usize, tw: usize) -> PanelRow {
    let word = if n == 1 { "line" } else { "lines" };
    let mut label = format!("── {n} {word} removed ");
    // The row's indent is the gutter's, so the dashes reach the pane edge at the text width.
    let dashes = tw.saturating_sub(label.chars().count());
    label.push_str(&"─".repeat(dashes));
    PanelRow {
        line,
        gutter: None,
        // No color of its own: each front-end colors the row with the Removed tint.
        spans: vec![Span::raw(label)],
        comment: true,
        change: Some(ChangeKind::Removed(n)),
    }
}

/// The last row belonging to source `line`, scanning forward from its `starts` entry.
///
/// A git-diff gap/deletion row is tagged with the line it precedes but sits *before* that
/// line's `starts` entry (deliberately outside its selectable span — see `layout`/`diff_layout`).
/// So `starts[line + 1] - 1` is not reliably `line`'s own last row: it can land on a gap row
/// queued for `line + 1` instead, off by however many rows that gap spans. Scanning forward from
/// `starts[line]` while rows keep matching `line` sidesteps that regardless of gap size.
fn line_end_row(layout: &PanelLayout, line: usize) -> Option<usize> {
    let mut end = *layout.starts.get(line)?;
    while layout.rows.get(end + 1).is_some_and(|r| r.line == line) {
        end += 1;
    }
    Some(end)
}

/// A fenced-code row: ≥1 span carrying the `code()` bg box (an empty code line's only span is
/// blank), and every non-blank span carrying it. Mirrors `render::classify_nowrap`'s code-block
/// rule — plain code *files* are fg-only, so they don't match.
fn is_fenced_row(spans: &[Span<'static>]) -> bool {
    spans.iter().any(|s| s.style.bg.is_some())
        && spans
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .all(|s| s.style.bg.is_some())
}

/// Box each contiguous run of fenced-code rows into a uniform rectangle: pad every row's code bg to
/// the run's widest content plus a 1-cell inner space on each side. Hugs the code, not the pane edge.
fn box_fenced(rows: &mut [PanelRow], styled: &[Line<'static>], nowrap: &[bool]) {
    let src = |r: &PanelRow| styled.get(r.line).map_or(&[][..], |l| &l.spans[..]);
    let code_style =
        |spans: &[Span<'static>]| spans.iter().find(|s| s.style.bg.is_some()).map(|s| s.style);
    // A fenced line h-scrolled past its end clips to blank; judge it by its source so it stays
    // boxed instead of breaking the rectangle.
    let fenced = |r: &PanelRow| {
        nowrap.get(r.line).copied().unwrap_or(false)
            && (is_fenced_row(&r.spans)
                || (code_style(&r.spans).is_none() && is_fenced_row(src(r))))
    };
    let width = |r: &PanelRow| {
        r.spans
            .iter()
            .map(|s| s.content.chars().count())
            .sum::<usize>()
    };
    let mut i = 0;
    while i < rows.len() {
        if rows[i].comment || !fenced(&rows[i]) {
            i += 1;
            continue;
        }
        // A card inside the block keeps one box around the code. Card rows carry a pre-sized
        // rounded box; boxing them would double-wrap it.
        let end = i + rows[i..]
            .iter()
            .take_while(|r| r.comment || fenced(r))
            .count();
        let w = rows[i..end]
            .iter()
            .filter(|r| !r.comment)
            .map(width)
            .max()
            .unwrap_or(0);
        for r in rows[i..end].iter_mut().filter(|r| !r.comment) {
            // Pad cells carry the row's own code style, so they dim/band exactly like the block.
            let style = code_style(&r.spans)
                .or_else(|| code_style(src(r)))
                .unwrap_or_default();
            let used = width(r);
            let mut boxed = vec![Span::styled(" ", style)];
            boxed.append(&mut r.spans);
            boxed.push(Span::styled(" ".repeat(w - used + 1), style));
            r.spans = boxed;
        }
        i = end;
    }
}

/// Wrap each maximal run of inline-code (bg) spans with full-cell end caps (`█`, fg = code bg on the
/// default bg) so the chip carries a solid cell of colour before and after its glyphs — reads as
/// padding, not the blank half-cell a half-block cap leaves on its outer side. Plain Unicode block
/// element — no Nerd font needed. Runs per prose line before wrapping, so the wrap counts the caps.
fn cap_inline(spans: &[Span<'static>]) -> Vec<Span<'static>> {
    let cap = || Span::styled("\u{2588}", Style::default().fg(CODE_BG));
    let mut out: Vec<Span<'static>> = vec![];
    let mut i = 0;
    while i < spans.len() {
        if spans[i].style.bg.is_none() {
            out.push(spans[i].clone());
            i += 1;
            continue;
        }
        let j = i + spans[i..]
            .iter()
            .take_while(|s| s.style.bg.is_some())
            .count();
        let run: Vec<(char, Style)> = spans[i..j]
            .iter()
            .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
            .collect();
        // A chip's edge spaces go outside its caps, so each cap stays glued to a glyph: `wrap_spans`
        // breaks at spaces and would otherwise strand a cap on the next row. An all-space chip keeps them.
        let space = |(c, _): &&(char, Style)| *c == ' ';
        let lead = run.iter().take_while(space).count();
        let (lead, trail) = if lead == run.len() {
            (0, 0)
        } else {
            (lead, run.iter().rev().take_while(space).count())
        };
        if lead > 0 {
            out.push(Span::raw(" ".repeat(lead)));
        }
        out.push(cap());
        out.extend(coalesce_spans(run[lead..run.len() - trail].to_vec()));
        out.push(cap());
        if trail > 0 {
            out.push(Span::raw(" ".repeat(trail)));
        }
        i = j;
    }
    out
}

/// Greedy word-wrap `text` to `width` columns, hard-splitting over-long words. Always returns at least one row.
///
/// ponytail: counts `char`s, not display width — `unicode-width` if CJK glyphs bite.
pub fn wrap_line(text: &str, width: usize) -> Vec<String> {
    wrap_spans(&[Span::raw(text.to_string())], width)
        .into_iter()
        .map(|row| row.iter().map(|s| s.content.as_ref()).collect())
        .collect()
}

/// Style-preserving `wrap_line`: word-wrap `spans` to `width`, re-coalescing equal-style runs. Same row invariant.
pub fn wrap_spans(spans: &[Span<'static>], width: usize) -> Vec<Vec<Span<'static>>> {
    // Flatten to (char, style) and wrap on chars.
    let chars: Vec<(char, Style)> = spans
        .iter()
        .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
        .collect();

    // Preserve leading indentation: split it off, wrap the rest, re-attach to row 0.
    let lead = chars.iter().take_while(|(c, _)| *c == ' ').count();
    let (indent, body) = chars.split_at(lead);

    // Split on ' ' into style-carrying words, remembering each separator space's own style so an
    // intra-chip space keeps the code bg (contiguous chip) while a prose space between two chips
    // stays plain. `sep` is the style of the space that *precedes* the word (unused on word 0).
    let mut words: Vec<(Style, Vec<(char, Style)>)> = vec![(Style::default(), vec![])];
    for &(c, st) in body {
        if c == ' ' {
            words.push((st, vec![]));
        } else {
            words
                .last_mut()
                .expect("words is seeded with one bucket")
                .1
                .push((c, st));
        }
    }

    let first_w = width.saturating_sub(lead).max(1);
    let cap = |rows: usize| if rows == 0 { first_w } else { width };
    let mut rows: Vec<Vec<(char, Style)>> = vec![];
    let mut cur: Vec<(char, Style)> = vec![];
    for (sep_style, mut word) in words {
        while word.len() > cap(rows.len()) {
            if !cur.is_empty() {
                rows.push(std::mem::take(&mut cur));
                continue;
            }
            let rest = word.split_off(cap(rows.len()));
            rows.push(std::mem::take(&mut word));
            word = rest;
        }
        let sep = usize::from(!cur.is_empty());
        if !cur.is_empty() && cur.len() + sep + word.len() > cap(rows.len()) {
            rows.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push((' ', sep_style)); // keep the source space's style (code bg stays contiguous)
        }
        cur.extend(word);
    }
    rows.push(cur);
    // ponytail: an indent at least `width` wide still pushes row 0 past `width`; panel clips it.
    if !indent.is_empty() {
        let first = rows
            .first_mut()
            .expect("rows always has at least one entry");
        first.splice(0..0, indent.iter().copied());
    }

    rows.into_iter().map(coalesce_spans).collect()
}

/// Clip `spans` to the char window `[h_offset, h_offset+width)` as one row. A right-clip (content
/// past the window) replaces the last visible column with a dim `›`. Reuses the flatten + coalesce
/// machinery of `wrap_spans`; no wrapping.
pub fn clip_spans(spans: &[Span<'static>], h_offset: usize, width: usize) -> Vec<Span<'static>> {
    let chars: Vec<(char, Style)> = spans
        .iter()
        .flat_map(|s| s.content.chars().map(|c| (c, s.style)))
        .collect();
    let total = chars.len();
    let mut window: Vec<(char, Style)> = chars.into_iter().skip(h_offset).take(width).collect();
    if total > h_offset + width
        && let Some(last) = window.last_mut()
    {
        *last = ('›', Style::default().fg(Color::Rgb(90, 90, 90)));
    }
    coalesce_spans(window)
}

/// Merge adjacent equal-style chars back into `Span`s.
fn coalesce_spans(row: Vec<(char, Style)>) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = vec![];
    for (c, st) in row {
        match spans.last_mut() {
            Some(s) if s.style == st => s.content.to_mut().push(c),
            _ => spans.push(Span::styled(c.to_string(), st)),
        }
    }
    spans
}

/// Wrap `text` in bracketed paste (`ESC[200~ … ESC[201~`) for PTY injection: newlines stay inside the
/// markers so a line-reading REPL doesn't submit early. `submit` appends one trailing `\r` (outside the
/// markers) to submit once — review injection wants it, keyboard paste doesn't.
///
/// ponytail: paste-honoring only holds against a real REPL; a bare shell ignores the markers.
pub fn bracketed_paste(text: &str, submit: bool) -> Vec<u8> {
    // A raw `ESC[201~` in the text would end the paste early: the rest reaches the prompt as keys.
    let text = text.replace('\x1b', "");
    format!("\x1b[200~{text}\x1b[201~{}", if submit { "\r" } else { "" }).into_bytes()
}

/// The quote rule (#328, #332): the first line with text, cut at the last word that fits in 60
/// characters. `…` marks any text that Laura drops: the line's tail or the lines after it. A line
/// with no space to cut at (a minified line) is cut at 60 characters; a line keeps its indent.
pub(crate) fn quote(text: &str) -> String {
    const MAX: usize = 60;
    let mut lines = text.lines().skip_while(|l| l.trim().is_empty());
    let line = lines.next().unwrap_or_default().trim_end();
    let more = lines.any(|l| !l.trim().is_empty());
    if line.chars().count() <= MAX {
        return if more {
            format!("{line}…")
        } else {
            line.into()
        };
    }
    // 61 characters: a space right after the 60th still ends a word that fits.
    let head: String = line.chars().take(MAX + 1).collect();
    let cut = head
        .rfind(char::is_whitespace)
        .map(|i| head[..i].trim_end())
        .filter(|h| !h.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| head.chars().take(MAX).collect());
    format!("{cut}…")
}

/// A say's quote: its markdown as plain text, through the quote rule, as a reply's block names it.
pub(crate) fn say_quote(md: &str) -> String {
    quote(&render::markdown_text(md))
}

/// A file's `(mtime, len)` change signature, or `None` if it can't be stat'd.
fn stat_sig(path: &str) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// An HTML file, which the web app shows as a page. A browser pane's URL isn't one.
pub(crate) fn is_page(p: &Panel) -> bool {
    !p.browser
        && Path::new(&p.path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}
