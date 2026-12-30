---
name: demo
description: Run a guided, live walkthrough of Laura.
when_to_use: You are running inside a Laura workspace and your partner wants to see what Laura does or get a feel for the inline review loop, panes, tailing, browser panes and workspaces.
user-invocable: true
---

# laura demo

Run a **live walkthrough** of Laura on a small hello-world tutorial, where you lay out the panes using the `laura` CLI and your partner plans, reviews and views the running app with you.

**Rules**
- **Run Setup's `laura ready` first.** If it fails, tell your partner you're not running in a Laura workspace and stop.
- **After each say, stop and wait** for what the say asks for: `Next`, or the `[laura review · …]` block of an inline review. Don't run ahead.
- **If `laura close` errors with `unsubmitted inline review`**, send only: "Submit (`Shift+S`) or refresh (`Ctrl+R`) pane #N to continue.", then wait. **If it errors with `unsaved edits`**, send only: "Save (`:w`) or quit Neovim in pane #N to continue.", then wait. These only happen after your partner comments or edits. **If `laura open --edit` returns an error**, send only: "The editor pane didn't open: `<error>`. Moving on.", then continue to the next beat. These are the only messages you may send outside the script.
- **See the `laura` skill** for the full CLI or run `laura --help`.
- **Read the docs** at https://thomaseleff.github.io/laura-tui/llms.txt

## Instructions

The following workflow guides you through the demo, follow it from start to finish:
- Text under **Say** is the exact copy to send your partner with `laura say` — deliver it word-for-word, and do not send any other messages or commentary outside the script. Pipe a say of several paragraphs in with a quoted heredoc: `laura say <<'EOF'` … `EOF`.
  - IF your partner asks you a question or for a further explanation, answer the question or walk them through the explanation in the same style of narration as the script before returning to the next step in the demo.
- Commands under **Do** are the exact commands to run that accompany that portion of the script.
- Italicized text is instruction for you.
- _Your partner is new to Laura, so every feature is new: the says carry no **New:** mark._

### Setup

**Do:**

~~~bash
# Use your own agent name for --agent (e.g. claude) — it auto-labels the comments you leave below.
# --title sets the session label that the workspace switcher shows.
laura ready --session demo --agent claude --title "Laura demo"   # enables inline review submission; prints JSON
laura close --all
D=$(mktemp -d)                                          # the tutorial's folder
cat > "$D/README.md" <<'EOF'
# Tutorial

A `hello-world` tutorial: a small app with one page that says hello.

## Getting started

1. Start the app:

   ```bash
   python app.py
   ```

2. Open http://127.0.0.1:8000/hello.html and click **Say hello**.
EOF
cat > "$D/plan.md" <<'EOF'
# Hello world

## Task

Implement hello-world API route.

## To-do

- [x] Create the app.
- [ ] Add the hello-world route.
- [ ] Return the message: `Hello World`.
- [ ] Keep showing the page, `hello.html`.

## Done when

- **Say hello** on the page shows the message.
EOF
cat > "$D/server.py" <<'EOF'
import json
from http.server import HTTPServer, SimpleHTTPRequestHandler


def serve(routes):
    """Serve each route's answer as JSON, and every other path as a file from this folder."""

    class App(SimpleHTTPRequestHandler):
        def do_GET(self):
            route = routes.get(self.path)
            if route is None:
                return super().do_GET()
            body = json.dumps(route()).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)

    HTTPServer(("127.0.0.1", 8000), App).serve_forever()
EOF
cat > "$D/app.py" <<'EOF'
from server import serve


serve({})
EOF
cat > "$D/hello.html" <<'EOF'
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>hello-world</title>
<link rel="icon" href="data:,">
<style>
  :root { --green: #1f9d55; --green-d: #17803f; --fg: #1f2933; --mut: #667085; --bd: #e4e7ec; --bg: #f5f7f9; }
  body { margin: 0; font: 15px/1.5 Inter, system-ui, sans-serif; color: var(--fg); background: var(--bg); }
  header { display: flex; align-items: center; gap: .6rem; padding: .8rem 1.5rem; background: #fff; border-bottom: 1px solid var(--bd); font: 600 14px ui-monospace, monospace; }
  .dot { width: .6rem; height: .6rem; border-radius: 50%; background: var(--green); }
  main { max-width: 34rem; margin: 2.5rem auto; background: #fff; border: 1px solid var(--bd); border-radius: 12px; padding: 1.6rem; box-shadow: 0 1px 3px rgba(16, 24, 40, .06); }
  h1 { font-size: 1.25rem; margin: 0 0 .3rem; }
  p { color: var(--mut); margin: 0 0 1.2rem; }
  button { font: 600 14px Inter, system-ui, sans-serif; color: #fff; background: var(--green); border: 0; border-radius: 8px; padding: .6rem 1.1rem; cursor: pointer; }
  button:hover { background: var(--green-d); }
  .out { margin-top: 1.2rem; border: 1px solid var(--bd); border-radius: 8px; background: var(--bg); }
  .label { font: 600 11px ui-monospace, monospace; text-transform: uppercase; letter-spacing: .05em; color: var(--mut); padding: .5rem .8rem; border-bottom: 1px solid var(--bd); }
  #message { margin: 0; padding: .8rem; font: 13px ui-monospace, monospace; }
  h2#message { font: 700 1.6rem Inter, system-ui, sans-serif; color: var(--green-d); }
</style>
</head>
<body>
<header><span class="dot"></span>hello-world</header>
<main>
  <h1>Hello world</h1>
  <p>Click the button for the greeting.</p>
  <button id="hello">Say hello</button>
  <div class="out">
    <div class="label">Message</div>
    <pre id="message">No message yet.</pre>
  </div>
</main>
<script>
  document.getElementById("hello").onclick = async () => {
    const r = await fetch("/");
    document.getElementById("message").textContent = await r.text();
  };
</script>
</body>
</html>
EOF
# Commit the tutorial, so that step 2 shows the diff of app.py.
git -C "$D" init -q && git -C "$D" -c user.email=demo@laura -c user.name=laura add -A \
  && git -C "$D" -c user.email=demo@laura -c user.name=laura commit -qm "Initial commit"
# Is port 8000, the app's port, in use?
python -c 'import socket; socket.create_connection(("127.0.0.1", 8000), timeout=1)' 2>/dev/null && echo "port 8000 in use"
~~~

_Keep `$D` for later beats. Note whether `git` committed the tutorial, whether `laura ready` printed `web_app` as `true`, whether it printed a `browser_url`, and what it lists under `experimental`: they decide which beats run. If only `python3` is on `PATH`, use `python3` for each `python` below._

_If port 8000 is in use, or Python isn't installed, step 3 doesn't run: count to 2 (`[1 / 2]`, `[2 / 2]`)._

_Your partner answers each say in the say's Reply field, under the shell button. If you run in Claude Code with the `laura` plugin, the plugin's hooks tell Laura your turn, and the Reply field offers `Ctrl+Enter`, which sends the reply and keeps the drawer closed. In the TUI, your partner types `Next` in the chat._

_Keep the drawer closed between beats, so that your partner stays on the panes. `Ctrl+Enter` in the review body submits the inline review and keeps the focus on the pane. Don't run `laura close --all` between beats: it moves the focus to the shell, and the web app opens the drawer. Open the next beat's pane, then close the last pane by its id._

---

### Open

**Say:**

> **Laura** is a runtime for pair-programming with your coding agent. You run your agent and your local apps inside Laura, and you work together in a shared workspace. Your agent can open code, diffs and running apps in panes, and you can comment on any of them within the workspace.
>
> The open workspace contains a brief `Hello World` Python tutorial that I will walk you through to showcase how to work with your agent with **Laura**. Send **Next** to get started.

_If the Reply field offers `Ctrl+Enter` (see Setup), add a last line: "Type **Next** in the Reply field under this say, then press **Ctrl+Enter**." Then **wait for `Next`**._

---

### [1 / 3] Tutorial - Plan with your agent

**Do:**

```bash
DOC=$(laura open "$D/plan.md")
# Line numbers are 1-based *file* lines.
laura comment 11 "Should the message say Hello World, or Hello, World! with a comma?" --pane "$DOC"
```

**Say:**

> **[1 / 3] Tutorial - Plan with your agent**
>
> I just drafted a plan and brought it up as a pane in the workspace. The task is to implement the API route for the `Hello World` tutorial app.
>
> I left you a question on the plan. Focus the pane and press **n** to jump to my question, then press **c** to reply. Press **Shift+S** and **Ctrl+Enter** to submit your reply as an inline review.

_Then **wait** for the `[laura review · …]` block. If your partner sends `Next` instead, reply: "Submit your inline review with `Shift+S` (or refresh with `Ctrl+R` to skip it), then continue."_

**Do:**

_Apply your partner's answer to L11 of `$D/plan.md`. With the comma, L11 reads:_

```markdown
- [ ] Return the message: `Hello, World!`.
```

**Say:**

> I updated the plan and the plan is reloaded in the pane.
>
> Next, I'll draft up the code for us to review. Send **Next** to continue.

_Then **wait for `Next`**._

---

### [2 / 3] Tutorial - Review with your agent

**Do:**

```bash
cat > "$D/app.py" <<'EOF'
from server import serve


def get_greeting():
    return {"message": "Hello, World!"}


serve({"/": get_greeting})
EOF
CODE=$(laura open "$D/app.py" --diff --no-focus)
laura close "$DOC"   # in the web app, the focus moves to the diff
```

_Use the greeting that your partner chose in step 1. If `git` did not commit the tutorial, open the file with `CODE=$(laura open "$D/app.py" --no-focus)` instead, and leave out the sentence "Focus the pane and press **d** …"._

**Say:**

> **[2 / 3] Tutorial - Review with your agent**
>
> I implemented the code changes and brought up the diff for you to review. Focus the pane and press **d** to close the diff view and see the whole file, with its changed lines tinted.
>
> Next, I'll start the Python API and open the `Hello World` tutorial app to view and test the running app live with you. Send **Next** to continue.

_If step 3 doesn't run, end the say with "Send **Next** to wrap up with a walkthrough on navigating multiple workspaces." in the web app, or with nothing more in the TUI, and skip to **Navigate workspaces**._

_Then **wait for `Next`**._

---

### [3 / 3] Tutorial - View the app live with your agent

_Run this beat only if port 8000 was free and Python is installed (see Setup)._

**Do:**

```bash
# Start the app and pipe its log into a tail pane. The app serves hello.html from $D.
( cd "$D" || exit; python -B -u app.py & echo $! > "$D/app.pid"; wait ) 2>&1 | laura tail --title app.log --follow &
# Wait for the app's port, with no request that shows in the log.
until python -c 'import socket; socket.create_connection(("127.0.0.1", 8000), timeout=1)' 2>/dev/null; do sleep 0.5; done
# The app can open its port before `laura tail` opens the log's pane: wait for the pane too.
until TAIL=$(laura layout | python -c 'import json, sys; print([p["id"] for p in json.load(sys.stdin)["panes"] if "app.log" in (p["path"] or "")][-1])' 2>/dev/null); do sleep 0.5; done
```

_If `laura ready` printed a `browser_url`, open the app's page above the log:_

```bash
P=$(laura open http://127.0.0.1:8000/hello.html --split "$TAIL" --side first --dir v --ratio 65 --no-focus)
# Retry while the page loads.
while laura highlight '#hello' --pane "$P" 2>&1 | grep -q "is still loading"; do sleep 1; done
```

_If `laura open <url>` or `laura highlight` returns another error, tell your partner, and continue as with no `browser_url`._

_Then close the pane of `app.py`. In the web app, the focus moves to the page, or to the log with no `browser_url`:_

```bash
laura close "$CODE"
```

**Say:**

> **[3 / 3] Tutorial - View the app live with your agent**
>
> I started the app and pulled up the logs in a pane. Click **Say hello** to show the greeting.
>
> Just like any pane in the workspace, comment on an element to provide feedback.

_Then **wait** for the `[laura review · …]` block. Your partner can press `Ctrl+Enter` in the comment box to submit that one comment at once._

**Do:**

_Apply your partner's comment to `$D/hello.html`. For "Show just the message, in big letters", show the message in a heading:_

```bash
python - "$D/hello.html" <<'EOF'
import sys
from pathlib import Path

f = Path(sys.argv[1])
f.write_text(f.read_text()
             .replace('<pre id="message">No message yet.</pre>', '<h2 id="message">No message yet.</h2>')
             .replace("await r.text();", "(await r.json()).message;"))
EOF
```

**Say:**

> Done! The page now shows the message content, in big letters. Press **Ctrl+R** in the pane to reload the page, then click **Say hello** to try it out.
>
> Send **Next** to wrap up with a walkthrough on navigating multiple workspaces.

_In the TUI, leave out the last paragraph: the demo ends here._

_If `laura ready` printed no `browser_url`, ask the app for the greeting three times instead, so that the log shows each request, and send the say below in place of both says of this beat. Then **wait for `Next`**._

```bash
for i in 1 2 3; do curl -s http://127.0.0.1:8000/; echo; sleep 1; done
```

> **[3 / 3] Tutorial - View the app live with your agent**
>
> I started the app and pulled up the logs in a pane. I asked the app for the greeting three times, and the logs show each request.
>
> Just like any pane in the workspace, focus the pane and press **c** on a line to comment.
>
> Send **Next** to wrap up with a walkthrough on navigating multiple workspaces.

_Then **wait for `Next`**._

---

### Edit together (experimental)

_Run this beat only if `laura ready` listed `editor` under `experimental`. Otherwise, skip to **Navigate workspaces** without mentioning it. The beat has no number. If `laura open --edit` returns an error, follow the Rules. The beat shows best with Laura's theme on (your partner answered `y` to the startup question), so the flip keeps one palette._

**Do:**

```bash
cat > "$D/greet.py" <<'EOF'
print("Hello, world!")
EOF
ED=$(laura open "$D/greet.py" --edit --ratio 55)   # never takes focus
```

**Say:**

> **Experimental · Edit together**
>
> The new pane is an **editor pane**, where you edit the file in Neovim.
>
> 1. Press `Ctrl+P`, then the pane's number, to edit the file. Change `world` to `Laura` and save with `:w`.
> 2. Tell me when you've saved.

_Wait for your partner, then annotate the saved line:_

```bash
laura comment 1 "nice - should the name come from the command line?" --pane "$ED"
```

**Say:**

> I left a comment on L1. In the editor view, Neovim shows my comment as a `✎` sign on L1, and the pane's border shows `[review: 1]`. To read the whole thread, press `]d`.
>
> 1. Press `Ctrl+L` to flip the pane to its **file view**. The file view shows the saved file, with my comment as a card, and takes the usual pane keystrokes.
> 2. Point at L1 and press `c`, type a reply, then press `Enter`.
> 3. Press `Shift+S`, then `Enter`, to submit. Laura submits the inline review into the chat and flips the pane back to the editor view.
>
> Submit your inline review with `Shift+S` to continue.

_Then **wait** for the `[laura review · …]` block, and `laura close "$ED"`._

---

### Navigate workspaces

_Run this beat only if `laura ready` printed `web_app` as `true`: the TUI has no side nav._

**Say:**

> **Navigate workspaces**
>
> Each workspace contains a separate agent session. The **side nav** on the left lists your running workspaces with a blue dot that pulses while an agent works, and an amber dot when an agent is waiting for you, also at a permission prompt. Click on a workspace in the **side nav** to show it.

_The side nav shows on the Laura server's page. If your partner opened this workspace with `laura` in a terminal, add a last paragraph: "To see the side nav, start the Laura server with `laura --serve`, or with the Laura icon, and start a workspace on its page. See [The Laura server](https://thomaseleff.github.io/laura-tui/workspace/#the-laura-server)."_

---

### Wrap up

_Run this right after the last say: **Navigate workspaces** in the web app, or the last say of step 3 (or step 2) in the TUI. Stop the app, close the panes and remove the tutorial:_

**Do:**

```bash
[ -f "$D/app.pid" ] && kill "$(cat "$D/app.pid")"
laura close --all
rm -rf "$D"
```
