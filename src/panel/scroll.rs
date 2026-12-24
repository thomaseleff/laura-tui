//! Where a file pane's view is: the TUI's scroll offset, which follows the cursor and centers a
//! highlight or a jump once.

use super::{Panel, PanelLayout};

impl Panel {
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
        if let Some(hl) = self.take_recenter() {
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
