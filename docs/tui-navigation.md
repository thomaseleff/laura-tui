# Navigating the TUI

To show the workspace in the terminal, run `laura --tui`. In the TUI, Laura uses the keystrokes in [Navigating the workspace](navigation.md). This page compares the web app and the TUI, then describes what is different in the TUI.

## The web app and the TUI

You can use a workspace in two ways: in the web app, which opens in your browser, or in the TUI, which runs in your terminal. Your agent works the same way in both, with the same `laura` CLI and skills. The web app can also show rendered pages and running apps. The TUI is useful when you work over SSH or prefer to stay in the terminal.

This table shows what is the same in both, then what is different.

| Capability | Web app (`laura`) | TUI (`laura --tui`) |
|---|---|---|
| **The same in both** | | |
| Any coding agent CLI in the shell | Yes | Yes |
| File panes that reload when the file changes | Yes | Yes |
| Diff view and changed lines | Yes | Yes |
| Tail panes | Yes | Yes |
| Comments, threads and inline reviews | Yes | Yes |
| Highlights from your agent | Yes | Yes |
| Editor panes (experimental) | Yes | Yes |
| Resize panes with the mouse | Yes | Yes |
| The journal | Yes | Yes |
| **Different** | | |
| Where you use the workspace | A browser on the same computer, or over SSH with a forwarded port | A terminal, also over SSH |
| [Browser panes](cli.md#browser-panes) | Yes, with Chrome or Edge installed | No |
| HTML files | The rendered page, and you can comment on an element | The source, and you can comment on a line |
| Markdown files | Rendered, with images | Formatted text, without images |
| Submit one thread at once | Yes, with `Ctrl+Enter` | No, you submit the whole inline review |
| Your agent's say | On the shell button, with a Reply field | The first line, as a notice for 10 seconds |
| [The drawer](navigation.md#the-drawer), the History and the start canvas | Yes | No, the shell is always a pane |
| Open a file yourself | From the pane selector, or a path in the shell | With `laura open <path>` in the shell |
| See when your agent [waits for you](workspace.md#know-when-the-agent-waits) | Yes | No |
| Listed in the workspace switcher, the pane selector and the Laura server's page | Yes | No |

In the TUI, `laura open <url>` returns `browser panes need the web app: start Laura without --tui`.

## Pane borders

A pane's border shows what the pane header shows in the browser. In place of the file's name, the border shows the file's path, from the folder in which Laura started, or the full path for a file outside it:

- `#<id>`: the pane id. The focused pane's border is bright, and the others are gray.
- `+N -M`: the lines added and removed since git `HEAD`.
- `[review: N ↑a ↓b]`: `N` threads, `a` at or above the cursor and `b` below it.
- `· editor` or `· file`: the view of an editor pane, and `● unsaved` while Neovim has unsaved edits.
- `· paused`: you paused the tail pane.

To [resize two panes](navigation.md#resize-panes), drag the border between them. To give the size back to Laura, double-click the border. The TUI shows no share while you drag, and the keyboard doesn't move a border: in the TUI, the keyboard moves the focus only between panes.

## Threads

The TUI shows a [collapsed thread](navigation.md#threads-and-inline-reviews) as a gray row with the authors' names, for example `L42 · You, claude · 2 comments`. In a narrow pane, Laura cuts the row with `…`. In the TUI, press `r` on the line to expand the thread.

## Global keystrokes

`Ctrl+P` opens the panes popup, which finds a pane by id only. Type a pane id, then press `Enter`. A single-digit id focuses the pane at once.

## Typing a comment or review body

| Keystroke | What Laura does |
|---|---|
| `\`+`Enter` | Inserts a new line. |
| `←` `→` | Moves the cursor. |
| `Home` `End` | Moves the cursor to the start or the end of the line. |
| `Backspace` `Delete` | Deletes before or after the cursor. |

## Notices

The TUI shows these notices in place of the browser's banner and buttons:

- A frozen pane shows `⚠ <file> changed on disk — Shift+S submit · Ctrl+R refresh (discards unsubmitted inline review)`, shortened to `⚠ Shift+S submit · Ctrl+R discards inline review` in a narrow pane.
- A failed submit shows `⚠ inline review submission failed — Enter to retry · Esc to cancel`. `Enter` retries, and `Esc` closes the review body and keeps the threads. Laura records the cause in the journal's `review` event.
- When the agent runs [`laura say`](cli.md#commands), the TUI shows the first line of the agent's text as a notice for 10 seconds. The TUI has no drawer and no History: the agent's other words, and your answers, stay in the shell.

## In an editor pane

The border shows the view and the unsaved edits (see [Pane borders](#pane-borders)). `Ctrl+L` flips the view only in a focused editor pane. In the shell, `Ctrl+L` clears the screen.

### Laura's theme

The first time you start Laura with editor panes enabled, Laura asks if you want to use its theme in Neovim: `y` yes, `n` keep your Neovim as it is, `Esc` ask again next launch. Laura holds the agent's commands until you answer.

Laura's theme gives Neovim the file view's colors (Nord, over the terminal's background), and line numbers in the file view's gutter, so both views look the same. Neovim shows a thread's `✎`, and the signs of your Neovim plugins, in place of the line's number. Laura applies the theme only inside Laura and never changes your config. Laura saves your answer in your [settings](cli.md#settings). To be asked again, remove `editor_theme` from the settings and restart Laura. Until you answer, editor panes in the browser use your Neovim's own theme.

## Small terminals

The TUI needs a terminal of at least 40 columns and 10 rows. In a smaller terminal, Laura shows `Make the window larger to show the workspace.` and ignores keystrokes, pastes and clicks until the terminal is large enough.

## Scrolling

In the shell, press `PageUp` or `PageDown` or use the mouse wheel to scroll back through the output. When a full-screen program runs in the shell, such as claude, vim or less, Laura passes those keystrokes to the program.

In a file pane, `↑` and `↓` move the cursor one line at a time, and scroll only when the cursor reaches the top or bottom edge of the pane. Laura shows the cursor's line with a tint, and `c` comments on the cursor's line. The TUI has no comment mode. `n` and `N` show a thread that is out of view in the middle of the pane, and so does `r` when it expands the cursor's thread. The mouse wheel scrolls the pane and moves the cursor with it. `laura highlight` moves the cursor to the first highlighted line, so `c` right after a highlight comments there.

## Selection

Drag with the left mouse button to select text in a pane. Laura copies the selection to the clipboard when you release the button (OSC 52, and also `pbcopy` on macOS, because Terminal.app ignores OSC 52). From a file pane, Laura copies the source without the line-number gutter and rejoins wrapped lines.
