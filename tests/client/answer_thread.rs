use super::cursor_view::{in_view, line_in_view, lines, scroll_to};
use super::line_marks::with_file;
use super::*;

/// The middle of the element that `sel` finds.
fn middle(c: &Client, sel: &str) -> (f64, f64) {
    let at = c
        .eval(&format!(
            "(b => [b.x + Math.min(b.width / 2, 100), b.y + b.height / 2])(document.querySelector('{sel}').getBoundingClientRect())"
        ))
        .unwrap();
    (at[0].as_f64().unwrap(), at[1].as_f64().unwrap())
}

/// `c` opens the comment box on `line`; `Esc` closes it.
#[track_caller]
fn c_opens_the_box_on(r: &mut Rig, c: &Client, line: u32) {
    c.press(C);
    c.until(
        r,
        "the comment box",
        "!acts.length && document.querySelector('.draft textarea') && layout.draft",
    );
    assert_eq!(c.eval("layout.draft.line"), Ok(json!(line)));
    c.press(ESCAPE);
    c.until(r, "no box", "!acts.length && !layout.draft");
}

const CARD: &str = "#p1 .rows .card[data-th=\"100\"]";
/// The line under the pointer.
const UNDER: &str = "+document.querySelector('#p1 .rows > [data-line]:hover')?.dataset.line";

/// Pane 1 with 200 lines, a thread of the user's on L100, and the pointer on L2.
fn threads(chrome: &std::path::Path) -> Result<(Rig, Client, tempfile::TempDir)> {
    let (mut r, c, dir) = with_file(chrome, "a.txt", &lines("line"))?;
    for line in [100, 150] {
        c.eval(&format!(
            "act({{ act: 'comment', pane: 1, line: {line}, text: 'mine' }})"
        ))
        .unwrap();
    }
    c.until(
        &mut r,
        "the threads",
        "!acts.length && document.querySelectorAll('#p1 .rows .card[data-th]').length === 2",
    );
    // A new comment scrolls the pane to its card.
    scroll_to(&c, 0);
    hover_line(&mut r, &c, 2);
    Ok((r, c, dir))
}

/// `n` finds L100, and the scroll puts a line above L99 under the still pointer. Returns that line.
fn n_finds_l100(r: &mut Rig, c: &Client) -> u32 {
    c.press(N);
    c.until(
        r,
        "L100, and another line under the pointer",
        &format!(
            "!acts.length && {} && {UNDER} > 2 && {UNDER} < 99 && {UNDER}",
            line_in_view(100)
        ),
    )
    .as_u64()
    .expect("a line") as u32
}

/// #406: `c` answers the thread that `n` found until the pointer moves, then comments on the line under it.
#[test]
fn n_then_c_answers_the_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = threads(&path)?;
    // Both keystrokes before Laura's reply.
    c.press(N);
    c_opens_the_box_on(&mut r, &c, 100);
    c.press(N);
    c_opens_the_box_on(&mut r, &c, 150);
    let under = n_finds_l100(&mut r, &c);
    c_opens_the_box_on(&mut r, &c, 100);
    hover_line(&mut r, &c, under + 1);
    c_opens_the_box_on(&mut r, &c, under + 1);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The user deletes the thread that `n` found: `c` is back on the line under the pointer.
#[test]
fn c_leaves_a_deleted_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = threads(&path)?;
    n_finds_l100(&mut r, &c);
    c.press(C);
    c.until(
        &mut r,
        "the user's comment in the box",
        "!acts.length && document.querySelector('.draft textarea')?.value === 'mine'",
    );
    c.eval(
        "(t => { t.value = ''; t.dispatchEvent(new Event('input', { bubbles: true })); })\
         (document.querySelector('.draft textarea'))",
    )
    .unwrap();
    c.press(ENTER);
    c.until(
        &mut r,
        "no thread on L100",
        &format!("!acts.length && !layout.draft && !document.querySelector('{CARD}')"),
    );
    let under = c.eval(UNDER).unwrap().as_u64().expect("a line") as u32;
    assert_ne!(under, 100);
    c_opens_the_box_on(&mut r, &c, under);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `c` with the pointer on a thread's card answers that thread, not the cursor's line.
#[test]
fn c_on_a_card_answers_its_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = threads(&path)?;
    n_finds_l100(&mut r, &c);
    c.until(
        &mut r,
        "the card in view",
        &in_view(".card[data-th=\"100\"]"),
    );
    c.eval("act({ act: 'set_cursor', pane: 1, line: 101 })")
        .unwrap();
    c.until(&mut r, "the reply", "!acts.length");
    let (x, y) = middle(&c, CARD);
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the card",
        &format!("document.querySelector('{CARD}:hover')"),
    );
    c_opens_the_box_on(&mut r, &c, 100);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// With no thread to find, `n` leaves `c` on the line under the pointer.
#[test]
fn n_with_no_thread_leaves_c_on_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    hover_line(&mut r, &c, 2);
    c.press(N);
    c_opens_the_box_on(&mut r, &c, 2);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a browser pane's `c` follows the same order: the found thread, the card, then the element.
#[test]
fn c_answers_a_thread_in_a_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = tall_page(&path)?;
    r.drive(&["comment", "#end", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the thread",
        "document.getElementById('p1').threads?.length === 1",
    );
    let end = c
        .eval("document.getElementById('p1').threads[0].line")
        .unwrap()
        .as_u64()
        .expect("a line") as u32;
    // The page's right side, away from the card.
    let at = c
        .eval("(b => [b.right - 30, b.y + b.height / 2])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
        .unwrap();
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.press(N);
    c_opens_the_box_on(&mut r, &c, end);

    let card = "#p1 .card[data-th]";
    c.until(
        &mut r,
        "the card",
        &format!("document.querySelector('{card}')"),
    );
    let (cx, cy) = middle(&c, card);
    c.hover(cx, cy);
    c.until(
        &mut r,
        "the pointer on the card",
        &format!("document.querySelector('{card}:hover')"),
    );
    c_opens_the_box_on(&mut r, &c, end);

    // The move clears the thread that `n` found.
    c.press(N);
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.press(C);
    c.until(
        &mut r,
        "the comment box on the element under the pointer",
        &format!("!acts.length && layout.draft && layout.draft.line !== {end}"),
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}
