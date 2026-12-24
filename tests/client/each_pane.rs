//! One set of steps on each kind of pane that shows a page, so the kinds can't differ (#418). A step
//! that needs one kind's own code is a finding: only [`Each`] knows the kinds.

use super::browser_rig::{Tools, open, rig, route, serve};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Html,
    Browser,
}

/// Pane 1 with a page of one kind, focused, after `laura ready`.
struct Each {
    kind: Kind,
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
        eprintln!("{kind:?}");
        let (mut r, _) = rig(chrome.clone())?;
        r.tab.agent = true;
        let c = Client::open(&mut r, &chrome);
        let mut e = Each {
            kind,
            r,
            c,
            dir: tempfile::tempdir()?,
            tools: None,
        };
        let target = e.target(path)?;
        assert_eq!(open(&mut e.r, &target), 1);
        e.loaded();
        e.c.focus(&mut e.r, 1);
        steps(&mut e)?;
        assert_eq!(e.c.errors(), json!([]));
    }
    Ok(())
}

impl Each {
    /// What `laura open` takes for the page `path`: a file with its body, or its URL.
    fn target(&self, path: &str) -> Result<String> {
        Ok(match self.kind {
            Kind::Html => {
                let file = self.dir.path().join("page.html");
                std::fs::write(&file, format!("<!doctype html>\n{}\n", route(path).2))?;
                file.to_string_lossy().into_owned()
            }
            Kind::Browser => format!("{}{path}", serve()),
        })
    }

    /// What `laura comment` and `laura highlight` take for the element `id`: its line, or its selector.
    fn on(&self, id: &str) -> String {
        match self.kind {
            Kind::Html => {
                let text = std::fs::read_to_string(self.dir.path().join("page.html")).unwrap();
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
        if self.kind == Kind::Html {
            let src = self.c.eval("document.querySelector('#p1 iframe')?.src")?;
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
        assert_eq!(y, top, "{:?}: {what}", self.kind);
    }

    /// The page shows `n` threads' pins.
    #[track_caller]
    fn threads(&mut self, n: usize) {
        match self.kind {
            Kind::Html => self.page(
                "the pins",
                &format!(
                    "document.querySelectorAll('[data-laura-pin] > [data-line]').length === {n}"
                ),
            ),
            Kind::Browser => {
                self.c.until(
                    &mut self.r,
                    "the pins",
                    &format!("(document.getElementById('p1').marks?.th.length ?? 0) === {n}"),
                );
            }
        }
    }

    fn comment(&mut self, id: &str) {
        let on = self.on(id);
        self.r.drive(&["comment", &on, "a thread", "--pane", "1"]);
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

    /// The user puts the cursor on the element `id`, near its top left.
    #[track_caller]
    fn put_cursor(&mut self, id: &str) {
        let at = self
            .eval(&format!(
                "(b => [b.x + 5, b.y + 5])(document.getElementById('{id}').getBoundingClientRect())"
            ))
            .unwrap();
        let o = self
            .c
            .eval("(b => [b.x, b.y])([...document.querySelectorAll('#p1 iframe, #p1 canvas')].find(el => el.offsetWidth).getBoundingClientRect())")
            .unwrap();
        let n = |v: &Value, i: usize| v[i].as_f64().expect("a point");
        let (x, y) = (n(&o, 0) + n(&at, 0), n(&o, 1) + n(&at, 1));
        self.c.hover(x, y);
        match self.kind {
            Kind::Html => {
                self.c.click(x, y);
                let line = self.on(id);
                self.c.until(
                    &mut self.r,
                    "the cursor",
                    &format!("!acts.length && document.getElementById('p1').line === {line}"),
                );
            }
            Kind::Browser => {
                self.c.press(C);
                self.c.until(
                    &mut self.r,
                    "the comment's box",
                    "layout.draft && !acts.length && document.activeElement.matches('textarea')",
                );
                self.c.press(ESCAPE);
                self.c
                    .until(&mut self.r, "no box", "!layout.draft && !acts.length");
            }
        }
    }
}

/// #418: a click in the thread list shows the thread, also when the cursor is on the thread already. So
/// does `n` with one thread.
#[test]
fn the_thread_list_shows_the_thread_again() -> Result<()> {
    each("/far", |e| {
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
    each("/far", |e| {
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

/// A page that loads shows the cursor's element only when no part of it is in view.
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

#[test]
fn a_highlight_shows_again() -> Result<()> {
    each("/far", |e| {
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

/// A pane that is too small to show its page keeps the request until it grows.
#[test]
fn a_small_pane_shows_the_thread_later() -> Result<()> {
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
            Kind::Browser => Kind::Html,
        };
        e.tools = None;
        let target = e.target("/far")?;
        e.r.drive(&["open", &target, "--panel", "1"]);
        let shows = match e.kind {
            Kind::Html => "document.querySelector('#p1 iframe')",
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
