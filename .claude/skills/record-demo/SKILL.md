---
name: record-demo
description: Record the README demo GIF of the Laura web app. Use only when the user asks for a new README demo.
when_to_use: The user asks you to record the README demo, the demo video or the demo GIF. Do not use this skill while you work on a feature. Do not use this skill only because `plugins/laura/skills/demo/` changed.
user-invocable: true
---

# Record the README demo

This skill records one video, the README demo `docs/assets/laura-demo.gif`. The README and `docs/index.md` show this GIF. There are no other demo scenes.

`scripts/demo/record.py` plays the scene `scripts/demo/scenes/demo.py` in the web app. The scene follows the beats of `plugins/laura/skills/demo/SKILL.md`, with the same `agent.respond` text and `laura` commands. The scene leaves out the experimental **Edit together** beat.

The scene has three actors:

- **The user** presses keystrokes in the browser. Playwright operates Chromium. A box in the bottom-right corner shows each keystroke.
- **The agent** runs `laura` commands and answers in the chat. A chat stub (`scripts/demo/chat.py`) runs as the shell program in the workspace. The chat stub looks like Claude Code in auto mode. The chat stub also runs `laura hook` as the `laura` plugin's hooks do, for the session of `laura ready`: `UserPromptSubmit` on a prompt or an inline review, `PostToolUse` after each command, and `Stop` with the agent's text after each `agent.respond`. While the shell is collapsed, the bubble shows the text's first line.
- **The camera** records the browser.

The recorder starts a Laura server, and the scene starts on the Laura server's page with the side nav pinned. The user starts the scene's workspace from the page, and the Laura server's page shows the workspace in a frame beside the side nav. The video ends with a click on the Laura logo, back on the Laura server's page, so that the GIF loops.

The recorder works on Linux (WSL). The recorder clears every `LAURA_*` variable that it gets from your partner's shell, so that the demo's Laura does not use the `LAURA_RUNTIME`, `LAURA_TAB` or `LAURA_BROWSER_URL` of your partner's own workspace. The recorder also sets a scratch `HOME`, which keeps your partner's own workspaces out of the demo's list.

## Setup

Do these steps one time:

1. Install `uv`.
2. Install Chromium for Playwright: `uv run --with playwright==1.63.0 playwright install chromium --no-shell`. The recorder also gives this Chromium to Laura for the browser panes.
3. Install a font with the chat stub's glyphs `⎿` and `⏵⏵`: `sudo apt install fonts-symbola`. Without the font, Chromium draws a blank for each glyph.

Before you record, build the debug binary: `CARGO_TARGET_DIR=tmp/target cargo build`. To use a different binary, add `--laura <path>`.

## Record

When your partner asks for a new README demo:

1. Make `demo.py` agree with the demo skill. Change the scene only at this step. Do not change the scene together with a feature change to the demo skill.
2. Run the recorder:

   ```bash
   uv run scripts/demo/record.py scripts/demo/scenes/demo.py
   ```

3. If the run fails, read `tmp/demo/demo/failure.png` and the traceback. The traceback shows the line of the scene that failed. If the web app has a page error, the run also fails.
4. You cannot watch a video, so read each `camera.shot` PNG instead. Make sure that the frame, the fit of each pane and the keystroke box are correct.
5. Write `tmp/demo/demo/review.md`. Put each PNG in it with a heading, and add a link to `demo.mp4`.
6. Run `laura open tmp/demo/demo/review.md`, so that your partner can comment on each shot.
7. Change the scene as the inline review tells you. Then record again.
8. When your partner approves the video, copy `tmp/demo/demo/demo.gif` to `docs/assets/laura-demo.gif`.

`record.py` writes these files to `tmp/demo/demo/`:

- `demo.mp4` and `demo.gif`.
- One PNG for each `camera.shot`.
- `serve.log`, the output of the Laura server, and `<name>.log`, the output of each `agent.workspace`. If the scene's workspace fails to start, the Laura server's page shows the error, and `failure.png` shows the page.
- `home/hello-world-tutorial/`, the scratch repo. The top bar shows `~/hello-world-tutorial`. `record.py` copies the fixtures in `scripts/demo/scenes/demo/` into the scratch repo and commits them.

## Change the scene

`demo.py` has two async functions:

- `setup(agent)` runs before the camera starts, so that the first frame shows its result. The demo's `setup` fails when another program uses port 8000, the tutorial app's port. It writes yesterday's session to the scratch `~/.laura/sessions/`, so that the start canvas shows the project at a glance, and starts the **Add tests** workspace with `agent.workspace`. The scene gets the return value as its fourth argument.
- `scene(user, agent, camera, ctx)` starts on the Laura server's page. The scene starts its workspace with the page's form, then calls `agent.ready()`.

The scene uses these helpers:

| Helper | Action |
|---|---|
| `agent.respond(text)` | Shows the text in the chat as the agent's response, and ends the agent's turn with the `Stop` hook, so that the bubble shows the text's first line. Then holds the frame for sufficient time to skim the text. A bar along the top edge shows the time until the next action. |
| `agent.ask(text)` | Shows the text in the chat and rings the bell, so that Laura marks the workspace as waiting. Use `agent.ask` on the `Agent` of another workspace, to show `Waiting for you`. |
| `agent.laura(*args, pipe=None, shown=None)` | Runs `laura <args>` from the chat and gives the stdout, for example the pane id. If the exit code is not 0, raises an error. `pipe` is a shell command whose output goes into `laura`, as `sh -c '<pipe> \| laura <args>'`, for `laura tail`. `shown` is the command line that the chat shows instead, for example `python app.py 2>&1 \| laura tail …`. |
| `agent.wait_for_review()` | Waits until a paste comes into the chat, and gives its text. An inline review starts with `[laura review`. |
| `agent.write(path, text)` | Writes the file in the scratch repo. The chat shows `Update(<path>)` with the count of added and removed lines, or `Write(<path>)` for a new file. |
| `agent.edit(path, old, new)` | Replaces `old` with `new` in the file, as `agent.write` does. If `old` is not in the file, raises an error. |
| `agent.workspace(session, title)` | Starts another workspace in the scratch repo, with its own chat stub, and runs `laura ready --session <session> --title <title>` in that workspace. Gives the `Agent` of the other workspace. The side nav lists both workspaces under one folder. |
| `agent.repo` | The `Path` of the scratch repo. Write files after the commit to show the changed lines tinted and in `--diff`. |
| `user.focus(pane)` | Moves the focus to the pane from the keyboard. The user presses `Ctrl+P`, waits one beat with the pane selector open, and types the pane id. From a file pane to the shell, the user presses `Esc`. If the pane has the focus, does nothing. |
| `user.goto_line(pane, line)` | Focuses the file pane, then presses `↓` or `↑` until the cursor is on the line. If the cursor cannot reach the line, raises an error. |
| `user.press(key)` | Presses a keystroke and shows it in the keystroke box. After `c` or `Shift+S`, waits for the comment box or the review body. After `Enter` or `Ctrl+Enter` in a box, waits until the box closes. |
| `user.type(text, keys=False)` | Types the text at a readable speed. Use `type`, not `press`, for keystrokes to Neovim. With `keys=True`, the keystroke box shows the text, for a Neovim command such as `]d` or `:w`. |
| `user.click(locator)` | Moves an arrow pointer to a Playwright locator, or a CSS selector in the shown workspace, then clicks. |
| `user.drag(locator, dx, dy)` | Moves the arrow pointer to the middle of a locator or a CSS selector, then drags it by `dx`, `dy` pixels, for a line between two panes (`.split`). |
| `user.focused(pane)` | Waits until the pane has the focus. Use `user.focused` after `user.click` and before keystrokes. A keystroke before the focus moves goes to the pane that had the focus. |
| `user.page` | The Playwright `Page`, for all other actions. Its locators (`locator`, `get_by_label`, `get_by_text`, `get_by_role`, `frame_locator`) look in the frame of the shown workspace, and its keyboard and mouse act on the Laura server's page. `user.page.get_by_label(...)` finds a pane header button. |
| `user.top` | The Laura server's page, for the rail, the side nav and the start form, for example `user.click(user.top.locator("#home"))`. |
| `camera.shot(name)` | Writes `<name>.png`. |
| `camera.pause(ms)` | Holds the frame. |

Obey these rules when you change the scene:

- Do each action from the keyboard, so that the keystroke box shows it. Use `user.click` or `user.drag` only for an action with no keystroke, such as a click on a page or in the side nav.
- The user answers each `agent.respond` in the chat: the scene's `reply` moves the focus to the shell, types the text and `Enter`, then moves the focus back to the pane.
- In beat [1 / 3], the user collapses the shell with ``Ctrl+` `` before the inline review, so that the bubble shows the agent's work and the first line of its response. The next `reply` opens the shell again.
- The user submits each inline review with `Ctrl+Enter`, which keeps the focus on the pane. The scene never runs `laura close --all` before the last beat: `close --all` moves the focus to the shell. Open the next pane, then close the last pane by its id. While the shell is open, the close of the focused pane also moves the focus to the shell, so the user focuses the next pane with `user.focus` before a keystroke.
- In beat [3 / 3], the user reads the response in the open shell, then collapses the shell with ``Ctrl+` ``, so that the browser pane is wide enough for its pane header to show the live badge.
- Each pane is `#p<id>`. To wait for a change in the web app, wait for a selector, for example `user.page.locator(f"#p{doc} .head .reloaded").wait_for(state="visible")`. Do not use `page.wait_for_function`, because the CSP of the web app blocks it.
- In the editor view, the web app sends all keystrokes to Neovim, except `Ctrl+P` and `Ctrl+L`. Neovim draws on a canvas. To examine an edit, read the file from `agent.repo` after `:w`. Use `camera.pause` to wait for Neovim.
- Write each `agent.respond` text in the voice of `plugins/laura/skills/demo/SKILL.md`. Obey the Writing rules and the Glossary in `AGENTS.md`.
- Keep panes wide. Stack panes with `--dir v`, because the web app hides the file of a narrow pane.
