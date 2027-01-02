# Protocol

The protocol is NDJSON over a socket, either a Windows named pipe or a Unix namespaced socket, that lets external processes tile panes and interact with a Laura workspace. All external interactions, including the `laura` CLI, flow through the protocol.

> [!TIP]
> Laura handles interactions in two ways: over the protocol, from an outside process, and in-process, inside the workspace. In-process interactions, like commenting on a line, scrolling, and submitting an inline review, don't use the protocol (see [In-process interactions](#in-process-interactions)).

## Addressing

Laura opens one socket for the workspace and sets `LAURA_TAB` to the socket's name in the shell. A client connects to the socket and sends a request.

The socket name includes the process id and a random nonce (`laura-<pid>-<nonce>-<n>`), so a new Laura process that reuses an old process id never reuses an old workspace's name. A client holding the `LAURA_TAB` of a closed workspace fails to connect instead of reaching a different, live workspace.

### Panes

The workspace's panes form a split tree: Laura adds a pane by splitting an existing pane in two. Laura gives each pane an integer id (`u64`), counting up within the workspace. The shell is always pane `0`. Laura never reuses an id within a workspace, so closing a middle pane leaves a gap (ids `0, 4` after closing `1..3`). Requests address panes by id.

## Messages

Each connection carries one request and one response: the client connects, sends a single request frame, reads a single response frame, and the socket closes. A *frame* is one JSON object on a single line (NDJSON). The response comes from the TUI process, which holds the live layout state.

Every message has a `type` field, such as `open` or `ok`, plus the fields listed under that message below, with their defaults. When a client reads the end of the stream with no response frame, the client treats the result as `ok`.

While the user types a comment or review body, Laura holds requests to the workspace and answers them once the user finishes or cancels.

### `open`

Split a pane and render a file in the new pane, or show a page from a URL in a browser pane.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>path</code> · string · <strong>required</strong></dt>
<dd>File to render, or an <code>http://</code> or <code>https://</code> URL for a <a href="workspace.md#show-a-web-app-in-a-browser-pane">browser pane</a>. With a URL, Laura returns <code>error</code> with <code>highlight</code>, <code>diff</code> or <code>edit</code>, and ignores <code>follow</code>. With <code>panel</code> on a browser pane, Laura loads the URL in the same pane.</dd>
<dt><code>split</code> · integer · <em>default: focused pane, or the first other pane while the shell has the focus</em></dt>
<dd>Pane to split.</dd>
<dt><code>dir</code> · string · <em>optional — absent → inferred</em></dt>
<dd><code>horizontal</code> or <code>vertical</code>.</dd>
<dt><code>ratio</code> · integer · <em>optional — absent → inferred</em></dt>
<dd>New pane's percent, <code>1..99</code>.</dd>
<dt><code>side</code> · string · <em>optional — absent → inferred</em></dt>
<dd><code>first</code>/<code>second</code> — where the new pane lands.</dd>
<dt><code>focus</code> · boolean · <em>default: <code>true</code></em></dt>
<dd>Move focus into the new pane.</dd>
<dt><code>tail</code> · boolean · <em>default: <code>false</code></em></dt>
<dd>Marks the pane as a tail pane: the user can pause it, and the web app shows the log icon. <code>laura tail</code> sets it.</dd>
<dt><code>dry_run</code> · boolean · <em>default: <code>false</code></em></dt>
<dd>Report the resulting layout without changing anything.</dd>
<dt><code>highlight</code> · [int, int] · <em>default: <code>null</code></em></dt>
<dd><code>[start, end]</code>, applied as the pane first paints. Laura opens the pane with no highlight, and returns a warning, when the lines <a href="#highlight">show nothing</a>.</dd>
<dt><code>diff</code> · boolean · <em>default: <code>false</code></em></dt>
<dd>Open straight into the inline diff view.</dd>
<dt><code>panel</code> · integer · <em>default: <code>null</code></em></dt>
<dd>Replace this pane's content in place (same id, rect, focus) instead of splitting. Laura ignores <code>split</code>/<code>dir</code>/<code>ratio</code>/<code>side</code> when <code>panel</code> is set. Laura returns <code>error</code> for the shell, for an id with no pane, and while the pane has an unsubmitted inline review or unsaved Neovim edits.</dd>
<dt><code>edit</code> · boolean · <em>default: <code>false</code></em></dt>
<dd>Run Neovim on the file in an editor pane. Never moves focus, whatever <code>focus</code> says. With <code>panel</code> on the same file, attaches Neovim in place and keeps the pane's threads. Returns <code>error</code> with <code>highlight</code> or <code>diff</code>, which editor panes don't show, and with the reason when editor panes are off (see <a href="cli.md#editor-panes">Editor panes</a>).</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "open",
  "path": "spec.md",
  "split": null,
  "dir": null,
  "ratio": null,
  "side": null,
  "focus": true,
  "dry_run": false,
  "highlight": null,
  "diff": false,
  "panel": null,
  "edit": false
}
</pre>

<strong>Response</strong> · <code>opened</code>
<pre>
{
  "type": "opened",
  "pane": 1,
  "warnings": []
}
</pre>

</td>
</tr>
</table>

`opened` holds the new pane id, which `laura open` prints, and a list of warnings. Laura still opens the pane when it returns a warning. Laura returns these as warnings, not errors:

- `diff` when there is nothing to diff (`no changes vs HEAD — nothing to diff`).
- `highlight` when the lines show nothing, with the text in the [agent reference](agent-reference.md#highlight-a-section-for-the-user).
- ``already open in pane #N — use `laura open <url> --panel N` `` when the URL is already open in browser pane N.
- `already open in pane #N` when the file is already open in pane N, including on a `panel` replace. The warning ends with `, which has an unsubmitted inline review` when pane N has one, and reads `already open in editor pane #N` when pane N is an editor pane without one.

With `dry_run`, Laura returns a `report` instead of `opened`.

**Inference.** When `dir`, `ratio`, `side`, and `split` are all absent, Laura picks the split. Laura splits the newest pane and alternates the orientation by depth (a dwindle), so repeated bare opens each split off the newest pane. Laura sizes the new pane as follows:

- In a side-by-side split, the new pane gets 50%.
- In a stacked split, the new pane gets the rows of its file, up to 50%.
- With `follow`, `edit` or `diff`, or for an HTML page or a markdown file in the web app, the new pane gets 50%.

When the newest pane has no room, Laura splits the focused pane in half, or the first other pane while the shell has the focus, so that the shell keeps its width.

Setting any one of those fields turns inference off. When a split would shrink a pane below the minimum size Laura can render, Laura returns `error`.

### `close`

Close a pane, or close every pane and return the workspace to shell-only.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>pane</code> · integer · <em>default: focused pane</em></dt>
<dd>Pane to remove.</dd>
<dt><code>all</code> · boolean · <em>default: <code>false</code></em></dt>
<dd>Return the workspace to shell-only.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "close",
  "pane": null,
  "all": false
}
</pre>

<strong>Response</strong> · <code>ok</code> | <code>error</code>
<pre>
{
  "type": "ok"
}
</pre>

</td>
</tr>
</table>

Laura never closes the shell (pane `0`). Laura returns `error` when the pane has an unsubmitted inline review or unsaved Neovim edits. With `all`, Laura returns `error` and closes nothing when any pane has either.

### `focus`

Focus a pane by id.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>pane</code> · integer · <strong>required</strong></dt>
<dd>Pane to focus.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "focus",
  "pane": 1
}
</pre>

<strong>Response</strong> · <code>ok</code>
<pre>
{
  "type": "ok"
}
</pre>

</td>
</tr>
</table>

### `highlight`

Highlight a range of lines in a pane and scroll the lines into view. In a browser pane, highlight the element that a CSS selector finds.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>pane</code> · integer · <em>default: focused pane</em></dt>
<dd>Pane to highlight.</dd>
<dt><code>range</code> · [int, int] · <em>default: <code>null</code></em></dt>
<dd>Lines <code>[start, end]</code>, 1-based inclusive, in a file pane.</dd>
<dt><code>selector</code> · string · <em>default: <code>null</code></em></dt>
<dd>CSS selector of an element on the page that a browser pane shows. With no <code>range</code> and no <code>selector</code>, Laura clears the pane's highlight.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "highlight",
  "pane": null,
  "range": [40, 52]
}
</pre>

<strong>Browser pane</strong>
<pre>
{
  "type": "highlight",
  "pane": 2,
  "selector": "main > h1"
}
</pre>

<strong>Clear</strong> · <code>range: null</code>
<pre>
{
  "type": "highlight",
  "pane": null,
  "range": null
}
</pre>

<strong>Response</strong> · <code>ok</code> | <code>warning</code> | <code>error</code>
<pre>
{
  "type": "ok"
}
{
  "type": "warning",
  "message": "pane #2 is paused — …"
}
</pre>

</td>
</tr>
</table>

On a frozen pane, Laura returns `error` for a `range` but still clears the highlight for `range: null`. On an editor pane, Laura returns `error` for both, so annotate the lines with [`comment`](#comment) instead.

On a paused pane, Laura highlights the `range` and returns `warning`, because the user doesn't see new output in the pane: `pane #N is paused — the user doesn't see new output, so Laura highlights the content that the pane holds`. `laura highlight` prints the warning and exits 0.

Line numbers are the file's source lines, matching the gutter and the inline review's `L<n>`. In markdown, Laura maps source lines to rows as the [agent reference](agent-reference.md#highlight-a-section-for-the-user) describes, with the error that Laura returns when the `range` shows nothing.

The highlight stays until one of these happens:

- The agent sets a new highlight or clears it (no `range` and no `selector`).
- The user presses `h` on the focused pane.
- The agent turns the file pane into an editor pane (`open --edit` on the same file).
- The markdown file reloads, and the highlighted lines no longer show anything.

Moving focus or the cursor doesn't change the highlight. Laura clamps out-of-range lines to the file, including after a reload that shortens the file. Clearing the highlight doesn't move the cursor or scroll the pane.

A file pane takes a `range` and a browser pane takes a `selector`. Laura returns `error` for the other one, and for a selector that matches no element. [Browser panes](cli.md#browser-panes) lists each error.

### `diffview`

Toggle a pane's inline diff view against git `HEAD`.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>pane</code> · integer · <em>default: focused pane</em></dt>
<dd>Pane to toggle.</dd>
<dt><code>on</code> · boolean | null · <em>default: <code>null</code></em></dt>
<dd><code>null</code> to toggle, <code>true</code>/<code>false</code> to set.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "diffview",
  "pane": null,
  "on": null
}
</pre>

<strong>Response</strong> · <code>ok</code> | <code>error</code>
<pre>
{
  "type": "ok"
}
{
  "type": "error",
  "message": "nothing to diff"
}
</pre>

</td>
</tr>
</table>

Laura returns `error` when there is nothing to diff (`git` isn't installed, or the file is clean or untracked). Laura also returns `error` on an editor pane, so annotate the lines with [`comment`](#comment) instead.

### `comment`

Annotate a line: start a thread on the line, or add a reply to the user's thread there. In a browser pane, annotate the element that a CSS selector finds. When the user presses `Shift+S`, Laura submits every thread as one inline review and clears the pane's threads. Laura returns `error` for an empty or absent `body`.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>pane</code> · integer · <em>default: focused pane</em></dt>
<dd>Pane to comment on.</dd>
<dt><code>line</code> · integer · <em>default: <code>null</code></em></dt>
<dd>1-based source line of the thread (same mapping as <code>highlight</code>), in a file pane.</dd>
<dt><code>selector</code> · string · <em>default: <code>null</code></em></dt>
<dd>CSS selector of an element on the page that a browser pane shows. A file pane takes a <code>line</code> and a browser pane takes a <code>selector</code>. Laura returns <code>error</code> for the other one, as <a href="cli.md#browser-panes">Browser panes</a> lists.</dd>
<dt><code>body</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>Comment text. Starts a thread or appends a reply. An empty or absent body returns <code>error</code>.</dd>
<dt><code>author</code> · string | null · <em>default: session agent</em></dt>
<dd>Attribution label for the comment. When omitted, defaults to the session's <code>ready --agent</code> name, falling back to <code>agent</code> if the workspace was never readied.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "comment",
  "pane": null,
  "line": 42,
  "body": "handled — see the retry loop",
  "author": "agent"
}
</pre>

<strong>Browser pane</strong>
<pre>
{
  "type": "comment",
  "pane": 2,
  "selector": "#email",
  "body": "Add a label to this field"
}
</pre>

<strong>Response</strong> · <code>ok</code> | <code>error</code>
<pre>
{
  "type": "ok"
}
{
  "type": "error",
  "message": "no pane #3"
}
</pre>

</td>
</tr>
</table>

### `layout`

Return the current layout without changing anything.

<table class="proto">
<tr>
<td valign="top">

<em>No parameters.</em>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "layout"
}
</pre>

<strong>Response</strong> · <code>report</code>
<pre>
{
  "type": "report",
  "area": {},
  "panes": [
    {
      "id": 0,
      "kind": "pty",
      "rect": {},
      "overflow_rows": 0,
      "clipped": false
    }
  ]
}
</pre>

</td>
</tr>
</table>

The report has one entry per pane, with `rect`, `content_rows`, `visible_rows`, `overflow_rows`, and `clipped`, so a client can check whether the content overflows the pane. In the web app, a pane's border takes three rows, so `visible_rows` is the pane's height minus three. For the shell in the web app, `visible_rows` is the shell's row count, the same as `stty size` prints. `kind` is `pty` (the shell), `panel` (a file pane), `editor` (an editor pane, with its `path`), or `browser` (a browser pane, with its URL as `path` and the page's `title`). A pane that the user paused also has `"paused": true`. A pane that a line the user [dragged](navigation.md#resize-panes) sizes also has `"pinned": true`: an `open` doesn't move that line, and `--ratio` sizes only the new split. Editor panes and browser panes report `content_rows: null`, because Neovim and Laura's browser size their own content.

In the web app, the shell starts at the left of `area`. While no other pane is open, the shell's `rect` is the left 40% of `area`, and an `open` without split flags gives the new pane the right 60%.

While the user [collapsed](navigation.md#collapse-the-shell) the shell in the web app, the shell also has `"collapsed": true`, and the shell's `rect` is the whole `area`, because the user doesn't see the shell. The other panes tile the whole `area` without the shell. In this state, a split of the shell splits the first other pane instead, so an `open` with `split: 0` or with the shell focused tiles the panes that the user sees. With no other pane open, the first pane takes the whole `area`.

An `open` with `focus` moves the focus to the new pane, except while the shell has the focus and the user sees it: then the focus stays in the shell, in the web app and the TUI.

### `ready`

Mark the workspace as hosting an agent, which enables commenting and submitting (see [In-process interactions](#in-process-interactions)).

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>session</code> · string | null · <em>default: <code>laura-&lt;pid&gt;-&lt;n&gt;</code></em></dt>
<dd>Names the journal session.</dd>
<dt><code>agent</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>Attributes journal events, and the agent's comments, to this name.</dd>
<dt><code>title</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>Sets the session label: a short name for the task, such as <code>Flat elevation profile</code>.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "ready",
  "session": "demo",
  "agent": "claude",
  "title": "Flat elevation profile"
}
</pre>

<strong>Response</strong> · <code>ready</code>
<pre>
{
  "type": "ready",
  "journal": "~/.laura/sessions/&lt;session&gt;.ndjson",
  "experimental": ["editor"],
  "web_app": true,
  "browser_url": "http://127.0.0.1:&lt;port&gt;",
  "layout": { "area": {}, "panes": [ … ] }
}
</pre>

</td>
</tr>
</table>

`journal` is the path to the session's journal. `experimental` lists the experimental features enabled in the workspace (`editor`: editor panes; see the [CLI reference](cli.md#experimental-features)), and is empty when none are enabled. `web_app` is `true` when the user uses the web app, and `false` in the TUI. `browser_url` is the shell's `LAURA_BROWSER_URL`, where the agent's browser tools connect to Laura's browser (see [Work on a page with the agent](workspace.md#work-on-a-page-with-the-agent)). `browser_url` is set only when the web app runs and Laura found Chrome or Edge, and is `null` otherwise. `layout` is the same report that [`layout`](#layout) returns. `layout` is `null` when the running Laura is older than the `laura` CLI and doesn't send the field.

A `ready` without `title`, or with a blank `title`, keeps the workspace's session label. Laura removes the spaces at the start and end of `title`. A `ready` without `agent` for the same `session` keeps the session's agent name. A `ready` with a new `session` starts a new journal, and Laura writes the later events to the new journal. After a context clear, Laura starts the new chat's session itself (see [`hook`](#hook)). The new chat's `ready` with that `session` keeps the journal and its says, as for any `ready` with the same `session`.

### `say`

Say something to the user. Laura journals the text as a `say` event, and the web app shows the text in the shell button (see [The shell button](navigation.md#the-shell-button)). The TUI shows the first line of the text as a notice.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>body</code> · string · <strong>required</strong></dt>
<dd>The text, in markdown.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "say",
  "body": "The tests pass. Look at the retry in pane #2."
}
</pre>

<strong>Response</strong> · <code>ok</code>
<pre>
{
  "type": "ok"
}
</pre>

</td>
</tr>
</table>

A blank `body` returns the error `laura say needs a body`.

### `hook`

Report a Claude Code hook. The `laura` plugin's hooks run `laura hook`, which sends this message. Laura answers `hook` at once, also while the user types a comment or a review body, because Claude Code waits for the hook to exit.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>event</code> · string · <strong>required</strong></dt>
<dd>The hook's <code>hook_event_name</code>, such as <code>PermissionRequest</code>.</dd>
<dt><code>session</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>The hook's <code>session_id</code>.</dd>
<dt><code>source</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>The hook's <code>source</code>: for <code>SessionStart</code>, why Claude Code started the session, such as <code>clear</code>.</dd>
<dt><code>reason</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>The hook's <code>reason</code>: for <code>SessionEnd</code>, why the session ended, such as <code>clear</code>.</dd>
<dt><code>call</code> · integer | null · <em>default: <code>null</code></em></dt>
<dd>A hash of the tool call (the hook's <code>tool_name</code> and <code>tool_input</code>) or of the question (its <code>mcp_server_name</code> and <code>elicitation_id</code>) that the hook is about. <code>laura hook</code> sends <code>null</code> for a hook about no tool or question.</dd>
<dt><code>text</code> · string | null · <em>default: <code>null</code></em></dt>
<dd>For <code>UserPromptSubmit</code>, the user's prompt (the hook's <code>prompt</code>). For <code>Stop</code>, the agent's response (its <code>last_assistant_message</code>). For <code>PreToolUse</code>, <code>PostToolUse</code> and <code>PostToolUseFailure</code>, a label of the tool call: the tool's name without an MCP server's <code>mcp__&lt;server&gt;__</code> prefix, and the first line of its command, the name of its file, its URL, query, pattern, skill or description, at most 80 characters. <code>laura hook</code> sends <code>null</code> for another hook.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "hook",
  "event": "PermissionRequest",
  "session": "&lt;session id&gt;",
  "call": 1234567890
}
</pre>

<strong>Response</strong> · <code>ok</code>, or <code>ready</code> (as for <a href="#ready"><code>ready</code></a>) when Laura starts the new chat's session after a context clear
<pre>
{
  "type": "ok"
}
</pre>

</td>
</tr>
</table>

Laura keeps the agent's turn from the hooks, and uses the turn only for what the user sees: the [shell button](navigation.md#the-shell-button), the workspace's [wait](workspace.md#know-when-the-agent-waits) while a permission prompt or a question waits, and the hold on an inline review or a reply while a permission prompt waits (see [Notices](navigation.md#notices)). Laura never answers a prompt. Laura takes a `hook` only from the agent's session: the `session` of the latest [`ready`](#ready), or of the chat that Laura started after a context clear. A `claude` that the agent runs in the shell doesn't change the turn.

Laura journals the agent's chat from the hooks of the agent's session:

- Each `UserPromptSubmit` adds a [`prompt` event](cli.md#journal) with its `text`. Laura adds no `prompt` for a block that Laura wrote into the chat, an inline review or a reply, because Laura journals each of them as its own event. Laura also adds no `prompt` for Claude Code's `<task-notification>`.
- Each `Stop` with a `text` adds a `response` event.
- A new chat's first prompt comes before the agent's `ready`. Laura keeps the latest prompt from another session, and journals it after the `ready` event when a `ready` names that session. Each `ready` drops the prompt that Laura keeps.

Laura journals no other event for a `hook`.

| `event` | The agent's turn |
|---|---|
| `PermissionRequest`, `Elicitation` | asks: a permission prompt or a question waits in the shell |
| `UserPromptSubmit`, `ElicitationResult` | works |
| `PostToolUse`, `PostToolUseFailure` | works. After a prompt, the shell button shows the ended call's label (`text`) until the next `PreToolUse` or the turn's end. Another call's end keeps the label. |
| `PreToolUse` | works, with the tool's label (`text`) on the shell button until the next `PreToolUse` or the turn's end |
| `Stop` | waits at its prompt |
| `Interrupt`, `StopFailure` | ended with no response: the user interrupted the turn, or an API error ended it. The workspace [waits](workspace.md#know-when-the-agent-waits) for the user's next prompt. |
| `SessionEnd` | Laura can't tell: the agent CLI ended |
| `SessionStart` with `source` `clear` | Laura can't tell until the next hook: Laura starts the new chat's session |

While a prompt waits, only a `PostToolUse`, `PostToolUseFailure` or `ElicitationResult` with the prompt's `call` ends the prompt: the agent can run another tool at the same time, and its `PreToolUse` keeps the prompt. `UserPromptSubmit`, `Stop`, `SessionEnd` and the user's answer in the shell also end the prompt.

Laura can't see the prompt: `Enter` between the questions of a menu, or a digit in a prompt's text field, makes the turn unknown while the prompt still shows.

Laura ignores any other `event`. No hook comes after the user answers a prompt with `Esc` or "No", so the user's keystrokes in the shell also move the turn:

- `Esc` ends the turn with no response, as `Interrupt` does. Claude Code sends `Interrupt` from v2.1.335.
- `Enter`, a digit or `Ctrl+C` at a prompt, and `Ctrl+C` during a turn, make the turn unknown until the next hook.

A `ready` with a new `session` also makes the turn unknown until the next hook.

After `/clear`, or after the user approves a plan with "Yes, clear context", Claude Code goes on in a new session. Its `SessionStart` hook comes with `source` `clear` and the new `session`. While the agent's chat runs, Laura then starts the new chat's session:

- Laura does what a `ready` with the new `session`, the old chat's agent name and the workspace's session label does: Laura starts a new journal with no say, and the turn is unknown until the next hook.
- Laura takes the hooks of the new chat, and ignores the hooks of the old chat.
- Laura answers with `ready` for the new chat, and `laura hook` prints a paragraph that tells the new chat that it runs in Laura, then the JSON that `laura ready` prints for the new chat.
- The old chat's `SessionEnd` can come before or after the new chat's `SessionStart`. Before it, `SessionEnd` makes the turn unknown until the next hook. After it, Laura ignores the old chat's `SessionEnd`.
- A `SessionStart` with another `source`, such as `startup`, `resume` or `compact`, changes nothing.

After the agent's `SessionEnd` with another `reason`, such as when the agent CLI exits, a clear in another chat changes nothing. Laura starts a session on a clear again after the next hook from the agent's chat, such as when the user resumes the agent's chat, or after the next `ready`.

### `update`

Reserved for asking a file pane to reload. The `laura` CLI doesn't send `update` yet, and Laura answers it with `ok`.

<table class="proto">
<tr>
<td valign="top">

<dl>
<dt><code>path</code> · string · <strong>required</strong></dt>
<dd>File whose pane to reload.</dd>
</dl>

</td>
<td valign="top">

<strong>Request</strong>
<pre>
{
  "type": "update",
  "path": "spec.md"
}
</pre>

</td>
</tr>
</table>

## In-process interactions

Laura handles the user's keystrokes inside the Laura process, which already holds the layout, so in-process interactions never use the socket. The in-process interactions are:

- comment (`c`), collapse/expand threads (`r`), jump to the next/prev thread (`n`/`N`), submit (`Shift+S`), and refresh (`Ctrl+R`)
- focus (`Ctrl+P`), scrolling, diff toggle (`d`), and pause/resume a tail pane (`p`)

See [Navigating the workspace](navigation.md) for the keystrokes for all interactions.

The user's actions in the [workspace](workspace.md) aren't protocol messages, and the agent can't send them.

Until the workspace receives a `ready` message, the user can't comment or submit an inline review.