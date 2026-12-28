//! One set of steps on each kind of pane that shows a page or a file, so the kinds can't differ (#418,
//! #406). A step that needs one kind's own code is a finding: only [`Each`] knows the kinds.

use super::browser_rig::{Tools, open, rig, route, serve};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Html,
    Browser,
    /// The page's source as a text file's lines: the line with `id=<id>` is the element.
    File,
}

/// A file pane's rows as a page, for [`Each::eval`]: the line with `id=<id>` is the element, in the rows'
/// px, and the rows' scroll is the page's.
const ROWS_AS_PAGE: &str = r#"(() => {
  const rows = document.querySelector('#p1 .rows'), dataset = (window.rowsDataset ??= {});
  const line = id => [...rows.querySelectorAll(':scope > [data-line]')].find(u => RegExp(`id=${id}[ >]`).test(u.textContent));
  const element = t => t && {
    getBoundingClientRect() {
      const b = t.getBoundingClientRect(), o = rows.getBoundingClientRect();
      return new DOMRect(b.x - o.x, b.y - o.y, b.width, b.height);
    },
    getAnimations: () => t.getAnimations(),
  };
  return {
    document: { getElementById: id => element(line(id)), readyState: rows.querySelector('[data-line]') ? 'complete' : 'loading', documentElement: { dataset } },
    location: { href: 'file' },
    scrollTo: (x, y) => (rows.scrollTop = y),
    get scrollY() { return Math.round(rows.scrollTop) },
    get innerHeight() { return rows.clientHeight },
  };
})()"#;

/// The page `html` as a text file: a tall element takes one line for each 16px of its height, so the
/// element below it is at least as far down in the file as on the page.
fn as_lines(html: &str) -> String {
    let mut out = String::new();
    for l in html.lines() {
        out += l;
        out += "\n";
        let tall = l
            .split("height:")
            .nth(1)
            .and_then(|h| h.split("px").next()?.parse::<usize>().ok());
        if let Some(h) = tall.filter(|&h| h >= 1000) {
            out += &"·\n".repeat(h / 16);
        }
    }
    out
}

/// The page replaces its element `#end` with a copy.
const NEW_END: &str = "(el => el.replaceWith(el.cloneNode(true)))(document.getElementById('end'))";

/// Pane 1 with a page of one kind, focused, after `laura ready`.
struct Each {
    kind: Kind,
    /// The pane whose page `eval` reads.
    pane: u32,
    r: Rig,
    c: Client,
    dir: tempfile::TempDir,
    /// Reads a browser pane's page.
    tools: Option<Tools>,
}

/// Run `steps` on each kind, with `tests/common/browser.rs`'s page `path` in pane 1.
fn each(path: &'static str, steps: impl Fn(&mut Each) -> Result<()>) -> Result<()> {
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    for kind in [Kind::Html, Kind::Browser] {
        run(kind, &chrome, path, route(path).2, &steps)?;
    }
    Ok(())
}

/// `each`, and then on the page's source in a file pane.
fn every(path: &'static str, steps: impl Fn(&mut Each) -> Result<()>) -> Result<()> {
    each(path, &steps)?;
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    run(Kind::File, &chrome, path, route(path).2, &steps)
}

/// Run `steps` on the HTML page `html` alone, for what only a file's page has.
fn with_html(html: &str, steps: impl Fn(&mut Each) -> Result<()>) -> Result<()> {
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    run(Kind::Html, &chrome, "", html, steps)
}

fn run(
    kind: Kind,
    chrome: &std::path::Path,
    path: &str,
    html: &str,
    steps: impl Fn(&mut Each) -> Result<()>,
) -> Result<()> {
    eprintln!("{kind:?}");
    let (mut r, _) = rig(chrome.to_path_buf())?;
    r.tab.agent = true;
    let c = Client::open(&mut r, chrome);
    let mut e = Each {
        kind,
        pane: 1,
        r,
        c,
        dir: tempfile::tempdir()?,
        tools: None,
    };
    let target = e.target(path, html)?;
    assert_eq!(open(&mut e.r, &target), 1);
    e.loaded();
    e.c.focus(&mut e.r, 1);
    steps(&mut e)?;
    assert_eq!(e.c.errors(), json!([]));
    Ok(())
}

impl Each {
    /// The page's file: an HTML file, or its source as text.
    fn file(&self) -> std::path::PathBuf {
        let name = if self.kind == Kind::File {
            "page.txt"
        } else {
            "page.html"
        };
        self.dir.path().join(name)
    }

    /// What `laura open` takes for the page `path` with the body `html`: a file, or its URL.
    fn target(&self, path: &str, html: &str) -> Result<String> {
        Ok(match self.kind {
            Kind::Html => {
                std::fs::write(self.file(), format!("<!doctype html>\n{html}\n"))?;
                self.file().to_string_lossy().into_owned()
            }
            Kind::File => {
                std::fs::write(self.file(), as_lines(html))?;
                self.file().to_string_lossy().into_owned()
            }
            Kind::Browser => format!("{}{path}", serve()),
        })
    }

    /// What `laura comment` and `laura highlight` take for the element `id`: its line, or its selector.
    fn on(&self, id: &str) -> String {
        match self.kind {
            Kind::Html | Kind::File => {
                let text = std::fs::read_to_string(self.file()).unwrap();
                let at = text.lines().position(|l| {
                    l.contains(&format!("id={id} ")) || l.contains(&format!("id={id}>"))
                });
                (at.expect("the element's line") + 1).to_string()
            }
            Kind::Browser => format!("#{id}"),
        }
    }

    /// `js`'s value in the page of pane 1, or the error while the page loads.
    fn eval(&mut self, js: &str) -> Result<Value, String> {
        self.r.pump();
        if self.kind == Kind::File {
            return self.c.eval(&format!("with ({ROWS_AS_PAGE}) {{ {js} }}"));
        }
        if self.kind == Kind::Html {
            let frame = format!("document.querySelector('#p{} iframe')?.src", self.pane);
            let src = self.c.eval(&frame)?;
            let src = src.as_str().ok_or("no frame")?;
            return self.c.eval_in_frame(src, js);
        }
        if self.tools.is_none() {
            let url = self.c.eval("document.querySelector('#p1 .url').value")?;
            self.tools = Some(Tools::attach(&mut self.r, url.as_str().ok_or("no URL")?));
        }
        let tools = self.tools.as_mut().expect("attached above");
        tools.eval(&mut self.r, js)
    }

    /// Pump until `js` is truthy in the page.
    #[track_caller]
    fn page(&mut self, what: &str, js: &str) {
        let t0 = std::time::Instant::now();
        loop {
            let v = self.eval(js);
            if v == Ok(json!(true)) {
                return;
            }
            assert!(
                t0.elapsed() < common::DEADLINE,
                "{:?}: {what}: {js} is {v:?}",
                self.kind
            );
        }
    }

    #[track_caller]
    fn loaded(&mut self) {
        self.c.until(
            &mut self.r,
            "the pane at the page's size",
            &format!("document.getElementById('p1') && {AT_COLS}"),
        );
        self.page(
            "the page",
            "location.href !== 'about:blank' && document.readyState === 'complete' && !document.documentElement.dataset.old",
        );
    }

    /// The page loads again, as after a change on disk or `location.reload()`.
    #[track_caller]
    fn reload(&mut self) {
        self.page(
            "the old page",
            "!!(document.documentElement.dataset.old = 1)",
        );
        match self.kind {
            Kind::Html => {
                let file = self.dir.path().join("page.html");
                let text = std::fs::read_to_string(&file).unwrap();
                std::fs::write(&file, text + "<!-- -->\n").unwrap();
            }
            // The rows have no document to load: the new last line tells the reload.
            Kind::File => {
                let text = std::fs::read_to_string(self.file()).unwrap() + "<!-- -->\n";
                std::fs::write(self.file(), &text).unwrap();
                let last = format!(
                    "document.querySelector('#p1 .rows > [data-line=\"{}\"]') && delete window.rowsDataset.old",
                    text.lines().count()
                );
                self.c.until(&mut self.r, "the reload", &last);
            }
            Kind::Browser => {
                self.page("the reload", "!setTimeout(() => location.reload()) || true")
            }
        }
        self.loaded();
    }

    #[track_caller]
    fn scroll(&mut self, top: u32) {
        self.page(
            "a scroll",
            &format!("scrollTo(0, {top}), scrollY === {top}"),
        );
    }

    #[track_caller]
    fn in_view(&mut self, what: &str, id: &str) {
        self.page(
            what,
            &format!(
                "(b => b.top >= 0 && b.bottom <= innerHeight)(document.getElementById('{id}').getBoundingClientRect())"
            ),
        );
    }

    /// The page still has its scroll at `top` after it took Laura's last state, which has `n` threads.
    #[track_caller]
    fn stays(&mut self, what: &str, top: u32, n: usize) {
        self.threads(n);
        // The page shows a request a frame after it takes the state.
        let y = self
            .eval("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => r(scrollY)))))")
            .expect("the scroll");
        let y = y.as_f64().expect("a number") as u32;
        assert_eq!(y, top, "{:?}: {what}", self.kind);
    }

    /// The page shows `n` threads' pins, or a file its `n` threads.
    #[track_caller]
    fn threads(&mut self, n: usize) {
        let shown = match self.kind {
            Kind::File => "document.querySelectorAll('#p1 .rows .card[data-th]').length",
            _ => "(document.getElementById('p1').marks?.th.length ?? 0)",
        };
        self.c
            .until(&mut self.r, "the pins", &format!("{shown} === {n}"));
    }

    /// The tag of the outline names the element `id`: a page's selector, or a file's line.
    #[track_caller]
    fn tagged(&mut self, what: &str, id: &str) {
        let tag = "document.querySelector('#p1 .mk-tag')?.textContent";
        let js = match self.kind {
            Kind::File => format!("{tag} === 'L{}'", self.on(id)),
            _ => format!("RegExp('#{id}>?$').test({tag})"),
        };
        self.c.until(&mut self.r, what, &js);
    }

    /// The web app shows what the pane holds: the page's boxes, or a file's lines.
    fn drawn(&self) -> &'static str {
        match self.kind {
            Kind::File => "!!document.querySelector('#p1 .rows [data-line]')",
            _ => "!!document.getElementById('p1').marks",
        }
    }

    /// The selector of the element `id` in the web app: a file's row.
    fn row(&self, id: &str) -> String {
        format!("#p1 .rows > [data-line=\"{}\"]", self.on(id))
    }

    fn comment(&mut self, id: &str) {
        let on = self.on(id);
        self.r.drive(&["comment", &on, "a thread", "--pane", "1"]);
    }

    /// The page outlines `id` alone as the cursor's element (`cur`) or the one under the pointer (`hov`),
    /// or nothing.
    #[track_caller]
    fn outlined(&mut self, what: &str, cls: &str, id: Option<&str>) {
        if self.kind == Kind::Html {
            let want = id.map_or("null".into(), |id| {
                format!("document.getElementById('{id}')")
            });
            return self.page(
                what,
                &format!("document.querySelector('[data-laura-{cls}]') === {want}"),
            );
        }
        let Some(id) = id else {
            let none = format!("!document.querySelector('#p1 .mk.{cls}')");
            self.c.until(&mut self.r, what, &none);
            return;
        };
        if self.kind == Kind::File {
            let has = format!(
                "(m => m && Math.abs(m.getBoundingClientRect().top - document.querySelector('{}').getBoundingClientRect().top) < 12)(document.querySelector('#p1 .mk.{cls}'))",
                self.row(id)
            );
            self.c.until(&mut self.r, what, &has);
            return;
        }
        let top = self
            .eval(&format!(
                "document.getElementById('{id}').getBoundingClientRect().top"
            ))
            .unwrap();
        let has = format!(
            "Math.abs(parseFloat(document.querySelector('#p1 .mk.{cls}')?.style.top) - {top}) < 1"
        );
        self.c.until(&mut self.r, what, &has);
    }

    /// The user clicks the row of the thread `i` in the thread list.
    fn click_in_the_list(&mut self, i: usize) {
        self.c
            .eval(&format!(
                "document.querySelector('#p1 .head .threads').click(); \
                 document.querySelectorAll('#p1 .trow')[{i}].click()"
            ))
            .unwrap();
    }

    /// The top left of the element `id`, in the window.
    #[track_caller]
    fn at(&mut self, id: &str) -> (f64, f64) {
        let n = |v: &Value, i: usize| v[i].as_f64().expect("a point");
        if self.kind == Kind::File {
            let js = format!(
                "(b => [b.x, b.y])(document.querySelector('{}').getBoundingClientRect())",
                self.row(id)
            );
            let at = self.c.eval(&js).unwrap();
            return (n(&at, 0), n(&at, 1));
        }
        let at = self
            .eval(&format!(
                "(b => [b.x, b.y])(document.getElementById('{id}').getBoundingClientRect())"
            ))
            .unwrap();
        let o = self
            .c
            .eval("(b => [b.x, b.y])([...document.querySelectorAll('#p1 iframe, #p1 canvas')].find(el => el.offsetWidth).getBoundingClientRect())")
            .unwrap();
        (n(&o, 0) + n(&at, 0), n(&o, 1) + n(&at, 1))
    }

    /// The user points at the element `id`, near its top left, and the page reports the element.
    #[track_caller]
    fn point(&mut self, id: &str) {
        let (x, y) = self.at(id);
        self.c.hover(x + 5.0, y + 5.0);
        self.pointed(id);
    }

    #[track_caller]
    fn pointed(&mut self, id: &str) {
        let js = match self.kind {
            Kind::File => format!(
                "[...document.querySelectorAll('#p1 .rows [data-line]:hover')].at(-1)?.dataset.line === '{}'",
                self.on(id)
            ),
            _ => format!("RegExp('#{id}>?$').test(document.getElementById('p1').marks?.hov?.[1])"),
        };
        self.c
            .until(&mut self.r, "the element under the pointer", &js);
    }

    /// The element `id` is under a pointer that doesn't move. An HTML page reports it; the web app reads
    /// it for a browser pane.
    #[track_caller]
    fn under_the_pointer(&mut self, id: &str) {
        if self.kind != Kind::Browser {
            return self.pointed(id);
        }
        let (x, y) = self.at(id);
        let on = format!("document.elementFromPoint({x} + 5, {y} + 5)?.matches('#p1 canvas')");
        self.c.until(&mut self.r, "the page under the pointer", &on);
    }

    /// The user points at the page's blank space.
    #[track_caller]
    fn point_at_nothing(&mut self) {
        let (x, y) = self.at("a");
        self.c.hover(x - 30.0, y + 5.0);
        self.off_the_elements();
    }

    #[track_caller]
    fn off_the_elements(&mut self) {
        let js = match self.kind {
            Kind::File => "!document.querySelector('#p1 .rows [data-line]:hover')",
            _ => "document.getElementById('p1').marks?.hov === null",
        };
        self.c
            .until(&mut self.r, "no element under the pointer", js);
    }

    /// `c` opens the comment's box on the element `id`; `Esc` closes it.
    #[track_caller]
    fn c_comments_on(&mut self, what: &str, id: &str) {
        self.c.press(C);
        self.box_on(what, id);
        self.no_box();
    }

    #[track_caller]
    fn box_on(&mut self, what: &str, id: &str) {
        let on = match self.kind {
            Kind::Html | Kind::File => format!("layout.draft?.line === {}", self.on(id)),
            Kind::Browser => format!("layout.draft?.anchor?.[0] === '#{id}'"),
        };
        self.c.until(
            &mut self.r,
            what,
            &format!("{on} && !acts.length && document.activeElement.matches('textarea')"),
        );
    }

    #[track_caller]
    fn no_box(&mut self) {
        self.c.press(ESCAPE);
        self.c
            .until(&mut self.r, "no box", "!layout.draft && !acts.length");
    }

    #[track_caller]
    fn comment_mode(&mut self, what: &str, on: bool) {
        self.c.until(
            &mut self.r,
            what,
            &format!("!acts.length && !layout.draft && document.getElementById('p1').classList.contains('comment-mode') === {on}"),
        );
    }

    /// The user clicks the comment-mode button, or **Done**.
    fn click_comment_mode(&mut self) {
        self.c
            .eval("document.querySelector('#p1 [data-act=cm]').click()")
            .unwrap();
    }

    /// The agent's thread on the element `id`, which `n` finds while the pointer stays.
    #[track_caller]
    fn n_finds(&mut self, id: &str) {
        self.c.press(N);
        self.c.until(
            &mut self.r,
            "`n`",
            "!acts.length && !!document.querySelector('#p1 .card.on')",
        );
        self.outlined("`n`", "cur", Some(id));
    }

    /// The user puts the cursor on the element `id`.
    #[track_caller]
    fn put_cursor(&mut self, id: &str) {
        self.point(id);
        self.c_comments_on("the cursor", id);
    }
}

/// #418: a click in the thread list shows the thread, also when the cursor is on the thread already. So
/// does `n` with one thread.
#[test]
fn the_thread_list_shows_the_thread_again() -> Result<()> {
    every("/far", |e| {
        e.comment("end");
        e.threads(1);
        e.stays("the agent's comment", 0, 1);
        e.c.press(N);
        e.in_view("`n`", "end");
        for top in [0, 4500] {
            e.scroll(top);
            e.click_in_the_list(0);
            e.in_view("the thread list", "end");
        }
        // The pointer has not moved since the click.
        e.c_comments_on("`c` after the thread list", "end");
        e.scroll(0);
        e.c.press(N);
        e.in_view("`n` again", "end");
        e.scroll(0);
        e.comment("top");
        e.stays("another comment of the agent's", 0, 2);
        Ok(())
    })
}

/// #243, #270: `F12` goes to the shell and back, and the page keeps its scroll.
#[test]
fn f12_and_back_keeps_the_scroll() -> Result<()> {
    every("/far", |e| {
        e.comment("top");
        e.threads(1);
        // A scroll before the page did `n`'s request would be `n`'s to undo.
        e.scroll(2000);
        e.c.press(N);
        e.in_view("`n`", "top");
        e.scroll(2000);
        for focus in [0, 1] {
            e.c.press(F12);
            e.c.until(
                &mut e.r,
                "the focus",
                &format!("layout.focus === {focus} && !acts.length"),
            );
            assert_eq!(e.r.tab.focus, focus);
        }
        e.comment("end");
        e.stays("`F12` twice", 2000, 2);
        Ok(())
    })
}

/// The cursor's element is in view after a load: an HTML page scrolls to it, only when no part of it is
/// in view, and Chrome restores a browser pane's scroll.
#[test]
fn a_reload_shows_the_cursors_element() -> Result<()> {
    each("/far", |e| {
        e.page("the end", "scrollTo(0, 9999), scrollY > 4000");
        e.put_cursor("end");
        e.reload();
        e.in_view("the reload", "end");
        Ok(())
    })?;
    each("/tall", |e| {
        e.put_cursor("top");
        e.reload();
        e.comment("top");
        e.stays("the space above a tall element", 0, 1);
        Ok(())
    })
}

/// A browser pane's page that loads keeps its scroll when no thread is on the cursor's element, which
/// `steps` leave so.
fn a_reload_keeps_the_scroll(steps: impl Fn(&mut Each)) -> Result<()> {
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    run(Kind::Browser, &chrome, "/far", "", |e| {
        steps(e);
        e.c.until(
            &mut e.r,
            "no mark",
            "!acts.length && !document.getElementById('p1').marks.hl",
        );
        e.threads(0);
        e.scroll(2000);
        e.reload();
        // The thread's pin shows that the new page has Laura's state.
        e.comment("mid");
        e.stays("the reload", 2000, 1);
        Ok(())
    })
}

#[test]
fn a_reload_after_a_submit_keeps_the_scroll() -> Result<()> {
    a_reload_keeps_the_scroll(|e| {
        e.point("top");
        e.c.press(C);
        e.box_on("`c`", "top");
        e.c.type_text("mine");
        e.c.press(ENTER);
        e.threads(1);
        e.c.eval("act({ act: 'submit', pane: 1, body: '', after: 'stay' })")
            .unwrap();
    })
}

#[test]
fn a_reload_after_a_cleared_highlight_keeps_the_scroll() -> Result<()> {
    a_reload_keeps_the_scroll(|e| {
        e.r.drive(&["highlight", "#end", "--pane", "1"]);
        e.in_view("the highlight", "end");
        e.c.eval("document.querySelector('#p1 [data-act=clear_highlight]').click()")
            .unwrap();
    })
}

#[test]
fn a_highlight_shows_again() -> Result<()> {
    every("/far", |e| {
        let end = e.on("end");
        for _ in 0..2 {
            e.scroll(0);
            e.r.drive(&["highlight", &end, "--pane", "1"]);
            e.in_view("the highlight", "end");
            e.scroll(0);
            e.c.until(
                &mut e.r,
                "the chip",
                "!!document.querySelector('#p1 [data-act=highlight]')",
            );
            e.c.eval("document.querySelector('#p1 [data-act=highlight]').click()")
                .unwrap();
            e.in_view("the chip", "end");
        }
        Ok(())
    })
}

/// A pane that is too small to show its page keeps the request until it grows. `then` runs before that.
fn a_small_pane_shows_the_thread(then: impl Fn(&mut Each)) -> Result<()> {
    each("/far", |e| {
        e.comment("end");
        e.threads(1);
        let file = e.dir.path().join("a.txt");
        std::fs::write(&file, "a\n")?;
        e.r.drive(&[
            "open",
            &file.to_string_lossy(),
            "--split",
            "1",
            "--dir",
            "v",
            "--ratio",
            "88",
            "--no-focus",
        ]);
        let small = "document.querySelector('#p1 .narrow').offsetHeight > 0";
        e.c.until(&mut e.r, "a small pane", small);
        e.c.press(N);
        e.c.until(&mut e.r, "`n`", "!acts.length && document.getElementById('p1').line === document.getElementById('p1').threads[0].line");
        then(e);
        e.r.drive(&["close", "2"]);
        e.c.until(
            &mut e.r,
            "a large pane",
            &format!("!({small}) && {AT_COLS}"),
        );
        e.in_view("the larger pane", "end");
        Ok(())
    })
}

#[test]
fn a_small_pane_shows_the_thread_later() -> Result<()> {
    a_small_pane_shows_the_thread(|_| {})
}

#[test]
fn a_small_pane_shows_the_thread_on_a_new_element_later() -> Result<()> {
    a_small_pane_shows_the_thread(|e| {
        e.page("a new element", &format!("!{NEW_END}"));
    })
}

/// A page's own script can replace the element before the page has measured it.
#[test]
fn n_shows_an_element_that_the_page_replaces() -> Result<()> {
    let html = format!(
        "{}\n<script>addEventListener('message', () => requestAnimationFrame(() => {NEW_END}))</script>",
        route("/far").2
    );
    with_html(&html, |e| {
        e.comment("end");
        // No pin: the page replaced the thread's element after it drew the pin.
        e.c.until(
            &mut e.r,
            "the thread",
            "document.getElementById('p1').threads?.length === 1",
        );
        e.c.press(N);
        e.in_view("`n`", "end");
        Ok(())
    })
}

/// `laura open --panel` shows the new page from its top, not at the old page's thread.
#[test]
fn a_new_page_in_the_pane_starts_at_its_top() -> Result<()> {
    each("/far", |e| {
        e.comment("end");
        e.c.press(N);
        e.in_view("`n`", "end");
        e.c.press(CTRL_R);
        e.c.until(
            &mut e.r,
            "no thread",
            "!acts.length && !document.getElementById('p1').threads.length",
        );
        e.loaded();
        e.kind = match e.kind {
            Kind::Html => Kind::Browser,
            Kind::File => unreachable!("a step for a page"),
            Kind::Browser => Kind::Html,
        };
        e.tools = None;
        let target = e.target("/far", route("/far").2)?;
        e.r.drive(&["open", &target, "--panel", "1"]);
        let shows = match e.kind {
            Kind::Html => "document.querySelector('#p1 iframe')",
            Kind::File => unreachable!("a step for a page"),
            Kind::Browser => {
                "document.querySelector('#p1 .url')?.value.endsWith('/far') && document.getElementById('p1').bitmap"
            }
        };
        e.c.until(&mut e.r, "the new page", shows);
        e.loaded();
        e.comment("top");
        e.stays("the new page", 0, 1);
        e.scroll(3000);
        e.c.focus(&mut e.r, 1);
        e.c.press(N);
        e.in_view("`n` in the new page", "top");
        Ok(())
    })
}

/// A box that scrolls on the page cuts its element off too, so `n` shows the element in the box.
#[test]
fn n_shows_the_thread_in_a_box() -> Result<()> {
    each("/box", |e| {
        e.comment("end");
        e.c.press(N);
        e.page(
            "the element in the middle of the box",
            "((b, v) => Math.abs(b.top + b.bottom - v.top - v.bottom) <= 2)(document.getElementById('end').getBoundingClientRect(), document.querySelector('main').getBoundingClientRect())",
        );
        Ok(())
    })
}

/// A request for an element that doesn't show ends: the page never scrolls to the element when the
/// element shows later, nor when `c` comments on another. `ask` leaves `n` threads.
fn a_hidden_element_ends_its_scroll(n: usize, ask: impl Fn(&mut Each)) -> Result<()> {
    each("/gone", |e| {
        ask(e);
        // The page has the request when it shows this thread's pin.
        e.comment("tall");
        e.threads(1);
        // The element shows out of view: in view, it would need no scroll.
        e.scroll(1000);
        e.page(
            "the element shows",
            "!(document.getElementById('gone').hidden = false)",
        );
        // Only the element's last 8 px are in view, so the request would scroll to its top.
        let y = e
            .eval("Math.round(document.getElementById('gone').getBoundingClientRect().bottom + scrollY - 8)")
            .expect("the scroll");
        let y = y.as_u64().expect("a number") as u32;
        e.scroll(y);
        e.comment("top");
        e.stays("the element shows", y, n + 2);
        e.scroll(1000);
        let (x, y) = (e.at("top").0, e.at("tall").1);
        e.c.hover(x + 5.0, y + 1200.0);
        e.pointed("tall");
        e.c_comments_on("`c`", "tall");
        e.comment("anchor");
        e.stays("`c`", 1000, n + 3);
        Ok(())
    })
}

#[test]
fn a_hidden_element_ends_the_scroll_of_n() -> Result<()> {
    a_hidden_element_ends_its_scroll(1, |e| {
        e.comment("gone");
        e.c.until(
            &mut e.r,
            "the thread",
            "document.getElementById('p1').threads?.length === 1",
        );
        e.c.press(N);
        e.c.until(
            &mut e.r,
            "`n`",
            "!acts.length && !!document.querySelector('#p1 .card.on')",
        );
    })
}

#[test]
fn a_hidden_element_ends_the_scroll_of_a_highlight() -> Result<()> {
    a_hidden_element_ends_its_scroll(0, |e| {
        let gone = e.on("gone");
        e.r.drive(&["highlight", &gone, "--pane", "1"]);
    })
}

/// A jump, then a move of the cursor, before the page gets the jump: the page keeps its scroll. `c` on
/// the thread that the jump found is no move.
#[test]
fn a_move_of_the_cursor_ends_a_jumps_scroll() -> Result<()> {
    each("/far", |e| {
        e.comment("end");
        e.comment("top");
        e.threads(2);
        let line = |e: &mut Each, id: &str| {
            let at = if id == "end" { "at(-1)" } else { "at(0)" };
            let js = format!(
                "document.getElementById('p1').marks.th.toSorted((a, b) => a[1] - b[1]).{at}[0]"
            );
            e.c.eval(&js).unwrap().as_u64().expect("a line") as u32
        };
        let (top, end) = (line(e, "top"), line(e, "end"));
        let jump = || UserAction::JumpThread {
            pane: 1,
            to: Jump::Line(end),
        };
        e.scroll(2000);
        // The page gets no state before the agent's comment, so it never sees the jump alone.
        e.r.tab.act(jump())?;
        e.r.tab.act(UserAction::SetCursor { pane: 1, line: top })?;
        e.comment("mid");
        e.stays("a jump, then a move", 2000, 3);
        e.r.tab.act(jump())?;
        e.c.eval("act({ act: 'begin_comment', pane: 1, found: true })")
            .map_err(anyhow::Error::msg)?;
        e.in_view("a jump, then `c` on its thread", "end");
        Ok(())
    })
}

/// `n` shows a thread on an element with no height.
#[test]
fn n_shows_an_element_with_no_height() -> Result<()> {
    each("/gone", |e| {
        e.comment("anchor");
        e.c.until(
            &mut e.r,
            "the thread",
            "document.getElementById('p1').threads?.length === 1",
        );
        e.c.press(N);
        e.in_view("`n`", "anchor");
        Ok(())
    })
}

/// The open thread stays beside its element without the focus, and only its outline and tag go.
#[test]
fn an_open_card_stays_beside_its_element() -> Result<()> {
    each("/far", |e| {
        e.comment("top");
        e.c.press(N);
        e.outlined("`n`", "cur", Some("top"));
        let (left, top) = e.at("top");
        let height = e.eval("document.getElementById('top').offsetHeight");
        let top = top + height?.as_f64().expect("a height") + 10.0;
        // The card keeps 8 px from the pane's left edge.
        let beside = format!(
            "(b => Math.abs(b.top - {top}) < 4 && Math.abs(b.left - {left}) < 12)(document.querySelector('#p1 .card').getBoundingClientRect())"
        );
        e.c.until(&mut e.r, "the card", &beside);
        e.c.press(F12);
        e.outlined("no focus", "cur", None);
        e.c.until(&mut e.r, "no tag", "!document.querySelector('#p1 .mk-tag')");
        assert_eq!(e.c.eval(&beside), Ok(json!(true)), "{:?}", e.kind);
        e.c.press(F12);
        e.outlined("the focus again", "cur", Some("top"));
        Ok(())
    })
}

/// Laura outlines the cursor's element only when it has a thread or the user comments on it.
#[test]
fn only_a_comment_and_a_thread_are_outlined() -> Result<()> {
    every("/far", |e| {
        e.put_cursor("top");
        e.comment("end");
        e.threads(1);
        e.outlined("a click", "cur", None);
        e.c.press(C);
        e.outlined("a comment", "cur", Some("top"));
        e.c.press(ESCAPE);
        e.outlined("a cancelled comment", "cur", None);
        e.comment("top");
        e.outlined("a thread", "cur", Some("top"));
        Ok(())
    })
}

/// A pin on an HTML page names its source line, as on `main`. A browser pane's pin has no title.
#[test]
fn a_pin_on_a_page_names_its_line() -> Result<()> {
    each("/far", |e| {
        e.comment("end");
        e.threads(1);
        let title = match e.kind {
            Kind::Html => format!("L{}", e.on("end")),
            Kind::File => unreachable!("a step for a page"),
            Kind::Browser => String::new(),
        };
        e.c.until(
            &mut e.r,
            "the pin's title",
            &format!("document.querySelector('#p1 .mk-pin')?.title === {title:?}"),
        );
        Ok(())
    })
}

/// A click on a pin never scrolls, also when its element is partly out of view.
#[test]
fn a_click_on_a_pin_keeps_the_scroll() -> Result<()> {
    each("/far", |e| {
        // The first thread takes a browser pane's cursor, so the pin is another's.
        e.comment("top");
        e.comment("end");
        e.threads(2);
        // The top half of `#end` shows, with its pin.
        e.page("part of the element", "scrollBy(0, document.getElementById('end').getBoundingClientRect().top - innerHeight + 20), scrollY > 4000");
        let y = e.eval("scrollY").unwrap().as_f64().unwrap() as u32;
        e.c.until(&mut e.r, "the pin", "(p => p && p.offsetTop > 100 && p.offsetTop < p.parentElement.clientHeight)([...document.querySelectorAll('#p1 .mk-pin')].at(-1))");
        e.c.eval("[...document.querySelectorAll('#p1 .mk-pin')].at(-1).click()")
            .unwrap();
        e.c.until(
            &mut e.r,
            "the card",
            "!acts.length && !!document.querySelector('#p1 .card.on')",
        );
        e.comment("mid");
        e.stays("the pin", y, 3);
        Ok(())
    })
}

/// In comment mode, the element under the pointer has an outline and a tag.
#[test]
fn comment_mode_outlines_the_element_under_the_pointer() -> Result<()> {
    every("/far", |e| {
        let (x, y) = e.at("top");
        e.c.hover(x + 5.0, y + 5.0);
        e.outlined("no comment mode", "hov", None);
        e.c.eval("document.querySelector('#p1 [data-act=cm]').click()")
            .unwrap();
        e.outlined("comment mode", "hov", Some("top"));
        e.tagged("the tag", "top");
        e.c.eval("document.querySelector('#p1 .cmhint [data-act=cm]').click()")
            .unwrap();
        e.outlined("**Done**", "hov", None);
        Ok(())
    })
}

/// A highlight on lines with two elements outlines both. Only an HTML page has lines.
#[test]
fn a_highlight_outlines_each_element_on_its_lines() -> Result<()> {
    with_html("<p>one</p>\n<p>two</p>\n<p>three</p>\n", |e| {
        e.r.drive(&["highlight", "2", "3", "--pane", "1"]);
        e.page("two outlines", "[...document.querySelectorAll('[data-laura-hl]')].map(p => p.textContent).join() === 'one,two'");
        Ok(())
    })
}

/// An HTML page's own script can post what it likes: a false `marks` draws nothing and throws nothing.
#[test]
fn a_false_marks_message_draws_nothing() -> Result<()> {
    with_html("<p id=a>one</p>\n", |e| {
        e.comment("a");
        e.threads(1);
        let ok = "{ th: [[2, 0, 0, 9, 9]], hl: null, cur: null, hov: null }";
        e.page(
            "the messages",
            &format!(
                "[undefined, 7, 'x', [], {{}}, {{ ...{ok}, th: null }}, {{ ...{ok}, th: [[2, NaN, 0, 9, 9]] }}, \
                  {{ ...{ok}, th: [[2, '0', 0, 9, 9]] }}, {{ ...{ok}, th: [7] }}, {{ ...{ok}, hl: [0, 0, 9] }}, \
                  {{ ...{ok}, cur: [[0, 0, 9, 9], {{}}] }}, {{ ...{ok}, hov: [[0, 0, Infinity, 9], '<b>x</b>'] }}] \
                 .forEach(marks => parent.postMessage({{ laura: 'marks', marks }}, '*')) || true"
            ),
        );
        // A line with no thread gets no pin, and this last message arrives after the others.
        e.page("a line with no thread", &format!("parent.postMessage({{ laura: 'marks', marks: {{ ...{ok}, th: [[5, 0, 0, 9, 9]] }} }}, '*') || true"));
        e.c.until(
            &mut e.r,
            "no pins",
            "document.getElementById('p1').marks.th[0]?.[0] === 5",
        );
        assert_eq!(
            e.c.eval("document.querySelector('#p1 .marks').children.length"),
            Ok(json!(0))
        );
        Ok(())
    })
}

/// `c` comments on the element under the pointer, or in the thread of the card or pin under it. No click
/// comes first.
#[test]
fn c_comments_on_what_is_under_the_pointer() -> Result<()> {
    every("/rows", |e| {
        for id in ["a", "b"] {
            e.point(id);
            e.c_comments_on("an element", id);
        }
        e.comment("b");
        e.threads(1);
        let middle = |e: &Each, sel: &str| {
            let at = e.c.eval(&format!("(b => [b.x + b.width / 2, b.y + b.height / 2])(document.querySelector('{sel}').getBoundingClientRect())")).unwrap();
            e.c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        };
        // A file pane has no pins.
        if e.kind != Kind::File {
            e.point("c");
            middle(e, "#p1 .mk-pin");
            e.off_the_elements();
            // The agent's reply draws the pin again under the still pointer.
            e.comment("b");
            e.c.until(
                &mut e.r,
                "the new pin",
                "document.querySelector('#p1 .mk-pin:hover')?.textContent.endsWith('2')",
            );
            e.c_comments_on("a pin", "b");
        }
        e.point("a");
        e.n_finds("b");
        middle(e, "#p1 .card .ch");
        e.off_the_elements();
        e.c_comments_on("a card", "b");
        Ok(())
    })
}

/// With nothing under the pointer, `c` turns comment mode on. **Done** and `Esc` turn it off, also an
/// `Esc` that comes before Laura's reply.
#[test]
fn c_on_nothing_turns_comment_mode_on() -> Result<()> {
    every("/rows", |e| {
        e.point("a");
        e.point_at_nothing();
        e.c.press(C);
        e.comment_mode("`c` on blank space", true);
        e.c.press(ESCAPE);
        e.comment_mode("`Esc`", false);
        e.c.hover(2.0, 2.0);
        e.c.press(C);
        e.comment_mode("`c` off the page", true);
        e.click_comment_mode();
        e.comment_mode("**Done**", false);
        // Laura replies only while the test pumps.
        e.point_at_nothing();
        e.c.press(C);
        e.c.press(ESCAPE);
        e.comment_mode("`Esc` at once", false);
        Ok(())
    })
}

/// With the pointer outside the window, `c` turns comment mode on.
#[test]
fn c_with_the_pointer_outside_the_window_turns_comment_mode_on() -> Result<()> {
    every("/rows", |e| {
        e.point("a");
        e.c.hover(-10.0, -10.0);
        e.off_the_elements();
        e.c.press(C);
        e.comment_mode("`c`", true);
        Ok(())
    })
}

/// A click in comment mode opens the box on the element, and the page gets no click.
#[test]
fn a_click_in_comment_mode_comments() -> Result<()> {
    every("/rows", |e| {
        // A file pane has no page to get the click.
        let page = e.kind != Kind::File;
        if page {
            e.page(
                "a click handler",
                "!!document.body.appendChild(Object.assign(document.createElement('script'), { textContent: \"addEventListener('click', () => (document.documentElement.dataset.clicked = 1))\" }))",
            );
        }
        e.click_comment_mode();
        e.comment_mode("the button", true);
        for id in ["b", "a"] {
            // The page knows the mode.
            e.point(id);
            e.outlined("the button", "hov", Some(id));
            let (x, y) = e.at(id);
            e.c.click(x + 5.0, y + 5.0);
            e.box_on("a click", id);
            e.no_box();
        }
        if page {
            let clicked = e.eval("'clicked' in document.documentElement.dataset");
            assert_eq!(clicked, Ok(json!(false)), "{:?}", e.kind);
        }
        e.c.press(ESCAPE);
        e.comment_mode("`Esc`", false);
        e.outlined("`Esc`", "hov", None);
        if page {
            let (x, y) = e.at("b");
            e.c.click(x + 5.0, y + 5.0);
            e.page(
                "the page's click",
                "'clicked' in document.documentElement.dataset",
            );
        }
        Ok(())
    })
}

/// After `n`, `c` answers the thread that `n` found, also a collapsed one, until the pointer moves.
#[test]
fn c_answers_the_thread_that_n_found() -> Result<()> {
    every("/rows", |e| {
        e.comment("b");
        e.threads(1);
        e.point("a");
        e.n_finds("b");
        e.c_comments_on("`n`, `c`", "b");
        e.c.eval("document.querySelector('#p1 .card [data-act=collapse]').click()")
            .unwrap();
        e.c.until(
            &mut e.r,
            "a collapsed thread",
            "!acts.length && document.getElementById('p1').threads[0].collapsed",
        );
        e.c.press(N);
        e.c_comments_on("`n` to a collapsed thread, `c`", "b");
        // A move inside the element under the pointer.
        e.c.press(N);
        e.c.eval("window.moves = 0; for (const t of ['message', 'pointermove']) addEventListener(t, e => (e.type === t && (t !== 'message' || e.data.moved) && moves++))")
            .unwrap();
        let (x, y) = e.at("a");
        e.c.hover(x + 8.0, y + 5.0);
        e.c.until(&mut e.r, "the move", "moves > 0 && !acts.length");
        e.c_comments_on("`n`, a move, `c`", "a");
        Ok(())
    })
}

/// When the thread that `n` found goes, or the agent highlights another element, `c` comments under the
/// pointer.
#[test]
fn c_leaves_a_found_thread_that_goes() -> Result<()> {
    every("/rows", |e| {
        for ends in ["delete", "refresh", "submit", "highlight"] {
            e.point("b");
            e.c.press(C);
            e.box_on(ends, "b");
            e.c.type_text("mine");
            e.c.press(ENTER);
            e.threads(1);
            e.point("a");
            e.n_finds("b");
            match ends {
                "delete" => {
                    e.c.eval("document.querySelector('#p1 .card [data-act=delete]').click()")
                        .unwrap();
                }
                "refresh" => e.c.press(CTRL_R),
                "submit" => {
                    e.c.eval("act({ act: 'submit', pane: 1, body: '', after: 'stay' })")
                        .unwrap();
                }
                _ => {
                    let c = e.on("c");
                    e.r.drive(&["highlight", &c, "--pane", "1"]);
                }
            }
            e.c.until(&mut e.r, ends, "!acts.length");
            if ends != "highlight" {
                e.threads(0);
            }
            e.loaded();
            e.c.focus(&mut e.r, 1);
            // The drawer covered the pane.
            e.under_the_pointer("a");
            e.c_comments_on(ends, "a");
        }
        Ok(())
    })
}

/// Before `laura ready`, `c` shows Laura's notice, on an element or on nothing.
#[test]
fn c_needs_ready() -> Result<()> {
    every("/rows", |e| {
        e.r.tab.agent = false;
        e.c.until(&mut e.r, "no agent", "!layout.agent");
        for nothing in [false, true] {
            if nothing {
                e.c.hover(2.0, 2.0);
                e.off_the_elements();
            } else {
                e.point("a");
            }
            e.c.eval("document.getElementById('notice').textContent = ''")
                .unwrap();
            e.c.press(C);
            e.c.until(
                &mut e.r,
                "the notice",
                "!acts.length && document.querySelector('#notice.on')?.textContent.includes('laura ready')",
            );
            e.comment_mode("no agent", false);
        }
        Ok(())
    })
}

/// A page that opens under a pointer that doesn't move takes `c` on the element there.
#[test]
fn c_comments_on_a_page_that_opens_under_the_pointer() -> Result<()> {
    each("/rows", |e| {
        let (x, y) = e.at("a");
        let file = e.dir.path().join("a.txt");
        std::fs::write(&file, "a\n")?;
        e.r.drive(&["open", "--panel", "1", &file.to_string_lossy()]);
        e.c.until(
            &mut e.r,
            "the file",
            "document.querySelectorAll('#p1 .rows > [data-row]').length === 1",
        );
        e.c.hover(x + 5.0, y + 5.0);
        let target = match e.kind {
            Kind::Html => e
                .dir
                .path()
                .join("page.html")
                .to_string_lossy()
                .into_owned(),
            Kind::File => unreachable!("a step for a page"),
            Kind::Browser => e.target("/rows", "")?,
        };
        e.r.drive(&["open", "--panel", "1", &target]);
        e.tools = None;
        e.loaded();
        // Pane 1 kept the focus: the pane selector would cover the page, and Chrome reports the pointer
        // over the page again only some time after the selector closes.
        e.under_the_pointer("a");
        e.c_comments_on("a still pointer", "a");
        Ok(())
    })
}

/// `c` beside an emulated page, which only a browser pane has, turns on comment mode.
#[test]
fn c_beside_an_emulated_page_turns_comment_mode_on() -> Result<()> {
    let Some((chrome, _one)) = chrome() else {
        return Ok(());
    };
    run(Kind::Browser, &chrome, "/rows", "", |e| {
        e.page("the page", "true");
        let mut tools = e.tools.take().expect("attached");
        tools.call(
            &mut e.r,
            "Emulation.setDeviceMetricsOverride",
            json!({"width": 200, "height": 400, "deviceScaleFactor": 1, "mobile": true}),
        );
        e.c.until(
            &mut e.r,
            "the emulated page",
            "document.getElementById('p1').emulated?.w === 200",
        );
        let at = e.c.eval("(b => [b.x + 10, b.y + b.height / 2])(document.querySelector('#p1 .view canvas').getBoundingClientRect())").unwrap();
        e.c.hover(at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
        e.c.press(C);
        e.comment_mode("`c`", true);
        e.tools = Some(tools);
        Ok(())
    })
}

/// A thread's card is open or collapsed, for **–**, `r` and the pin alike, and comment mode leaves it as
/// it is.
#[test]
fn a_card_has_one_state() -> Result<()> {
    each("/rows", |e| {
        e.comment("b");
        e.comment("c");
        e.threads(2);
        e.point("a");
        let pin = |e: &Each, i: usize| {
            e.c.eval(&format!(
                "document.querySelectorAll('#p1 .mk-pin')[{i}].click()"
            ))
            .unwrap();
        };
        let open = |e: &mut Each, what: &str, open: bool| {
            e.c.until(
                &mut e.r,
                what,
                &format!("!acts.length && document.getElementById('p1').threads[1].collapsed === {} && !!document.querySelector('#p1 .rows .card.on') === {open}", !open),
            );
        };
        pin(e, 1);
        open(e, "a pin", true);
        e.outlined("a pin", "cur", Some("c"));
        pin(e, 1);
        open(e, "the open thread's pin", false);
        e.c.press(R);
        open(e, "`r`", true);
        e.c.eval("document.querySelector('#p1 .rows .card [data-act=collapse]').click()")
            .unwrap();
        open(e, "**–**", false);
        pin(e, 1);
        open(e, "the collapsed thread's pin", true);
        for on in [true, false] {
            e.click_comment_mode();
            e.comment_mode("the button", on);
            open(e, "comment mode", true);
        }
        Ok(())
    })
}

/// Comment mode stays on when the web app connects again, when the page loads again and when another
/// page takes its place, and a click there comments.
#[test]
fn comment_mode_stays_on_in_a_new_page() -> Result<()> {
    every("/rows", |e| {
        e.click_comment_mode();
        e.comment_mode("the button", true);
        let click = |e: &mut Each, what: &str| {
            e.comment_mode(what, true);
            e.point("b");
            e.outlined(what, "hov", Some("b"));
            let (x, y) = e.at("b");
            e.c.click(x + 5.0, y + 5.0);
            e.box_on(what, "b");
            e.no_box();
        };
        e.c.eval("globalThis.old = ws; ws.close()").unwrap();
        let drawn = e.drawn();
        e.c.until(
            &mut e.r,
            "the new socket",
            &format!("ws !== globalThis.old && ws.readyState === 1 && {drawn}"),
        );
        click(e, "a new socket");
        e.reload();
        click(e, "a reload");
        let other = match e.kind {
            Kind::Html => {
                let other = e.dir.path().join("other.html");
                std::fs::copy(e.dir.path().join("page.html"), &other)?;
                other.to_string_lossy().into_owned()
            }
            Kind::File => {
                let other = e.dir.path().join("other.txt");
                std::fs::copy(e.file(), &other)?;
                other.to_string_lossy().into_owned()
            }
            Kind::Browser => e.target("/rows?other", "")?,
        };
        e.page(
            "the old page",
            "!!(document.documentElement.dataset.old = 1)",
        );
        e.r.drive(&["open", "--panel", "1", &other]);
        if e.kind == Kind::Browser {
            let url = format!("document.querySelector('#p1 .url').value === '{other}'");
            e.c.until(&mut e.r, "the new URL", &url);
        }
        if e.kind == Kind::File {
            // The rows have no document to load: the pane's new name tells the new file.
            let new = "layout.panes.find(p => p.id === 1)?.name === 'other.txt' && delete window.rowsDataset.old";
            e.c.until(&mut e.r, "the new file", new);
        }
        e.tools = None;
        e.loaded();
        click(e, "another page");
        Ok(())
    })
}

/// Comment mode ends when its pane closes or shows a file with no page, or when no agent takes a comment.
/// Then the button shows Laura's notice.
#[test]
fn comment_mode_ends_when_its_pane_takes_no_comment() -> Result<()> {
    every("/rows", |e| {
        let text = e.dir.path().join("a.txt");
        std::fs::write(&text, "a\n")?;
        let text = text.to_string_lossy().into_owned();
        e.click_comment_mode();
        e.comment_mode("the button", true);
        e.r.tab.agent = false;
        e.comment_mode("no agent", false);
        e.click_comment_mode();
        e.c.until(
            &mut e.r,
            "the notice",
            "!acts.length && document.querySelector('#notice.on')?.textContent.includes('laura ready')",
        );
        e.comment_mode("the button with no agent", false);
        e.r.tab.agent = true;
        e.c.until(&mut e.r, "the agent", "layout.agent");
        e.click_comment_mode();
        e.comment_mode("the button again", true);
        // The first `Esc` in the next pane goes to the shell, not to a comment mode that nothing shows.
        assert_eq!(e.r.drive(&["open", "--no-focus", &text]), "2");
        e.c.until(&mut e.r, "the second pane", "document.getElementById('p2')");
        e.r.drive(&["close", "1"]);
        e.c.until(
            &mut e.r,
            "the closed pane",
            "!document.getElementById('p1')",
        );
        e.c.focus(&mut e.r, 2);
        e.c.press(ESCAPE);
        e.c.until(
            &mut e.r,
            "`Esc` to the shell",
            "!acts.length && layout.focus === 0",
        );
        Ok(())
    })
}

/// Comment mode ends in a file's diff view and in its editor view, which a browser pane has not. A file
/// with no page that takes the page's place keeps comment mode on, for its lines (#406).
#[test]
fn comment_mode_ends_when_a_file_hides_its_page() -> Result<()> {
    with_html("<p id=a>one</p>\n", |e| {
        let page = e.dir.path().join("page.html");
        let text = std::fs::read_to_string(&page)?;
        committed(e.dir.path(), "page.html", &text)?;
        std::fs::write(&page, text.replace("one", "two"))?;
        e.r.tab.editor = Ok(fake_nvim());
        let page = page.to_string_lossy().into_owned();
        let other = e.dir.path().join("a.txt");
        std::fs::write(&other, "a\n")?;
        let other = other.to_string_lossy().into_owned();
        for (what, hide, back, stays) in [
            (
                "the diff view",
                vec!["diff", "--pane", "1"],
                vec!["diff", "--pane", "1", "--off"],
                false,
            ),
            (
                "a file with no page",
                vec!["open", "--panel", "1", &other],
                vec!["open", "--panel", "1", &page],
                true,
            ),
        ] {
            e.click_comment_mode();
            e.comment_mode(what, true);
            e.r.drive(&hide);
            e.comment_mode(what, stays);
            e.r.drive(&back);
            e.loaded();
            e.comment_mode("the page again", stays);
        }
        // Comment mode is on still. An editor pane with the focus opens in its file view, which shows the page.
        e.r.drive(&["open", "--panel", "1", "--edit", &page]);
        e.comment_mode("the file view", true);
        e.c.eval("act({ act: 'toggle_editor_view', pane: 1 })")
            .unwrap();
        e.comment_mode("the editor view", false);
        Ok(())
    })
}

/// A link to a line, while an editor pane shows its editor view, shows the line's element in the file view.
#[test]
fn a_link_in_the_editor_view_shows_in_the_file_view() -> Result<()> {
    with_html(route("/far").2, |e| {
        e.r.tab.editor = Ok(fake_nvim());
        let page = e.dir.path().join("page.html");
        let page = page.to_string_lossy().into_owned();
        // An editor pane with the focus opens in its file view.
        e.r.drive(&["open", "--panel", "1", "--edit", &page]);
        e.loaded();
        flip(&e.c, &mut e.r, "editor");
        let link = json!({"act": "open_path", "path": page, "line": e.on("end").parse::<u32>()?});
        e.c.eval(&format!("act({link})")).unwrap();
        flip(&e.c, &mut e.r, "file");
        e.in_view("the link", "end");
        Ok(())
    })
}

/// A link to a line shows the whole element in a page that opens, also when a part of it is in view already.
#[test]
fn a_link_to_a_line_shows_the_whole_element_in_a_new_page() -> Result<()> {
    with_html("<p>One</p>", |e| {
        let other = e.dir.path().join("other.html");
        std::fs::write(
            &other,
            "<div style='height:calc(100vh - 20px)'></div>\n<p id=part style='height:40px; margin:0'>Part</p>\n<div style=height:2000px></div>\n",
        )?;
        let link = json!({"act": "open_path", "path": other, "line": 2});
        e.c.eval(&format!("act({link})")).unwrap();
        e.c.until(
            &mut e.r,
            "the page",
            "document.querySelector('#p2 iframe')?.src",
        );
        e.pane = 2;
        e.in_view("the link", "part");
        Ok(())
    })
}

/// `open --panel --highlight` shows its highlight, also on the page that the pane shows already.
#[test]
fn a_page_in_an_open_pane_shows_its_highlight() -> Result<()> {
    with_html(route("/far").2, |e| {
        let page = e
            .dir
            .path()
            .join("page.html")
            .to_string_lossy()
            .into_owned();
        for id in ["end", "top", "end"] {
            let line = e.on(id);
            e.r.drive(&["open", "--panel", "1", &page, "--highlight", &line]);
            e.in_view("the highlight", id);
        }
        Ok(())
    })
}

/// `open --panel` starts a page at its top, also when its first line's element isn't fully in view (#418).
/// A page's own script can put it elsewhere.
#[test]
fn a_page_in_an_open_pane_starts_at_its_top() -> Result<()> {
    let first =
        |css: &str| format!("<div style='{css}'>One</div>\n<div style=height:6000px></div>\n");
    let partly = first("margin-top:calc(100vh - 20px); height:40px");
    let scrolls = first("height:40px") + "<script>scrollTo(0, 500)</script>\n";
    for (html, top) in [(partly, 0), (scrolls, 500)] {
        with_html("<p>One</p>", |e| {
            let file = e.dir.path().join("new.html");
            std::fs::write(&file, &html)?;
            e.page(
                "the old page",
                "!!(document.documentElement.dataset.old = 1)",
            );
            e.r.drive(&["open", "--panel", "1", &file.to_string_lossy()]);
            e.loaded();
            e.r.drive(&["comment", "1", "a thread", "--pane", "1"]);
            e.stays("the new page", top, 1);
            Ok(())
        })?;
    }
    Ok(())
}

/// The same file, opened again in its pane, goes to its top, also when a click puts the cursor on its line
/// again before the page gets Laura's frame.
#[test]
fn a_page_opened_again_goes_to_its_top() -> Result<()> {
    with_html(route("/far").2, |e| {
        e.scroll(2000);
        let page = e.dir.path().join("page.html");
        // `drive` would send the page a frame before the click.
        let open =
            e.r.start(&["open", "--panel", "1", &page.to_string_lossy()]);
        let area = e.r.web.area().expect("the page's size");
        let t0 = std::time::Instant::now();
        let out = loop {
            e.r.tab.drain(area);
            if let Ok(out) = open.try_recv() {
                break out;
            }
            assert!(t0.elapsed() < common::DEADLINE, "`laura open`");
        };
        assert!(out.status.success(), "{out:?}");
        e.r.tab.act(UserAction::SetCursor { pane: 1, line: 1 })?;
        e.comment("end");
        e.stays("the same page", 0, 1);
        Ok(())
    })
}

/// A link to an HTML page's element shows the element and flashes it once: a reload shows the element
/// again, without a flash (#406).
#[test]
fn a_link_flashes_its_element_once() -> Result<()> {
    with_html(route("/far").2, |e| {
        let file = json!(e.dir.path().join("page.html").to_string_lossy());
        let line = e.on("end");
        e.c.eval(&format!(
            "act({{ act: 'open_path', path: {file}, line: {line} }})"
        ))
        .unwrap();
        let flash = "document.getElementById('end').getAnimations().length";
        e.in_view("the link", "end");
        e.page("the flash", &format!("{flash} === 1"));
        e.reload();
        e.in_view("the reload", "end");
        // The page shows a request a frame after it takes the state.
        let after = format!(
            "new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r({flash}))))"
        );
        assert_eq!(e.eval(&after), Ok(json!(0)), "no flash after the reload");
        Ok(())
    })
}
