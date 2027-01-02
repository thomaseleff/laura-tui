# About Laura

Laura is a runtime for pair-programming with your coding agent. You run your agent and your local apps inside Laura, and you work together in a shared workspace. Your agent can open code, diffs and running apps in panes, and you can comment on any of them within the workspace. While you work, Laura keeps a journal of the session, linked to your agent's chat.

## Look at the work together

Coding agents can write code faster than you can follow it, so more of your time goes to understanding and reviewing their work. That is hard to do from a chat transcript, or across an editor, a terminal and a browser. Laura brings the code, the diff and the running app into one workspace, so you and your agent can discuss the work while you look at it together.

- **Your agent arranges the workspace.** Unlike in an agentic development environment (ADE) or a terminal multiplexer, you do not arrange the panes yourself. Your agent opens, sizes and closes the panes as the task changes.
- **You review the work within the workspace.** Instead of switching to a pull request or a separate review tool, you can comment in file panes and browser panes, and submit an inline review into the chat.
- **You see the work as it happens.** While a chat transcript mixes the changes with your agent's commands, a pane shows only the work. Your agent can open a file or a diff, highlight the lines that matter and summarize the change in the chat.
- **You start with the result.** Unlike in an editor, where you start with the code, you can start with the running app. You can use the app in a browser pane and comment on its elements, then open the code when you need the detail.

## Run your agent and your apps in Laura

Laura runs your agent's CLI in the shell, a terminal on your own machine, so you can keep the agent that you already use. When you build an app, your agent can start the dev server from the shell and open the app in a browser pane, where you can click and type as you would in any browser. See [Show a web app in a browser pane](workspace.md#show-a-web-app-in-a-browser-pane).

Laura started as a TUI, a workspace in the terminal, and now opens as a web app in your browser. You can still use the TUI. To compare the two, see [The web app and the TUI](tui-navigation.md#the-web-app-and-the-tui).

## Share a workspace with your agent

A workspace starts with only the shell. As you work together, your agent will build the workspace around the task: opening files, diffs, logs and web pages in panes, and closing the panes that you no longer need. You can comment on a line in a file pane or an element in a browser pane. When you submit your inline review, your agent will receive each comment in the chat with its line or element. See [Use the workspace](workspace.md).

Each workspace has its own folder and its own shell. To work on several tasks at once, you can run multiple workspaces and switch between them from the Laura server. See [The Laura server](workspace.md#the-laura-server).

## Keep a journal of your work

Laura records the panes that your agent opens, the lines that it highlights, your prompts and your agent's responses in the chat, and each inline review that you submit. Every event in the journal carries your agent's session id, so you can later match the events in the workspace to the conversation in the chat. The journal stays on your machine. See [Journal](cli.md#journal).
