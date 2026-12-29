//! The web app's file pane cursor in rendered markdown: the block, stop or thread card that it is
//! on, and where `c` comments: the thread that a jump found, or the line of a new comment. The
//! TUI's cursor is `Panel::move_cursor` in `panel`.

use super::{ChangeKind, Panel};
use crate::render::Block;

/// Whether the web app shows rendered line `row` of a markdown file: a block's line, or a line between
/// blocks with a thread or with changed text, such as a reference definition, which keeps its tint.
/// The blocks' own padding spaces the other lines.
pub(crate) fn has_unit(p: &Panel, row: usize) -> bool {
    p.block_at(row).is_some() || p.threads.iter().any(|t| t.line == row) || changed_text(p, row)
}

/// Whether the first source line of `row` has text and is added or modified.
fn changed_text(p: &Panel, row: usize) -> bool {
    p.source.get(row).is_some_and(|&(line, _)| {
        matches!(
            p.changes.get(line),
            Some(Some(ChangeKind::Added | ChangeKind::Modified))
        ) && p
            .source_lines
            .get(line)
            .is_some_and(|s| !s.trim().is_empty())
    })
}

/// The markdown block holding the cursor; `None` in diff view or on a line between blocks that has a
/// unit. The cursor on a line that has no unit belongs to the next block, else to the last one.
pub(crate) fn cursor_block(p: &Panel) -> Option<&Block> {
    if p.diff_view {
        return None;
    }
    let b = p.block_from(p.cursor).or(p.blocks().last())?;
    (b.rows.contains(&p.cursor) || !has_unit(p, p.cursor)).then_some(b)
}

/// Whether the cursor is on one of block `b`'s [`Block::stops`].
pub(crate) fn on_stop(p: &Panel, b: &Block) -> bool {
    b.stops().iter().any(|&(row, _)| row == p.cursor)
}

/// Whether the cursor shows on an open thread's card below block `b`, not on the block.
pub(crate) fn on_card(p: &Panel, b: &Block) -> bool {
    p.cursor != b.rows.start && !on_stop(p, b) && p.cursor_thread().is_some_and(|t| !t.collapsed)
}

/// The 1-based line of the open thread whose card holds the cursor. A pane without blocks shows
/// the cursor on the card of its line's open thread.
pub(crate) fn card_line(p: &Panel) -> Option<usize> {
    p.cursor_thread()
        .filter(|t| !t.collapsed && cursor_block(p).is_none_or(|b| on_card(p, b)))
        .map(|t| p.thread_source(t).0 + 1)
}

/// Mark the thread at the cursor as the one that `n`, `N` or a click in the thread list found.
pub(crate) fn found_thread(p: &mut Panel) {
    let row = p.canonical_row(p.cursor);
    for t in &mut p.threads {
        t.found = t.line == row;
    }
}

/// The agent moved the view: `c` leaves the thread that the user's last jump found.
pub(super) fn forget_found(p: &mut Panel) {
    for t in &mut p.threads {
        t.found = false;
    }
}

/// The cursor is still on the thread that the user's last jump found, and the page has its element.
pub(crate) fn on_found_thread(p: &Panel) -> bool {
    p.cursor_thread()
        .is_some_and(|t| t.found && !p.lost(t.line))
}

/// A new comment joins the thread at the cursor, also a collapsed one. Else it goes on the block's
/// first line; on a stop, on that line.
pub(crate) fn snap_to_block(p: &mut Panel) {
    if p.cursor_thread().is_none()
        && let Some(start) = cursor_block(p)
            .filter(|b| !on_stop(p, b))
            .map(|b| b.rows.start)
    {
        p.set_cursor(start);
    }
}
