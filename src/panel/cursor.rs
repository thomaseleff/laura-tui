//! The web app's file pane cursor: `↑`/`↓` by rendered markdown block, stop and thread card, and
//! the block's threads that `r` collapses or expands, and where `c` comments: the thread that a jump
//! found, or the line of a new comment. The TUI's cursor is `Panel::move_cursor` in `panel`.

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

/// `↑`/`↓` in rendered markdown: one block, stop, card or line between blocks per keystroke. False in
/// diff view or for a file without blocks, so `Tab::act` moves the cursor.
pub(crate) fn step(p: &mut Panel, delta: isize) -> bool {
    if p.diff_view || p.blocks().is_empty() {
        return false;
    }
    let before = p.cursor;
    if let Some(b) = cursor_block(p) {
        let rows = b.rows.clone();
        let stops: Vec<usize> = b.stops().iter().map(|&(row, _)| row).collect();
        if on_card(p, b) {
            if delta < 0 {
                p.set_cursor(rows.start);
                return true;
            }
        } else {
            let at = if stops.contains(&p.cursor) {
                p.cursor
            } else {
                rows.start
            };
            let next = if delta > 0 {
                stops.iter().copied().find(|&r| r > at)
            } else {
                let start = (at > rows.start).then_some(rows.start);
                stops.iter().copied().rfind(|&r| r < at).or(start)
            };
            if let Some(r) = next {
                p.set_cursor(r);
                return true;
            }
        }
        p.set_cursor(if delta > 0 { rows.end - 1 } else { rows.start });
    }
    loop {
        let at = p.cursor;
        p.move_cursor(delta);
        // At either end of the file, the cursor keeps its row.
        if p.cursor == at {
            p.set_cursor(before);
            return true;
        }
        if has_unit(p, p.cursor) {
            break;
        }
    }
    // A move into a block goes to its first row, or `↑` to its last stop.
    if let Some(b) = cursor_block(p) {
        p.set_cursor(if delta < 0 {
            b.stops().last().map_or(b.rows.start, |&(row, _)| row)
        } else {
            b.rows.start
        });
    }
    true
}

/// Collapse the cursor block's threads if any is open, else expand them. False off a block, on a
/// thread off the block's first row, or with no threads in the block.
pub(crate) fn toggle_block_threads(p: &mut Panel) -> bool {
    let Some(b) = cursor_block(p) else {
        return false;
    };
    if (p.cursor != b.rows.start || on_stop(p, b)) && p.cursor_thread().is_some() {
        return false;
    }
    let b = b.rows.clone();
    let Some(open) = p
        .threads
        .iter()
        .filter(|t| b.contains(&t.line))
        .map(|t| !t.collapsed)
        .max()
    else {
        return false;
    };
    for t in p.threads.iter_mut().filter(|t| b.contains(&t.line)) {
        t.collapsed = open;
    }
    if !open {
        p.show_cursor();
    }
    true
}
