# Tutorial

In this tutorial, you run one full loop with your coding agent in Laura: your agent shows you a file, you comment on the file, and you submit an inline review into the chat.

Before you start, install Laura and the skills. See the [Quickstart](index.md#quickstart).

## 1. Start your agent inside Laura

Start your coding agent in Laura:

```bash
laura -- claude
```

Laura opens the workspace in your browser. Your agent runs in the shell, at the left. Beside the shell, Laura shows **Welcome to Laura**, with the three steps of this tutorial:

```
+- ~/projects/app ------------------------------------------ [ ? ] -+
|  Welcome to Laura                                                 |
|  [1 Ask to see something] [2 Comment on a line] [3 Submit review] |
|                                                                   |
|   +- 0  shell ------------------------------------------------+   |
|   | > _                                                       |   |
|   +-----------------------------------------------------------+   |
|                     [ Search          Ctrl+P ]                    |
+-------------------------------------------------------------------+
```

> [!TIP]
> To follow the tutorial in the terminal, run `laura --tui -- claude`. The keystrokes are the same.

## 2. Ask to see a file

Ask your agent to *show* you a file in a pane, such as *"Show me the protocol doc."* Your agent uses the `laura` CLI to open the file in a new pane:

```
+- ~/projects/app ---------------------------------------- [ ? ] -+
| 0  shell                 | 1  protocol.md          [ + ] [ x ]  |
| > ...                    |  # Protocol                          |
|                          |  The protocol is NDJSON ...          |
|                          |                                      |
+--------------------------+--------------------------------------+
|                   [ Search          Ctrl+P ] [#]                |
+-----------------------------------------------------------------+
```

Below the panes, the spotlight holds the search field and a tile for each type of pane that is open. Click a tile to focus its pane, or click the search field to find a pane, a file or a workspace.

Laura reloads the file pane when the file changes, for example when your agent edits the file.

## 3. Comment on a line

Point at a line and press `c`. Type your comment, then press `Enter`. Your comments add up to one inline review, so comment on as many lines as you like.

## 4. Submit the inline review

Click **Submit review** or press `Shift+S`, type a review body, then press `Enter`.

Laura submits your inline review into the chat, with the review body and each thread, like a PR review. Your agent starts working on your feedback.

## Next

Run `/laura:demo` to have your agent walk you through a small hello-world tutorial: you review a plan and its code with your agent, view the running app in a browser pane with its log in a tail pane, and move between workspaces. For every keystroke and click, see [Navigating the workspace](navigation.md).
