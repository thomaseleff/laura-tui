# Laura

See [README.md](README.md) for what Laura is and how to run it, and [docs/](docs/) for the protocol, CLI, and design rationale.

## Coding

Standard Rust, plus the organization rules below. Public names and signatures follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/naming.html) (`as_`/`to_`/`into_`, no `get_` prefix, `new` for constructors).

- **Format:** `cargo fmt` — default rustfmt, no custom `rustfmt.toml` unless a real need appears.
- **Lint:** `cargo clippy --all-targets -- -D warnings` must pass. Fix lints, don't `#[allow]` them without a one-line reason on the attribute.
- **Edition:** latest stable (2024). Toolchain pinned in `rust-toolchain.toml`.
- **Errors:** `anyhow` at binary boundaries. In the library, an error a caller branches on is a variant of its module's `Error` enum (`thiserror`, as `tab::Error`); never compare error text. `Result<_, String>` is only for text Laura shows as is, to the user or the agent. No `.unwrap()`/`.expect()` in code that handles runtime input (PTY bytes, socket messages, files) — reserve them for invariants that can't fail, with the reason in the `.expect()` string.
- **Logs:** every connection, process and message at a socket or process boundary leaves a `tracing` event (`log.rs`), and no error there is dropped without one: a `let _ =` names in a comment why its error can't matter. Each event goes at the level that [docs/cli.md](docs/cli.md#logs) gives it, and holds no payload or token. Start a thread with `log::spawn`, so its events name it.
- **Comments/docstrings:** terse; explain *why*, not *what*. Match the surrounding file's density.
- **Events from two sources:** don't depend on the order in which events from two sources come, such as Chrome's events and a page's report, or a `layout` and a `rows` frame. Key the state to an identity, such as a pane's id. Don't tell events apart with a time window; wait for a reply (#205).

### Code organization

Laura's modules sit in four layers. A module uses its own layer and the layers below it, never a layer above.

1. **Front-ends:** the web app (`web/`, its client in `web/client/`, its rules in [`src/web/AGENTS.md`](src/web/AGENTS.md)), the TUI (`tui.rs`, `mouse.rs`, `keys.rs`), the Laura server (`serve.rs`, `shortcut.rs`), and `view.rs`, which both front-ends share.
2. **Workspace:** `tab/`, `layout.rs`, `journal.rs`.
3. **Panes:** the shell (`pty.rs`), file panes (`panel/`), browser panes (`browser.rs`, `cdp_proxy.rs`), editor panes (`editor.rs`).
4. **Leaves:** `protocol.rs`, `settings.rs`, `http.rs` (HTTP, tokens, origin checks, URL encoding, polling websockets), `platform.rs` (Laura's folders, private files, the user's browser opener), `log.rs` (Laura's log: its folder, filter and old files).

These rules hold for the Rust and for the web client:

- **One rule, one place.** A rule both front-ends follow is a function in the domain that owns the state (`panel`, `tab`), and both front-ends call it. The web client gets the result in a frame, and only measures and paints. A derived condition is one method (`Tab::collapsed`), never an inline copy.
- **State behind its owner.** New state is a field on the struct that owns it, read and changed through that struct's methods. Don't add a public field that a front-end reads. Don't add another map keyed by `PaneId` beside `panels`, `editors` and `browsers`: put per-pane state on the pane.
- **Kinds are enums.** A new kind or mode is an enum variant, not a `bool` (`Panel`'s `tail`, `browser` and `diff_view` are the pattern to retire).
- **Small units.** A function does one step. A `match` over messages or actions calls one function per arm. A function past about 80 lines, or a file past about 1,500, splits along a seam the code already has.
- **Smallest visibility.** `pub` only for what the binary or the tests use; `pub(crate)` or `pub(super)` otherwise.
- **A module says what it owns.** Each module opens with a `//!` paragraph in the glossary's terms, and `src/lib.rs` lists each module in one line.
- **The web client reports to Laura.** Strings go in through `esc`. A focus move or keystroke the client handles alone still tells the server, because the focus and the wait live in `tab`.
- **No abstraction ahead of the second caller.**

### Where knowledge goes

A fact goes in the first place that can hold it:

1. The code: a type, a name, a `//!` paragraph.
2. A test.
3. This `AGENTS.md`.
4. A domain's `AGENTS.md` (today only [`src/web/AGENTS.md`](src/web/AGENTS.md)), only for a miss that reviews find twice.

## Issues

An issue holds one change that one PR can close. Before you open an issue, search the open issues: `gh issue list --search "<file or symbol>"`. Add to an issue that already covers the change.

- **Title:** Write one sentence that tells what the user sees now, or what changes for the user, for example `A second F12 scrolls an HTML page pane back to its cursor`.
  - Use the rules for a PR title: no issue number, no prefix such as `bug:`, no period at the end.
  - Do not use a title that tells about the work, such as `Fix the drawer` or `Refactor browser.rs`.
- **Body:** Write these sections in this order, with the Writing rules and the Glossary:
  - `## Problem`: what happens now. For a bug, give the steps, the result and the expected result.
  - `## Direction`: the change you propose, if you know it. Name what is out of scope.
  - `## Done when`: each check that a PR must pass to close the issue, such as a test or a doc change.
  - The last line tells where the issue came from, for example `Found in the final review of #318 (finding 01M96AEQDPA0).`
- **Code:** Point at code as `file` → `symbol`, not as `file:line`. Line numbers change when the code changes.
- **Labels:** Add one type label and each area label that applies. `gh label list` shows each label with its meaning.
  - Type: `bug`, `enhancement`, `documentation`, `cleanup`, `test gap`, `flaky test`.
  - Area: `web app`, `tui`, `browser pane`, `file pane`, `shell`, `laura server`, `logs`, `windows`, `macos`, `motions`.
  - Status: `deferred`, `experimental`.
  - For a test that fails at random (see Testing), add `flaky test` and the OS label, and add the link to each failed run as a comment.
- **Keep the body current:** When a comment or a decision changes the scope, edit the body with `gh issue edit <n> --body-file <file>`. The body holds the whole *Done when*, so a reader does not need to read the comments.
- **Merge:** When another issue takes the scope, move the scope into the body of that issue. Then close the issue with `gh issue close <n> --reason "not planned" --comment "Merged into #<m>."`.

## Commits & PRs

The repository uses squash merge only. GitHub merges each PR into `main` as one commit. The PR title becomes the subject of that commit. The PR body becomes the message of that commit.

- **Commits** on a branch: Put the issue number in the subject, for example `Horizontal scroll for pre-formatted content (#25)`. This links the commit to the issue. It does not close the issue.
- **PR title:** Write the title as the subject of the squash commit.
  - Write one sentence that tells what changes for the user, for example `Esc turns off comment mode from any pane but a terminal`.
  - Keep the title to 64 characters or fewer. GitHub adds the PR number to the end of the subject, for example ` (#131)`.
  - Do not put the issue number in the title. Do not use a prefix such as `feat:` or `fix:`. Do not put a period at the end.
  - Do not use a title that tells about the work, such as `Address review feedback` or `Fix #130`.
  - If the scope of the PR changes, change the title with `gh pr edit <n> --title "…"`.
- **PR body:** Write the body as the message of the squash commit.
  - Close the issue with a keyword in the body: `Closes #25` (or `Fixes` / `Resolves`). GitHub closes the issue when it merges the PR. Do not close the issue manually.
  - Tell what changed and why. Do not copy the list of the branch commits into the body.
  - If you push commits that change the result, update the body with `gh pr edit <n> --body-file <file>`.
- **Merge:** Use `gh pr merge <n> --squash`. GitHub does not allow a merge commit or a rebase merge.

## Testing

**Integration tests only — exercise Laura as a user (or the agent) actually would.** No per-function unit test suites.

- Tests live in `tests/`, drive the real public surface: the `laura` CLI binary and the per-tab socket protocol. Use `assert_cmd` + `tempfile` to run the binary and inspect its effects.
- Each test maps to a workstream's **Done when**, not to a function. "Feed an `open` message → pane state holds the file's content" — through the protocol, not by calling an internal fn.
- The TUI render loop can't be driven interactively in CI: assert on **state** (app state after a message, pane content, socket round-trip) rather than pixels.
- A client test (`tests/client.rs`) drives the real web app in Chrome, as the user does, so it is an integration test.
- **The one exception** — pure logic a user can't reach through the CLI (DSR handshake reply from a byte stream, review-payload assembly, NDJSON framing). Test it through the smallest public entry point that reaches it; only if there's genuinely no such surface, a `#[cfg(test)]` check next to the code. Prefer exposing the seam over reaching into privates.

Run before calling anything done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo nextest run && cargo test --doc`.

- [nextest](https://nexte.st) runs each test in its own process and all the test binaries at once. Install it with `cargo install cargo-nextest --locked`.
- `.config/nextest.toml` puts the crates that start Laura's browser in the `chrome` group, which runs at most 2 Chromes at once. Add a new browser test crate to that group's filter; `chrome()` fails a test outside the group.
- `cargo test` still works, one binary after another.
- A pull request runs the whole suite on Ubuntu, and one `os` job on macOS and Windows, with only the tests that depend on the OS. A new push to a pull request cancels the older push's run. A push to `main` runs the whole suite on each OS. To run the whole suite on each OS for a branch, run `gh workflow run test.yml --ref <branch>`.
  - The `os` job runs each test binary that `OS_NEUTRAL` in [`.github/workflows/test.yml`](.github/workflows/test.yml) doesn't name, and the tests in the `os` module of each binary that it names.
  - In a binary that `OS_NEUTRAL` names, put a test in the binary's top-level `os` module when it tests behavior that differs by OS: Laura's folders or the temp folder, a path or a symlink on disk, a process (also `laura` itself, started end to end), the shell's size or bytes, a socket, the clipboard, or a module's OS branch (the browser's process tree and profile in `browser.rs`, `platform.rs`, `http.rs`, …). A test that only passes through the shell and the socket that every test starts stays out of `os`.
  - Add a binary to `OS_NEUTRAL` only after you read each of its tests, and move its OS tests into `os` in the same commit.

**A test that fails at random** has a cause, and the fix removes that cause. Do not add a retry or a longer deadline.

Do these steps only when a test fails at random: the test failed and then passed on the same code, or a failed test also fails at random on `main`. A new or changed test that passes needs only the check suite above, with no repeated runs.

- When a test fails in CI, read its output first: the job's log prints it, and a failed or cancelled job keeps it in the `junit-<os>-<tests>` artifact (`gh run download <id>`). A failed test prints its records: Laura's events in the test's process (with the type of each target that Chrome creates), then each file in its log folder (`common::log_dir`: each `laura` child's log and stderr, and Chrome's log), the page's load, what Chrome reports on the page's network (`Network` in `tests/common/client.rs`), the page's errors and last events (`Client`), the browser's processes with their CPU time (`Client`), on Windows the host's TCP connections on 127.0.0.1 by state and process (`Client`), and the last frames the rig read (`Rig`). The artifact keeps the whole log folders in `target/tmp/logs/`, and for a failed client test Chrome's network log in the `net/` folder of its log folder (`NetLog` in `tests/common/client.rs`): each socket and request of Chrome's. Add the run's link and the test's records to the test's issue, or open one.
- Then look for the test in the failed runs on `main`, where macOS and Windows run the whole suite, and on other branches (`gh run list --status failure`, then `gh run view <id> --log-failed`). A failure that is already there is not caused by your change, but you still fix it or open an issue for it.
- Find the cause with a record that the page or the test writes when the event occurs. A failed client test prints the page's last events (`INIT` in `tests/common/client.rs`): read them first. Add a record only for an event that they do not show, for example a listener or a wrapper in `INIT`. Do not add an `eval` before the step that fails: each extra round trip changes the timing, and the failure goes away.
- Prove the fix: the test fails with the fix removed, and passes with it. A test that passes alone can fail under the full suite's load, so repeat the whole test binary with `cargo nextest run --stress-count 10 -E 'binary(=<test binary>)'`: nextest runs the binary's tests at once, 10 times, and stops at the first failure with its output (the client rules are in [`src/web/AGENTS.md`](src/web/AGENTS.md), Waits). Repeat the whole binary: a run of one test costs as much, and shows a rare failure less often. To prove a fix on an OS you don't have, push the branch, then run the full test matrix with `gh workflow run test.yml --ref <branch>`.

**Manual runs.** `tmp/` is gitignored scratch for manual checks. Build a binary to run by hand with `CARGO_TARGET_DIR=tmp/target cargo build`, so a Laura running from `target/` doesn't lock the build.

**Tools.** These tools are installed for checks by hand:

- **The build:** start a workspace that runs the branch with `PATH="$PWD/tmp/target/debug:$PATH" tmp/target/debug/laura --port 0`. With the build first on `PATH`, each `laura` command in that workspace's shell runs the build too.
- **tmux:** run a program in a terminal that you type into and read: `tmux new -d -s live '<cmd>'`, `tmux send-keys -t live '<keys>' Enter`, `tmux capture-pane -p -t live`.
- **uv:** run a Python tool with `uvx`, never with `python`, `pip` or a venv. `uvx zensical==0.1.1 serve` serves the docs site at `http://localhost:8000`, at the version that `.github/workflows/docs.yml` pins.
- **chrome-devtools (MCP):** click, type, read the console and take a screenshot on a browser pane's page. Wait for the shell's prompt before you type into a shell, or the shell drops the first keystrokes.
- **nvim:** run editor panes, with `LAURA_EXPERIMENTAL_EDITOR=1` set before Laura starts.

## Implementation requirements

Implementation should always be comprehensive of code, tests, docs and skills, and should leave the code it touches up to the Coding rules.

- **Code** — the feature itself.
- **Cleanup** — bring what you touch up to the rules in Coding and Code organization. What you touch is each function you change and each module you add code to.
  - Fix that function or that addition, not the whole file: extract the `match` arm you change, type the error you branch on, put the state you add behind a method. A new rule follows "One rule, one place" from the start.
  - A cleanup doesn't change behavior. It goes in its own commit before the feature commit, and the tests pass on it unchanged.
  - If a cleanup would reach into another domain, or grow larger than the change itself, open an issue for it instead and name the issue in the PR body.
  - The PR body names each cleanup in one line.
- **Tests** — integration coverage per the workstream's *Done when* (see Testing).
- **Docs** — `README.md` + `docs/` reflect the new verbs, flags, protocol messages, keybindings.
- **Skills** — `plugins/laura/skills/` teach the agent the new surface. Revise `skills/demo/` when the demo must show a new user-facing capability. Record a demo (`/record-demo`) only when the user asks. A change to `skills/demo/` is not a request to record the README demo. The user asks for the video after the feature works.

New CLI verb, protocol message, keybinding, or journal event field → assume all four apply and say so if you're skipping one. Docs and skills drift silently otherwise: nothing fails to compile when they fall behind.

## Writing

For prose in `README.md`, `docs/`, and skills.

- **Name the actor.** Laura, the user, or the agent is the subject of each sentence. A pane, keystroke, file, command, gerund phrase or page doesn't act.
- **Use plain, literal verbs.** Say what happens ("returns an error", "shows a notice"), never "refused" or a figurative verb.
- **Repeat the noun** instead of "it" when the reader could lose track of the subject.
- **Write complete sentences** in a calm, direct voice. Use the imperative for instructions.
- **Write for someone new to Laura.** Describe what the user sees, with no internals or jargon.
- **Lead with what it is and what to do, then how.** Use numbered steps for setup.
- **One idea per paragraph.** Split a dense paragraph into a list.
- **Document each fact in one place.** Elsewhere, link to that place instead of repeating the fact. Each kind of fact has one place:
  - Keystrokes: `docs/navigation.md`. `docs/tui-navigation.md` and the skills link to it, and add only what differs.
  - CLI verbs and flags: `docs/cli.md`.
  - Protocol messages: `docs/protocol.md`.
  - Notice texts: a `const` in the module that shows the notice (`tab/`, `browser.rs`, `editor.rs`, `view.rs`), quoted once in `docs/navigation.md`.
- **Use the glossary terms exactly.** When citing an error or notice, copy its exact text.
- **Experimental means early, not unsafe.** Describe an experimental feature as a minimal implementation of a pattern that's still evolving, not as a warning.

### User-facing docs

Add these style rules when you write text that introduces or teaches Laura: `README.md`, `docs/index.md`, `docs/about.md`, `docs/tutorial.md`, `docs/workspace.md`, and the introduction of each reference page. Use `docs/about.md` as an example of the style.

- **Use the verb form that fits the action:**
  - Use "can" for an action that the user or the agent can choose.
  - Use "will" for an action that follows from another action.
  - Use the simple present for an action that Laura does, for example "Laura records".
- **Join related actions in one sentence.** Use the "-ing" form after a colon, for example "Your agent will build the workspace around the task: opening files in panes, and closing the panes that you no longer need."
- **Use contrast words when you compare two things**, for example "Unlike in a terminal multiplexer," or "Instead of switching to a separate review tool,".
- **Use the glossary term when you point at a part of Laura**, for example "within the workspace". Explain the term in a few words where you use the term for the first time.
- **Use a part of Laura as the subject when you tell its state**, for example "A workspace starts with only the shell." This rule is an exception to **Name the actor**.
- **Use the plural for more than one**, for example "run multiple workspaces".
- **Keep each preposition with its object**, for example "the folder in which Laura started".
- **Use a professional tone.** Write in the literal words of a technical guide.

## Glossary

The following glossary defines the vocabulary for Laura's components and interactions.

| Use | Meaning | Never |
|---|---|---|
| **pane** | A part of the tab's split tree that shows one shell, file or page. | tile, window |
| **pane header** | The top bar of a pane in the web app, with the pane's name, state and buttons. | title bar, toolbar |
| **pane selector** | The list above the spotlight in the web app (`Ctrl+P` or the search field), which finds a pane by file name or pane id, a file in the workspace's folder, or a workspace by session label or folder. | popup, palette |
| **spotlight** | The white bar below the panes in the web app, with the bubble while the shell is collapsed, the search field and one tile per pane type. | dock, toolbar |
| **bubble** | The button at the left of the spotlight while the shell is collapsed, which opens the shell and shows the shell's name and one line of the agent's turn: `Waiting for you`, the tool at work or `Working…`, or the response's first line. | shell button, chip, pill |
| **search field** | The pane selector's input, in the spotlight. | find bar, search box |
| **pane type** | What a file pane or a browser pane shows, which gives its icon and its tile: doc (`.md`, `.markdown`, `.txt`), code, log (a tail pane or a `.log` file), page (an HTML page) or browser. | kind (in prose) |
| **tile** | A square in the spotlight for one pane type, which focuses its pane, or shows its tile menu when it holds two panes or more. | icon, chip |
| **tile menu** | The list above the tiles, at the spotlight's right end, for a tile of two panes or more, with each pane's name and id. | popup, dropdown |
| **shell** | A terminal running the shell or agent CLI, pane `0`. | PTY, PTY pane, shell pane |
| **collapse** (v.) | An action the user takes to hide the shell at the left of the web app, so the panes fill the workspace (``Ctrl+` ``). | minimize, drawer, dock |
| **start canvas** | The page the web app shows beside the open shell, or over the whole workspace while the shell is collapsed, while no other pane is open: the first steps until the user's first submitted inline review, then the project at a glance, or one line that asks the user to start. | welcome screen, empty state, canvas (alone) |
| **journal** | The record that Laura keeps of a session, under the agent's session id: the panes the agent opens, the lines it highlights, each submitted inline review, and each prompt and response in the chat. `laura journal` prints the journal. | log, transcript |
| **chat** | The agent's conversation, in the shell. | — |
| **prompt** | A message that the user sends to the agent in the chat. | message (alone) |
| **permission prompt** | A question in the shell in which the agent asks the user to allow a tool or to choose an option. | prompt (alone) |
| **response** | The agent's last message at the end of its turn in the chat, whose first line the bubble shows. | answer (n.), reply |
| **say** (n.) | A past session's `laura say`: a message that the agent sent with a command, which Laura no longer takes. | — |
| **file pane** | A pane rendering a file (`open`, `diff`). | panel, doc pane |
| **tail pane** | A file pane opened by `laura tail`. | log pane |
| **browser pane** | A pane showing a page from a URL through Laura's browser (`open <url>`). | web pane, browser tab, preview |
| **Laura's browser** | The headless Chrome or Edge that Laura starts for browser panes. | the pane browser, Chromium (unless naming Chromium itself) |
| **live badge** | The ● live mark in a browser pane's pane header, which shows the lag in ms when the stream falls behind. | latency badge, fps counter, cast badge |
| **editor pane** | A pane where the user edits a file in an editor, over its file pane (`open --edit`, experimental). | editor (alone), nvim pane, vim pane |
| **editor view** | An editor pane showing the editor, which takes the keystrokes (the default). | Neovim view, nvim mode |
| **file view** | An editor pane showing its file pane, flipped with `Ctrl+L`. | review view, review mode |
| **Neovim** | The editor that editor panes run today. Name it only for Neovim's own behavior (`:w`, its config, diagnostics, its file-changed prompt). | nvim (in prose) |
| **comment** (n., v.) | A single inline annotation on a pane, or an action the user takes (`c`). | note, annotation, mark up, in-line / in line comment |
| **annotate** (v.) | An action the agent takes when running `laura comment`. | note, annotation, mark up, in-line / in line comment |
| **comment mode** | In a file pane, on an HTML page or in a browser pane in the web app, a click picks a line or an element to comment on. | review mode, pick mode |
| **thread** | A set of inline comments on a single line of a pane. | comment thread, inline thread |
| **review body** | The text typed after `Shift+S` providing overall direction in the review. | overall comment, overall note |
| **inline review** | A pane's threads plus the review body, submitted into the chat as one `[laura review · pane #<id> · <path>]` block. | review (noun), inline file review |
| **review** (v.) | The action a user takes to provide inline feedback in a pane. | — |
| **submit** | Write the inline review into the chat (`Shift+S`). | ship, send, inject, land |
| **unsubmitted inline review** | An in-progress inline review on a pane. | unsubmitted comments, pending comments, open comments |
| **refresh** | To discard a pane's unsubmitted inline review and reload the file contents (`Ctrl+R`). | clear, reset |
| **reload** | A file pane re-reads the file contents when it changes on disk. | re-render, auto-update, catch up, live-watched |
| **frozen** / **freeze** | A file pane whose file changed on disk while it has an unsubmitted inline review. | paused, stale |
| **pause** / **paused** | A tail pane that the user stopped from reloading (`p`). | freeze, hold |
| **snapshot** | The content of a pane with an unsubmitted inline review. | reviewed content |
| **highlight** (n., v.) | Lines marked by `laura highlight`. | — |
| **theme** | Laura's colors and gutter in editor panes, chosen in the startup wizard. | look |
| **Laura** | A runtime for pair-programming with a coding agent. The agent and the user's local apps run inside Laura, and the user and the agent work together in a workspace, in the web app or the TUI. A workspace is one instance of Laura. | operating system, IDE, terminal (alone), API over the UI |
| **workspace** | The panes Laura shows, in the web app or the TUI. | — |
| **session label** | A short name for the task in a workspace, set by the agent with `laura ready --title`. | tab name, title (in prose) |
| **workspace switcher** | The session label and folder at the left of the web app's top bar, which lists the workspaces in a workspace's own browser tab. | dropdown, chips |
| **the Laura icon** | The icon that `laura --shortcut` writes on the desktop, in the Start Menu or in the app menu, which opens the Laura server. | launcher, shortcut (in prose) |
| **the Laura server** | The page at one fixed address (`laura --serve`) with the rail, the side nav and the workspaces: it lists the running workspaces, starts new ones and shows a workspace beside the rail. | hub, daemon |
| **rail** | The narrow bar at the left of the Laura server's page, with the Laura logo, the **Workspaces** tab, the magnifying glass for **Sessions**, **+** and the pin. | icon bar, sidebar |
| **side nav** | The list beside the rail of the running workspaces by folder, each with a dot that shows whether its agent waits or works, pinned beside the page or condensed to the rail. On **Sessions**, the list of the past sessions by folder, with **Search sessions** and the folder filter. | nav panel, sidebar |
| **Sessions** | The view of the Laura server's page that the magnifying glass on the rail shows: the sessions that the journals hold, in every folder, and one session's records. | history, archive, log |
| **record** | One card of a session on **Sessions**: a `laura` command, a prompt, a response, a submitted inline review, or a past session's say or reply, from the journal. | entry, item, event (in prose) |
| **avatar** | The round mark on **Sessions** at the start of each run of records by one actor: **Y** for the user, the agent's first letter for the agent. | pin, icon, badge |
| **folder filter** | The filter button beside **Sessions** in the side nav and its list of folders, which keeps only the sessions of one folder, or **All folders**. | chip, pill, tag, dropdown |
| **web app** | The workspace in a browser tab (`laura`). Name the web app only to tell it from the TUI. | web UI, frontend |
| **TUI** | The workspace in a terminal (`laura --tui`). | terminal UI, terminal mode |
| **notice** | A message in the bottom-right corner of a pane, or of the workspace above the spotlight. | toast, standing warning |
| **hint line** | A bottom line in the workspace listing the keystrokes for the current context, below the spotlight in the web app. | footer |
| **status bar** | The list at the right of the hint line in the web app, of what needs the user's attention. | footer |
| **waiting** | A workspace whose shell rang the terminal bell or sent a notification since the user last moved to the shell, used the shell or submitted an inline review, or whose agent shows a permission prompt or a question in the shell, or whose agent's turn ended with no response. | blocked, idle, pending |
| **unseen marker** | A dot before a pane's name in the web app when the pane changed while the user worked in another pane. | notice, badge, unread dot |
| **keystroke** | A key or key combination the user presses (`c`, `Ctrl+L`, `]d`). | key |
| **overflow** (n., v.) | Content taller than its pane, which the user scrolls to read in full. | clipped, below the fold, doesn't fit |
| **the user** (`docs/`, README) / **your partner** (skills) | The developer / student. | human, developer, learner, pair-programmer, reader |

## Plans

- **Revision** at the top (`Revision N`); bump it on every revision.
- **Organize by commit, not by artifact.** Each commit carries its own code, tests, docs, and
  skills, passes the check suite on its own, and can be reviewed in isolation. A cleanup
  (see Implementation requirements) is its own commit, listed before the feature commit it
  prepares.
- **Reference note.** Put this under the title word for word, filling in `{branch}` and
  `{commit}`:

  > [!NOTE]
  > This plan was drafted against `{branch}` at `{commit}`. Code snippets are example implementations and line
  > numbers are references only; explore the current code and write an implementation plan for
  > your task before editing code.

- **Conventions section.** `file` → `symbol` pointers to the codebase patterns the implementer must
  follow, each with a one-line description.

## Entire

<!-- entire-agent:begin -->
Read .entire/agent-guide.md for this repository's workflow, source inspection, and verification guidance.
@.entire/agent-guide.md
<!-- entire-agent:end -->

Agents do not record memories: `entire brain remember` and `entire brain distill` are denied in `.claude/settings.json`, and the same file sets `ENTIRE_BRAIN_NO_EGRESS=1`. To find earlier sessions, run `entire search "<question>" --compact`.
