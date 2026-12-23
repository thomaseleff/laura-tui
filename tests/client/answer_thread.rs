use super::cursor_view::{P, in_view, line_in_view, lines, scroll_to};
use super::line_marks::{comment_mode, with_file, with_page};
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

    // `Ctrl+R` discards every thread, and the agent comments on another line.
    c.press(N);
    c.until(
        &mut r,
        "L150, and a line near it under the pointer",
        &format!("!acts.length && {} && {UNDER} > 100", line_in_view(150)),
    );
    c.press(CTRL_R);
    c.until(
        &mut r,
        "no threads",
        "!acts.length && !document.querySelector('#p1 .rows .card')",
    );
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the agent's thread",
        &format!("document.querySelector('{CARD}')"),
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
    // Also when the agent comments on another line before `c`.
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the agent's thread",
        &format!("!acts.length && document.querySelector('{CARD}')"),
    );
    c_opens_the_box_on(&mut r, &c, 2);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: an HTML page's `c` follows the same order: the found thread, the pin or the element under the
/// pointer, else comment mode. No click comes first.
#[test]
fn c_comments_under_the_pointer_on_a_page() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>two</p>\n<p>three</p>\n<p id=four>four</p>\n",
    )?;
    const ON: &str = "document.getElementById('p1').classList.contains('comment-mode')";
    point_at(&mut r, &c, "p + p", 3);
    c_opens_the_box_on(&mut r, &c, 3);
    let (x, y) = on_page(&mut r, &c, "p");
    c.hover(x, y);
    c.click(x, y);
    c.until(
        &mut r,
        "the click",
        "!acts.length && document.getElementById('p1').line === 2",
    );
    c_opens_the_box_on(&mut r, &c, 2);

    r.drive(&["comment", "4", "a thread", "--pane", "1"]);
    // A new pin gets its place at the page's next rendering step.
    point_at(&mut r, &c, "[data-laura-pin] > [style*=\" top:\"]", 4);
    c_opens_the_box_on(&mut r, &c, 4);

    // `n` finds the thread, until the pointer moves, also inside the same element.
    let (x, y) = on_page(&mut r, &c, "p + p");
    c.hover(x, y);
    c.until(
        &mut r,
        "L3 under the pointer",
        "document.querySelector('#p1 iframe').at === 3",
    );
    c.press(N);
    c_opens_the_box_on(&mut r, &c, 4);
    c.press(N);
    c.until(&mut r, "the thread", "!acts.length && ui.found === 1");
    c.hover(x + 2.0, y);
    c.until(&mut r, "the move", "ui.found === null");
    c_opens_the_box_on(&mut r, &c, 3);

    c.hover(2.0, 2.0);
    c.until(
        &mut r,
        "the pointer off the page",
        "document.querySelector('#p1 iframe').at === null",
    );
    // The page can miss the move out of it, or report an element again when it scrolls.
    in_page(
        &mut r,
        &c,
        "a report with no move",
        "(parent.postMessage({ laura: 'at', line: 3, moved: false }, '*'), true)",
    );
    c.until(
        &mut r,
        "the old element",
        "document.querySelector('#p1 iframe').at === 3",
    );
    c.press(C);
    c.until(&mut r, "comment mode", &format!("{ON} && !layout.draft"));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a page that opens under a pointer that doesn't move reports no move, and `c` still comments on
/// its element.
#[test]
fn c_comments_on_a_page_that_opens_under_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, dir) = with_file(&path, "a.txt", &lines("line"))?;
    hover_line(&mut r, &c, 5);
    let page = dir.path().join("page.html");
    std::fs::write(
        &page,
        "<!doctype html>\n<title>Page</title>\n<p style='height: 5000px; margin: 0'>Tall</p>\n",
    )?;
    r.drive(&["open", "--panel", "1", &page.to_string_lossy()]);
    c.until(
        &mut r,
        "the element under the pointer",
        "document.querySelector('#p1 iframe')?.at === 3",
    );
    assert_eq!(c.eval("ui.page"), Ok(json!(null)));
    c_opens_the_box_on(&mut r, &c, 3);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// The element under the pointer is in view, so `c` on it doesn't scroll the page.
#[test]
fn c_on_a_page_keeps_its_scroll() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<div style='height: 600px'></div>\n<p style='height: 5000px'>Tall</p>\n",
    )?;
    in_page(
        &mut r,
        &c,
        "a scroll",
        "(scrollTo(0, 400), scrollY === 400)",
    );
    // The element's top is in view, and its bottom isn't.
    let o = c
        .eval("(b => [b.x, b.y])(document.querySelector('#p1 iframe').getBoundingClientRect())")
        .unwrap();
    c.hover(
        o[0].as_f64().unwrap() + 30.0,
        o[1].as_f64().unwrap() + 300.0,
    );
    c.until(
        &mut r,
        "L3 under the pointer",
        "document.querySelector('#p1 iframe').at === 3",
    );
    c.press(C);
    in_page(
        &mut r,
        &c,
        "the outline",
        "document.querySelector('p[data-laura-cur]')",
    );
    assert_eq!(in_page(&mut r, &c, "the scroll", "scrollY"), 400);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a browser pane's `c` follows the same order: the found thread, the card, then the element.
#[test]
fn c_answers_a_thread_in_a_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/tall")?;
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
    // The closed comment box makes the card smaller, and the card takes its new place in the next frame.
    c.eval("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))")
        .unwrap();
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

/// #406: a browser pane reads the pointer when the user presses `c`, so the pane can open, move and
/// change size under a pointer that doesn't move.
#[test]
fn c_comments_on_a_browser_pane_that_opens_under_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    let url = c
        .eval("document.querySelector('#p1 .url').value")
        .unwrap()
        .as_str()
        .expect("a URL")
        .to_string();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.txt");
    std::fs::write(&file, lines("line"))?;
    let file = file.to_string_lossy().into_owned();
    r.drive(&["open", "--panel", "1", &file]);
    hover_line(&mut r, &c, 25);
    r.drive(&["open", "--panel", "1", &url]);
    const CANVAS: &str = "document.querySelector('#p1 .view canvas')";
    let on_canvas = format!(
        "{CANVAS}.matches(':hover') && (el => el.at && el.bitmap)(document.getElementById('p1'))"
    );
    c.until(&mut r, "the page under the pointer", &on_canvas);

    // `c` opens the comment box on the page's 200 px `row`; `Esc` closes it.
    let comments_on = |r: &mut Rig, row: &str| {
        c.press(C);
        c.until(
            r,
            "the comment box on the row under the pointer",
            &format!("!acts.length && layout.draft && document.getElementById('p1').marks?.cur?.[1] === '#{row}'"),
        );
        c.press(ESCAPE);
        c.until(r, "no box", "!acts.length && !layout.draft");
    };
    let row = || {
        let y = c
            .eval(&format!(
                "document.getElementById('p1').at.clientY - {CANVAS}.getBoundingClientRect().top"
            ))
            .unwrap();
        ["a", "b", "c", "d"][(y.as_f64().expect("the pointer's place") / 200.0) as usize]
    };
    let before = row();
    comments_on(&mut r, before);

    // The pane takes the lower half: the pointer stays, and is on another row of the page.
    r.drive(&[
        "open",
        &file,
        "--split",
        "1",
        "--dir",
        "v",
        "--side",
        "first",
        "--ratio",
        "40",
        "--no-focus",
    ]);
    c.until(
        &mut r,
        "the smaller pane, still under the pointer",
        &format!("document.querySelector('#p2 .rows > [data-row]') && {on_canvas} && {AT_COLS}"),
    );
    let after = row();
    assert_ne!(after, before);
    comments_on(&mut r, after);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a pin that Laura draws again under a still pointer keeps its thread, and `c` beside an
/// emulated page turns on comment mode, as `c` off the page does.
#[test]
fn c_reads_a_browser_panes_pin_and_its_emulated_page() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    r.drive(&["comment", "#c", "a thread", "--pane", "1"]);
    const PIN: &str = "#p1 .mk-pin";
    let line = c.until(
        &mut r,
        "the pin",
        &format!(
            "document.querySelector('{PIN}') && document.getElementById('p1').threads[0].line"
        ),
    );
    let (x, y) = middle(&c, PIN);
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the pin",
        &format!("document.querySelector('{PIN}:hover')"),
    );
    // The agent's reply draws the pin again.
    r.drive(&["comment", "#c", "a reply", "--pane", "1"]);
    c.until(
        &mut r,
        "the new pin under the pointer",
        &format!("document.querySelector('{PIN}:hover')?.textContent.endsWith('2')"),
    );
    c_opens_the_box_on(&mut r, &c, line.as_u64().expect("a line") as u32);

    let url = c.eval("document.querySelector('#p1 .url').value").unwrap();
    let mut tools = browser_rig::Tools::attach(&mut r, url.as_str().expect("a URL"));
    tools.call(
        &mut r,
        "Emulation.setDeviceMetricsOverride",
        json!({"width": 393, "height": 852, "deviceScaleFactor": 1, "mobile": true}),
    );
    // Chrome sends a frame only when the page paints.
    tools.call(
        &mut r,
        "Runtime.evaluate",
        json!({"expression": "setInterval(() => (document.body.style.background = document.body.style.background ? '' : '#fffffe'), 100)"}),
    );
    c.until(
        &mut r,
        "the emulated page",
        "document.getElementById('p1').emulated?.w === 393",
    );
    let left = c
        .eval("(b => [b.x + 20, b.y + b.height / 2])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
        .unwrap();
    c.hover(left[0].as_f64().unwrap(), left[1].as_f64().unwrap());
    c.until(
        &mut r,
        "the pointer beside the page",
        "document.getElementById('p1').at",
    );
    c.press(C);
    c.until(
        &mut r,
        "comment mode",
        "!layout.draft && document.getElementById('p1').classList.contains('comment-mode')",
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `c` on an element that shows outside its own box, such as a dialog in an empty `div` low on
/// the page, keeps the page's scroll.
#[test]
fn c_keeps_the_scroll_on_an_element_that_shows_elsewhere() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_page(
        &path,
        "<!doctype html>\n<p>two</p>\n<div style='height: 3000px'></div>\n<div id=modal></div>\n\
         <script>modal.innerHTML = '<div id=dlg style=\"position:fixed; top:200px; left:20px; width:300px; height:80px\">Dialog</div>'</script>\n",
    )?;
    point_at(&mut r, &c, "#dlg", 4);
    c_opens_the_box_on(&mut r, &c, 4);
    assert_eq!(in_page(&mut r, &c, "the scroll", "[scrollY]"), json!([0]));
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `p` moves Laura's position to the last line, so `c` doesn't answer the thread that `n` found.
#[test]
fn c_after_a_resume_comments_under_the_pointer() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let mut r = bare()?;
    r.tab.agent = true;
    let c = Client::open(&mut r, &path);
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.txt");
    std::fs::write(&file, lines("line"))?;
    r.drive(&["open", "--follow", &file.to_string_lossy()]);
    c.until(&mut r, "the last line", &line_in_view(200));
    c.focus(&mut r, 1);
    r.drive(&["comment", "100", "a thread", "--pane", "1"]);
    let paused = "layout.panes.find(p => p.id === 1).paused";
    c.press(P);
    c.until(&mut r, "paused", &format!("!acts.length && {paused}"));
    scroll_to(&c, 0);
    hover_line(&mut r, &c, 2);
    n_finds_l100(&mut r, &c);
    c.press(P);
    c.until(
        &mut r,
        "the last line, and a line near it under the pointer",
        &format!(
            "!acts.length && !{paused} && {} && {UNDER} > 100",
            line_in_view(200)
        ),
    );
    let under = c.eval(UNDER).unwrap().as_u64().expect("a line") as u32;
    assert_ne!(under, 200);
    c_opens_the_box_on(&mut r, &c, under);

    // `p` that pauses leaves the position on the thread, and the pane header's button resumes too.
    back_to_l2(&mut r, &c);
    n_finds_l100(&mut r, &c);
    c.press(P);
    c.until(&mut r, "paused", &format!("!acts.length && {paused}"));
    c_opens_the_box_on(&mut r, &c, 100);
    c.eval("document.querySelector('#p1 .head [data-act=toggle_pause]').click()")
        .unwrap();
    c.until(
        &mut r,
        "the last line",
        &format!("!acts.length && !{paused} && {}", line_in_view(200)),
    );
    c_opens_the_box_under_the_pointer(&mut r, &c, "Resume");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// `n` shows the card that comment mode hid, also when Laura's position is on it already.
#[test]
fn n_shows_the_card_that_comment_mode_hid() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let shows = |r: &mut Rig, c: &Client, sel: &str| {
        r.drive(&["comment", sel, "a thread", "--pane", "1"]);
        c.press(N);
        let card = "document.querySelector('#p1 .card[data-th]:not(.shut)')";
        c.until(r, "the card", card);
        comment_mode(r, c);
        c.press(ESCAPE);
        c.until(r, "no card", &format!("!acts.length && !{card}"));
        c.press(N);
        c.until(r, "the card again", card);
        assert_eq!(c.errors(), json!([]));
    };
    let (mut r, c, _dir) = with_page(&path, "<!doctype html>\n<p>two</p>\n<p>three</p>\n")?;
    shows(&mut r, &c, "3");
    drop((r, c));
    let (mut r, c) = with_url(&path, "/rows")?;
    shows(&mut r, &c, "#b");
    Ok(())
}

/// Laura's position on L2, with the pointer on that line at the top of the pane.
#[track_caller]
fn back_to_l2(r: &mut Rig, c: &Client) {
    c.eval("act({ act: 'set_cursor', pane: 1, line: 2 })")
        .unwrap();
    c.until(r, "the cursor", "!acts.length");
    scroll_to(c, 0);
    hover_line(r, c, 2);
}

/// `c` opens the comment box on the line under the pointer, which no step moved.
#[track_caller]
fn c_opens_the_box_under_the_pointer(r: &mut Rig, c: &Client, what: &str) {
    let under = c.eval(UNDER).unwrap().as_u64().expect(what) as u32;
    assert!(![2, 100].contains(&under), "{what}: L{under}");
    c_opens_the_box_on(r, c, under);
}

/// #406: `c` leaves the thread that `n` found when the thread goes or Laura's position moves, whatever
/// did it and with no move of the pointer. A keystroke that changes neither keeps the thread.
#[test]
fn c_follows_lauras_position_after_n() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = threads(&path)?;
    n_finds_l100(&mut r, &c);
    c.press(P); // this pane can't pause
    c_opens_the_box_on(&mut r, &c, 100);

    back_to_l2(&mut r, &c);
    n_finds_l100(&mut r, &c);
    r.drive(&["highlight", "130", "--pane", "1"]);
    c.until(&mut r, "the highlight", &line_in_view(130));
    c_opens_the_box_under_the_pointer(&mut r, &c, "the agent's highlight");

    // The History's row of the agent's comment, clicked from the keyboard.
    r.drive(&["comment", "180", "a thread", "--pane", "1"]);
    const ROW: &str = "[...document.querySelectorAll('#p0 .te.hr[data-i]')].at(-1)";
    c.until(
        &mut r,
        "the History row",
        &format!("{ROW}?.textContent.includes('180')"),
    );
    back_to_l2(&mut r, &c);
    n_finds_l100(&mut r, &c);
    c.eval(&format!("{ROW}.click()")).unwrap();
    c.until(
        &mut r,
        "L180",
        &format!("!acts.length && {}", line_in_view(180)),
    );
    c_opens_the_box_under_the_pointer(&mut r, &c, "a History row");

    back_to_l2(&mut r, &c);
    n_finds_l100(&mut r, &c);
    c.eval(&format!(
        "document.querySelector('{CARD} [data-act=delete]').click()"
    ))
    .unwrap();
    c.until(
        &mut r,
        "no thread on L100",
        &format!("!acts.length && !document.querySelector('{CARD}')"),
    );
    c_opens_the_box_under_the_pointer(&mut r, &c, "Delete");

    // A new thread on the line of a discarded one is not the thread that `n` found.
    back_to_l2(&mut r, &c);
    c.press(N);
    c.until(
        &mut r,
        "L150",
        &format!("!acts.length && {} && {UNDER} > 100", line_in_view(150)),
    );
    c.eval("document.querySelector('#p1 .head [data-act=refresh]').click()")
        .unwrap();
    c.until(
        &mut r,
        "no threads",
        "!acts.length && !document.querySelector('#p1 .rows .card')",
    );
    r.drive(&["comment", "150", "a thread", "--pane", "1"]);
    c.until(
        &mut r,
        "the new thread",
        "document.querySelector('#p1 .rows .card[data-th=\"150\"]')",
    );
    c_opens_the_box_under_the_pointer(&mut r, &c, "Refresh");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: Laura decides what `c` comments on, so a frame that the web app didn't get yet changes nothing.
#[test]
fn c_needs_no_new_frame() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    const NO_THREADS: &str = "document.getElementById('p1').threads = []";
    let (mut r, c, _dir) = threads(&path)?;
    c.eval(NO_THREADS).unwrap();
    c.press(N);
    c_opens_the_box_on(&mut r, &c, 100);
    for old in [
        "layout.agent = false",
        "layout.panes.find(p => p.id === 1).diff = true",
    ] {
        back_to_l2(&mut r, &c);
        hover_line(&mut r, &c, 5);
        c.eval(old).unwrap();
        c_opens_the_box_on(&mut r, &c, 5);
    }
    assert_eq!(c.errors(), json!([]));
    drop((r, c));

    let (mut r, c) = with_url(&path, "/tall")?;
    r.drive(&["comment", "#end", "a thread", "--pane", "1"]);
    let line = c.until(
        &mut r,
        "the thread",
        "document.getElementById('p1').threads?.[0]?.line",
    );
    let (x, y) = middle(&c, "#p1 .view canvas");
    c.hover(x, y);
    c.until(
        &mut r,
        "the pointer on the page",
        "document.getElementById('p1').at",
    );
    c.eval(NO_THREADS).unwrap();
    c.press(N);
    c_opens_the_box_on(&mut r, &c, line.as_u64().expect("a line") as u32);
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: `n` that finds no thread leaves nothing for `c` to answer, also when Laura's position is on a
/// thread that the user starts later.
#[test]
fn n_that_finds_nothing_marks_no_later_thread() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c, _dir) = with_file(&path, "a.txt", &lines("line"))?;
    const ON: &str = "document.getElementById('p1').classList.contains('comment-mode')";
    c.hover(2.0, 2.0);
    c.press(N);
    c.press(C);
    c.until(&mut r, "comment mode", &format!("{ON} && !layout.draft"));
    c.press(ESCAPE);
    c.until(&mut r, "comment mode off", &format!("!{ON}"));

    hover_line(&mut r, &c, 2);
    c.press(N);
    c.press(C);
    c.until(
        &mut r,
        "the comment box",
        "!acts.length && layout.draft?.line === 2 && document.activeElement?.matches('textarea')",
    );
    c.type_text("mine");
    c.press(ENTER);
    c.until(
        &mut r,
        "the thread",
        "!acts.length && !layout.draft && document.querySelector('#p1 .card[data-th=\"2\"]')",
    );
    scroll_to(&c, 1500);
    c.until(
        &mut r,
        "another line under the pointer",
        &format!("{UNDER} > 2 && {UNDER} !== 100"),
    );
    c_opens_the_box_under_the_pointer(&mut r, &c, "a scroll");
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a browser pane that is too small to show its page takes no `c`, as a file pane.
#[test]
fn c_does_nothing_in_a_small_browser_pane() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    let (mut r, c) = with_url(&path, "/rows")?;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "a\n")?;
    let file = file.to_string_lossy();
    r.drive(&[
        "open",
        &file,
        "--split",
        "1",
        "--dir",
        "v",
        "--ratio",
        "88",
        "--no-focus",
    ]);
    c.until(
        &mut r,
        "a small pane",
        "document.querySelector('#p1 .narrow').offsetHeight > 0 && layout.focus === 1",
    );
    c.hover(2.0, 2.0);
    c.press(C);
    // Laura takes the keystrokes in order, so `c` is done when the help shows.
    c.eval("act({ act: 'overlay', overlay: 'help' })").unwrap();
    c.until(
        &mut r,
        "the help",
        "!acts.length && layout.modes.includes('help')",
    );
    assert_eq!(
        c.eval("[ui.commentMode, layout.draft ?? null]"),
        Ok(json!([null, null]))
    );
    assert_eq!(c.errors(), json!([]));
    Ok(())
}

/// #406: a reply shows its thread's card, which comment mode hid, and the card stays after `Enter`.
#[test]
fn a_reply_shows_the_card_that_comment_mode_hid() -> Result<()> {
    let Some((path, _one)) = chrome() else {
        return Ok(());
    };
    // `point` puts the pointer on the thread's element, beside its card.
    let replies = |r: &mut Rig, c: &Client, sel: &str, point: &dyn Fn(&mut Rig, &Client)| {
        r.drive(&["comment", sel, "a thread", "--pane", "1"]);
        c.press(N);
        let card = "document.querySelector('#p1 .card[data-th]:not(.shut)')";
        c.until(r, "the card", card);
        comment_mode(r, c);
        c.press(ESCAPE);
        c.until(r, "no card", &format!("!acts.length && !{card}"));
        point(r, c);
        c.press(C);
        c.until(
            r,
            "the reply box below the agent's comment",
            &format!(
                "!acts.length && {card}?.textContent.includes('a thread') \
                 && document.activeElement?.matches('#p1 .card[data-th] textarea')"
            ),
        );
        c.type_text("mine");
        c.press(ENTER);
        c.until(
            r,
            "the card with both comments",
            &format!(
                "!acts.length && !layout.draft && {card}?.querySelectorAll('.cm').length === 2"
            ),
        );
        assert_eq!(c.errors(), json!([]));
    };
    let (mut r, c, _dir) = with_page(&path, "<!doctype html>\n<p>two</p>\n<p>three</p>\n")?;
    replies(&mut r, &c, "3", &|r, c| point_at(r, c, "p + p", 3));
    drop((r, c));
    let (mut r, c) = with_url(&path, "/rows")?;
    replies(&mut r, &c, "#b", &|r, c| {
        let at = c
            .eval("(b => [b.right - 60, b.y + 300])(document.querySelector('#p1 .view canvas').getBoundingClientRect())")
            .unwrap();
        c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        c.until(
            r,
            "the pointer on the page",
            "document.getElementById('p1').at",
        );
    });
    Ok(())
}
