# Laura

Laura is a runtime for pair-programming with your coding agent. You run your agent and your local apps inside Laura, and you work together in a shared workspace. Your agent can open code, diffs and running apps in panes, and you can comment on any of them within the workspace. While you work, Laura keeps a journal of the session, linked to your agent's chat.

> [!NOTE]
> New to Laura? Read [About Laura](about.md): how you and your agent work together in Laura, and how Laura compares to the tools that you use now.

![Laura demo](assets/laura-demo.gif)

Your agent can open the file you're discussing, the plan you're following, the diff you just made, or tail the logs of your running service. Laura works with every coding agent CLI, and your agent learns the `laura` CLI from Laura's agent skills.

> [!TIP]
> **New:**
>
> - In the web app, you can comment the same way in file panes, HTML pages and browser panes: point at a line or an element and press `c`, or press `n` to jump to a thread and `c` to reply. With nothing under the pointer, `c` turns on comment mode, where you click a line or an element to comment on it. See [Comment mode](navigation.md#comment-mode).

**Laura lets you:**

- **Stay in the flow** - view a file, a plan, a diff, or a log right in the workspace, without switching windows between the terminal, IDE, and browser.
- **Compose the workspace** - your agent tiles the workspace as you chat, using the `laura` CLI and skills.
- **Pick your coding agent CLI** - Laura runs your agent in a plain shell, so Laura works with every agent CLI and model.
- **Interact in every pane** - comment on a file pane, a rendered markdown file or HTML page, or a browser pane, and submit the inline review into the chat.
- **Edit alongside your agent** *(experimental)* - edit a file in Neovim in an editor pane next to the chat, then flip to the file view to review your edits with your agent. [Enable editor panes](cli.md#editor-panes).
- **See rendered pages** - Laura renders markdown files, and shows [HTML files as rendered pages](navigation.md#html-files) with their scripts running.
- **See your web app** - show your dev server's page, or any web page, live in a browser pane, next to the chat. [Show a page in a browser pane](workspace.md#show-a-web-app-in-a-browser-pane).
- **Learn while staying focused** - your agent shows and explains concepts live, step by step.

## How it works

Laura runs your agent CLI in a shell and provides agent skills that you or your agent can invoke. Your agent learns the `laura` CLI from the skills. The `laura` CLI sends messages to the workspace over an NDJSON protocol, with one socket per workspace. See the [protocol reference](protocol.md) to learn more.

## Quickstart

**1. Install Laura.**

```bash
uv tool install laura-tui          # prebuilt for Linux, macOS and Windows
cargo install laura-tui --locked   # or build from source, with Rust (stable)
```

**2. Install the skills** so your agent knows how to use the `laura` CLI. In Claude Code:

```
/plugin marketplace add thomaseleff/laura-tui
/plugin install laura@laura-tui
```

The `laura` plugin also adds hooks to Claude Code. The hooks tell Laura the state of the agent's turn: working, with the tool that it runs, waiting for your next prompt, or asking for a permission. The hooks also tell Laura each of your prompts and each of the agent's responses, which Laura records in the session's journal. On macOS and Linux, only you can read the journal. Laura shows the turn in the bubble below the panes, and holds your inline review while a permission prompt waits, so the inline review never answers the permission prompt. Laura never answers a permission prompt.

**3. Start Laura** in your project's folder, with your agent and the interactive demo:

```bash
cd your-project
laura -- claude "/laura:demo"
```

Laura starts one workspace in this folder and opens the workspace in your web browser. The workspace runs until you [quit](workspace.md#quit) the workspace or your agent exits. See [Start Laura](workspace.md#start-laura).

To use Laura in your terminal instead, run `laura --tui -- claude`. See [Navigating the TUI](tui-navigation.md).

**4. Run more workspaces** (optional). Start the Laura server, one address that lists your workspaces and starts new ones:

- Run `laura --shortcut` one time, then select the Laura icon on your desktop or in your app menu. See [Start Laura from a desktop icon](workspace.md#start-laura-from-a-desktop-icon).
- Or run `laura --serve`. See [The Laura server](workspace.md#the-laura-server).

The workspace switcher at the left of the top bar switches between the workspaces.

**5. Pair-program.** Chat as you normally would with your coding agent. Ask your agent to show you a file, a plan, or a diff using the `/laura` skill.

Laura reloads a file pane when its file changes. Laura shows [markdown as rendered markdown](navigation.md#markdown-files) and other files with syntax colours. Laura [tints the lines changed](navigation.md#changed-lines) since git `HEAD`.

## Where to go next

**Explanation**

- **[About Laura](about.md)** How you and your agent work together in Laura, and how Laura compares to the tools that you use now.

**Tutorial**

- **[Tutorial](tutorial.md)** A step-by-step walkthrough.

**How-to guides**

- **[Use the workspace](workspace.md)** Start Laura, review a file, comment on an HTML page and show a page in a browser pane.

**Reference**

- **[Navigating the workspace](navigation.md)** The keystrokes and clicks in the workspace.
- **[Navigating the TUI](tui-navigation.md)** What is different in the terminal (`laura --tui`).
- **[Agent reference](agent-reference.md)** How your agent uses the `laura` CLI.
- **[CLI reference](cli.md)** Every `laura` command and its flags.
- **[Protocol reference](protocol.md)** The messages the `laura` CLI sends to the workspace.
