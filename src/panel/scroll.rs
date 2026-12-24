//! What a pane's view shows: Laura's numbered requests to scroll, which each front-end does once, and
//! the TUI's scroll offset, which follows the cursor.

use serde::Serialize;

use super::{Panel, PanelLayout, is_page};

/// Laura's last request to scroll a pane. A front-end does each `n` once, when the pane is large enough
/// to show it. An HTML page that loads, or a new view, does the last request again; a browser pane's
/// page, `page_show`'s.
#[derive(Clone, Copy, Default, PartialEq, Serialize)]
pub(crate) struct Show {
    n: u64,
    to: To,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum To {
    /// The user and the agent asked for no place yet, so the view starts at the top.
    #[default]
    Nothing,
    /// The cursor's line or element, only when a part of it is out of view.
    Cursor,
    /// The cursor moved with no request: only a page that loads shows its element.
    Load,
    /// The cursor, with the card of its thread on this 1-based line.
    Thread(usize),
    Highlight,
}

impl Panel {
    pub(crate) fn show(&self) -> Show {
        self.show
    }

    /// The request for a browser pane's page. Chrome restores the scroll of a page that loads, so the
    /// page shows the cursor's element only for a thread (#418).
    pub(super) fn page_show(&self) -> Show {
        let to = match self.show.to {
            To::Cursor | To::Load | To::Thread(_) if self.cursor_thread().is_none() => To::Nothing,
            to => to,
        };
        Show { to, ..self.show }
    }

    /// Ask the view to scroll to `to`, also when the view did the same request before (#418).
    pub(super) fn ask(&mut self, to: To) {
        self.show = Show {
            n: self.show.n + 1,
            to,
        };
    }

    /// Put the cursor on `row`. The view doesn't scroll, but a page that loads shows the cursor. `c` on
    /// the thread that `n` just found keeps `n`'s request.
    pub(crate) fn set_cursor(&mut self, row: usize) {
        if row != self.cursor || !matches!(self.show.to, To::Cursor | To::Thread(_)) {
            self.show.to = To::Load;
        }
        self.cursor = row;
    }

    /// Ask for the cursor: a jump to a line, or a followed file's last line.
    pub(super) fn show_cursor(&mut self) {
        self.ask(To::Cursor);
    }

    /// Ask for the cursor's thread, which a jump found or `r` expanded, else for the cursor.
    pub(crate) fn show_thread(&mut self) {
        let line = self.cursor_thread().map(|t| self.thread_source(t).0 + 1);
        self.ask(line.map_or(To::Cursor, To::Thread));
    }

    /// The pane header's highlight chip, or the agent's highlight in a browser pane.
    pub(crate) fn show_highlight(&mut self) {
        if self.highlight.is_some() {
            super::cursor::forget_found(self);
            self.ask(To::Highlight);
        }
    }

    /// This panel takes the place of `old` (`open --panel`): its request is newer than each of `old`'s,
    /// and a file starts at its own cursor, not at `old`'s scroll. An HTML page loads, so it starts at its top.
    pub(crate) fn replaces(&mut self, old: &Panel) {
        self.show.n += old.show.n + 1;
        if self.show.to == To::Nothing && !self.browser {
            let page = is_page(self) && !self.diff_view;
            self.show.to = if page { To::Load } else { To::Cursor };
        }
    }

    /// The pane lost its cursor's element and its highlight.
    pub(super) fn show_nothing(&mut self) {
        self.show.to = To::Nothing;
    }

    /// No request for a highlight that the pane no longer has.
    pub(super) fn forget_highlight(&mut self) {
        if self.show.to == To::Highlight {
            self.show.to = To::Load;
            // A highlight cleared before its frame centers nothing.
            self.shown.set(self.show.n);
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
        // A new request: center the span once, or top-anchor it when it's taller than the pane (margin
        // saturates to 0) so the reader starts at its top. A cursor on screen keeps the view.
        if self.shown.replace(self.show.n) != self.show.n && self.show.to != To::Nothing {
            let hl = self.show.to == To::Highlight;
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
