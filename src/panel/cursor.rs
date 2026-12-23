//! The web app's file pane cursor in rendered markdown: the block, stop or thread card that holds it.
//! The TUI's cursor is `Panel::move_cursor` in `panel`.

use super::Panel;
use crate::render::Block;

/// The markdown block holding the cursor; `None` in diff view or between blocks.
fn cursor_block(p: &Panel) -> Option<&Block> {
    if p.diff_view {
        return None;
    }
    p.blocks().iter().find(|b| b.rows.contains(&p.cursor))
}

/// Whether the cursor is on one of block `b`'s [`Block::stops`].
fn on_stop(p: &Panel, b: &Block) -> bool {
    b.stops().iter().any(|&(row, _)| row == p.cursor)
}

/// The 1-based line of the cursor's thread when the cursor shows on the thread's card, open or
/// collapsed, not on the block above the card. A pane without blocks shows the cursor on the card.
pub(crate) fn card_line(p: &Panel) -> Option<usize> {
    let on_block = cursor_block(p).is_some_and(|b| p.cursor == b.rows.start || on_stop(p, b));
    p.cursor_thread()
        .filter(|_| !on_block)
        .map(|t| p.thread_source(t).0 + 1)
}

/// A new comment goes on the block's first line; on a stop, on that line; with a thread at the cursor,
/// in that thread.
pub(crate) fn snap_to_block(p: &mut Panel) {
    if p.cursor_thread().is_none()
        && let Some(start) = cursor_block(p)
            .filter(|b| !on_stop(p, b))
            .map(|b| b.rows.start)
    {
        p.cursor = start;
    }
}
