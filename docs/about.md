# About Laura

Laura is a pair-programming operating system for you and your coding agent. Laura runs as an app in your browser or your terminal. Your agent opens your code, diffs and running app beside the chat, and you review them where they are.

This page tells where Laura started, what Laura is now, where Laura is going, and how Laura differs from the tools you use now.

## What Laura is

Laura runs your coding agent in a shell, and shows the panes that your agent opens beside the shell. Each pane shows a file, a diff, a log or a page of your running app. You comment on a pane, and submit the inline review into the chat.

A workspace is one instance of Laura: one folder, one shell and the shell's panes. You can run many workspaces at the same time, and the Laura server lists them. See [Use the workspace](workspace.md).

## Where Laura started

Laura started as a TUI: a program in the terminal that tiles panes beside the agent's chat while you pair-program. Your agent opened a file or a diff in a pane with the `laura` CLI, and you reviewed the file in the terminal.

The TUI is still part of Laura. To use Laura in your terminal, run `laura --tui -- claude`. See [Navigating the TUI](tui-navigation.md).

## What Laura is now

The `laura` command starts the web app in your browser. The web app adds:

- HTML files shown as rendered pages, with their scripts running, and comment mode, where you click an element on the page to comment on the element. See [HTML files](navigation.md#html-files).
- Browser panes, which show your dev server's page, or any web page, live beside the chat. See [Show a web app in a browser pane](workspace.md#show-a-web-app-in-a-browser-pane).
- The shell button, which shows your agent's latest say, and the History, which lists what your agent did through Laura. See [The drawer](navigation.md#the-drawer).
- The Laura server, which starts workspaces and lists the running workspaces at one address. See [The Laura server](workspace.md#the-laura-server).

## Where Laura is going

Today, you read the chat in the shell to follow your agent's work. Laura's next goal is that you and your agent work together on the panes, and you rarely read the shell:

- Your agent shows its work on the panes with motions: marks across panes that your agent plays one step at a time.
- You reply on the panes, in place of an inline review, with the mouse or the keyboard.
- Laura records each motion in the journal, so that you can play a motion again later.

The GitHub issues [#265](https://github.com/thomaseleff/laura-tui/issues/265), [#266](https://github.com/thomaseleff/laura-tui/issues/266), [#267](https://github.com/thomaseleff/laura-tui/issues/267), [#268](https://github.com/thomaseleff/laura-tui/issues/268) and [#269](https://github.com/thomaseleff/laura-tui/issues/269) describe the motions.

## How Laura differs

| Tool | What the tool is built around | What Laura does in its place |
|---|---|---|
| An IDE with an agent | The editor. The IDE puts the agent in a panel inside the editor. | Laura puts your code, pages and apps beside your agent's chat. |
| An agent chat app | The conversation. The chat app shows the agent's words. | Laura shows your agent's work in panes: the files, diffs and pages that your agent changes. |
| A terminal multiplexer | Terminals. The multiplexer tiles the terminals that you arrange. | Laura tiles the files, pages and apps that your agent opens, and you comment on each one with inline reviews. |

Laura works with every coding agent CLI, because Laura runs your agent in a plain shell. You keep your agent, and Laura adds the panes.
