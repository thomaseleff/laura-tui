"""The README demo. The scene follows the beats of plugins/laura/skills/demo/SKILL.md, and plays the
actions of the user.

Change this scene only when the user asks for a new README demo. Refer to the record-demo skill.
"""

import asyncio
import json
import os
import shlex
import signal
import socket
import sys
import time
from pathlib import Path

FIXTURES = "demo"

PLAN_REVISED = (Path(__file__).resolve().parent / FIXTURES / "plan.md").read_text().replace("`Hello World`", "`Hello, World!`")

APP_GET = '''from server import serve


def get_greeting():
    return {"message": "Hello, World!"}


serve({"/": get_greeting})
'''


async def reply(user, text="Next"):
    # The user answers in the chat, then goes back to the pane that had the focus.
    back = (await user.page.locator(".pane.focused").get_attribute("id"))[1:]
    await user.focus(0)
    await user.type(text)
    await user.press("Enter")
    await user.focus(back)


async def review(agent):
    # Wait for the inline review itself, not another paste.
    while not (await agent.wait_for_review()).startswith("[laura review"):
        pass


async def pane_titled(user, text):
    pane = user.page.locator(".pane").filter(has=user.page.locator(".head", has_text=text)).last
    await pane.wait_for()
    return (await pane.get_attribute("id"))[1:]


async def setup(agent):
    with socket.socket() as s:
        # HTTPServer binds with SO_REUSEADDR, so a TIME_WAIT from the last run doesn't count.
        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            s.bind(("127.0.0.1", 8000))
        except OSError:
            raise RuntimeError("port 8000 is in use; stop the program on it and record again") from None
    # Yesterday's session in this folder, with a submitted inline review, so that the start canvas
    # shows the project at a glance with the README, as a returning user sees it.
    repo, home = agent.repo.resolve(), agent.repo.parent
    ts = int(time.time() * 1000) - 86_400_000
    base = {"session": "earlier", "agent": "claude", "version": "0.22.1"}
    events = [
        {**base, "type": "ready", "root": str(repo), "title": "Initial commit", "ts": ts},
        {**base, "type": "open", "pane": 1, "path": str(repo / "README.md"), "ts": ts + 1000},
        {**base, "type": "review", "pane": 1, "path": str(repo / "README.md"), "body": "", "comments": 1, "ts": ts + 2000},
    ]
    sessions = home / ".laura" / "sessions"
    sessions.mkdir(parents=True, exist_ok=True)
    (sessions / "earlier.ndjson").write_text("".join(json.dumps(e) + "\n" for e in events))
    # A second session in the same folder, so that the side nav shows both under one folder and the
    # switch lands on the same start canvas.
    return await agent.workspace("add-tests", "Add tests")


async def scene(user, agent, camera, other):
    top = user.top
    await top.click("#pin")
    await camera.pause(1000)
    await camera.shot("00-server")
    await user.click(top.locator("#folder"))
    await user.press("Control+a")
    await user.type("~/hello-world-tutorial")
    await user.click(top.locator("[name=prog]").nth(1))
    await user.click(top.locator("#go"))
    await user.page.locator("#p0 .xterm").wait_for(timeout=15000)
    await agent.ready()
    await camera.pause(2500)
    await camera.shot("01-canvas")
    await user.type("/laura:demo")
    await user.press("Enter")
    await agent.laura("ready", "--session", "demo", "--agent", "claude", "--title", "Laura demo")
    await agent.respond(
        "**Laura** is a runtime for pair-programming with your coding agent. You run your agent and your local "
        "apps inside Laura, and you work together in a shared workspace. Your agent can open code, diffs and "
        "running apps in panes, and you can comment on any of them within the workspace.\n\nThe open workspace contains a brief `Hello World` Python "
        "tutorial that I will walk you through to showcase how to work with your agent with **Laura**. Send "
        "**Next** to get started."
    )
    await camera.shot("02-intro-response")
    await reply(user)
    await camera.shot("03-working")

    # [1 / 3] Tutorial - Plan with your agent
    doc = await agent.laura("open", "plan.md")
    await agent.laura("comment", "11", "Should the message say Hello World, or Hello, World! with a comma?", "--pane", doc)
    await agent.respond(
        "**[1 / 3] Tutorial - Plan with your agent**\n\nI just drafted a plan and brought it up as "
        "a pane in the workspace. The task is to implement the API route for the `Hello World` tutorial app."
        "\n\nI left you a question on the plan. Focus the pane and press **n** to jump to my question, then press "
        "**c** to reply. Press "
        "**Shift+S** and **Ctrl+Enter** to submit your reply as an inline review."
    )
    await camera.shot("10-plan-response")
    # `n` finds the thread, and `c` answers it while the pointer stays still.
    await user.focus(doc)
    # Collapse the shell, so that the bubble shows the agent's work and the first line of its response.
    await user.press("Control+Backquote")
    await user.press("n")
    await camera.pause(600)
    await user.press("c")
    await user.type("With the comma")
    await user.press("Enter")
    await camera.pause(800)
    await camera.shot("11-plan-thread")
    await user.press("Shift+S")
    # Ctrl+Enter submits and keeps the focus on the plan.
    await user.press("Control+Enter")
    await review(agent)
    await agent.write("plan.md", PLAN_REVISED)
    await user.page.locator(f"#p{doc} .head .reloaded").wait_for(state="visible")
    await agent.respond(
        "I updated the plan and the plan is reloaded in the pane.\n\nNext, I'll "
        "draft up the code for us to review. Send **Next** to continue."
    )
    await camera.shot("12-plan-reloaded")
    await reply(user)

    # [2 / 3] Tutorial - Review with your agent
    await agent.write("app.py", APP_GET)
    diff = await agent.laura("open", "app.py", "--diff", "--no-focus")
    # Close the last pane by its id. The close moves the focus to the open shell, so the user focuses the diff.
    await agent.laura("close", doc)
    await agent.respond(
        "**[2 / 3] Tutorial - Review with your agent**\n\nI implemented the code changes and "
        "brought up the diff for you to review. Focus the pane and press **d** to close the diff view and see "
        "the whole file, with its changed lines tinted.\n\nNext, I'll start the Python API and open the `Hello World` "
        "tutorial app to view and test the running app live with you. Send **Next** to continue."
    )
    await camera.shot("20-diff")
    await camera.pause(800)
    await user.focus(diff)
    await user.press("d")
    await camera.pause(1500)
    await camera.shot("21-tinted")
    await reply(user)

    # [3 / 3] Tutorial - View the app live with your agent
    # -B keeps __pycache__ out of the folder, so the start canvas lists no change for it.
    pidf = agent.repo.parent / "app.pid"
    pipe = f"( {shlex.quote(sys.executable)} -B -u app.py & echo $! > {shlex.quote(str(pidf))}; wait ) 2>&1"
    tail_args = ["--title", "app.log", "--follow"]
    tail = asyncio.create_task(
        agent.laura("tail", *tail_args, pipe=pipe, shown=f"python app.py 2>&1 | laura tail {' '.join(tail_args)}")
    )
    try:
        log = await pane_titled(user, "app-log")
        # Wait on the port with a socket, so that no request of the scene's own shows in the log.
        for _ in range(50):
            try:
                socket.create_connection(("127.0.0.1", 8000), timeout=1).close()
                break
            except OSError:
                await asyncio.sleep(0.2)
        pb = await agent.laura("open", "http://127.0.0.1:8000/hello.html", "--split", log, "--side", "first",
                               "--dir", "v", "--ratio", "65", "--no-focus")
        # The page takes the diff's place.
        await agent.laura("close", diff)
        for _ in range(20):
            try:
                await agent.laura("highlight", "#hello", "--pane", pb)
                break
            except RuntimeError as e:
                if "is still loading" not in str(e):
                    raise
                await asyncio.sleep(1)
        await agent.respond(
            "**[3 / 3] Tutorial - View the app live with your agent**\n\nI started the app and "
            "pulled up the logs in a pane. Click **Say hello** to show the greeting.\n\nJust like any pane in the "
            "workspace, comment on an element to provide feedback."
        )
        await camera.shot("30-app")
        # Collapse the shell, so that the page is wide enough for its header to show the live badge.
        await user.press("Control+Backquote")
        await user.page.locator(f"#p{pb} .head .live").wait_for(state="visible", timeout=20000)
        box = await user.page.locator(f"#p{pb} .mk.hl").bounding_box()
        bx, by = box["x"] + min(box["width"] / 2, 40), box["y"] + box["height"] / 2
        await user._move(bx, by)
        await top.mouse.click(bx, by)
        await camera.pause(1200)
        await user.focused(pb)
        await camera.shot("31-click")
        # Point at the message under the button, then comment on it and submit that one thread.
        await user._move(bx + 40, by + 92)
        await camera.pause(600)
        await user.press("c")
        await user.type("Show just the message, in big letters")
        await camera.shot("32-comment")
        await user.press("Control+Enter")
        await review(agent)
        await agent.edit("hello.html", '<pre id="message">No message yet.</pre>', '<h2 id="message">No message yet.</h2>')
        await agent.edit("hello.html", "await r.text();", "(await r.json()).message;")
        await agent.respond(
            "Done! The page now shows the message content, in big letters. Press **Ctrl+R** in the "
            "pane to reload the page, then click **Say hello** to try it out.\n\nSend **Next** to wrap up with "
            "a walkthrough on navigating multiple workspaces."
        )
        await user.press("Control+r")
        await camera.pause(1500)
        await user._move(bx, by)
        await top.mouse.click(bx, by)
        await camera.pause(1500)
        await camera.shot("33-heading")
        await reply(user)
    finally:
        if pidf.exists():
            try:
                os.kill(int(pidf.read_text().strip()), signal.SIGTERM)
            except (ValueError, ProcessLookupError):
                pass
        await tail

    # Navigate workspaces
    await other.ask("I added tests for the page, and they pass. Can I commit them? (y/n)")
    await top.locator("#navp .wdot.w").wait_for()
    await agent.respond(
        "**Navigate workspaces**\n\nEach workspace contains a separate agent session. The **side "
        "nav** on the left lists your running workspaces and shows an amber dot when an agent is waiting for "
        "you. Click on a workspace in the **side nav** to show it."
    )
    await camera.shot("40-waiting")
    await user.click(top.locator("#navp .nr:has(.wdot.w)"))
    await camera.pause(2500)
    await camera.shot("41-switched")
    # The GIF loops: it ends on the Laura server's page, where it began.
    await user.click(top.locator("#home"))
    await camera.pause(2000)
    await camera.shot("42-loop")
