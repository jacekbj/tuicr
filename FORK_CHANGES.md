# Fork changes

Features and fixes in this fork (`jacekbj/tuicr`) that are not in upstream
`agavra/tuicr`. Newest first. Upstream's own history is in `CHANGELOG.md`,
which git-cliff generates; this file is kept separately so upstream merges
don't conflict with it.

Each entry says what changed, how to use it, and where it landed.

## 2026-12-21: Help: a section for the review guide keys

On branch `feat/local-comment-seen` (follows the review guide below).

- The help popup (`?`) has a `Review Guide (an agent's reading order)` section
  right after `Navigation`: `t` / `T`, `<leader>g`, `:guide` and the popup's
  own keys (`j`/`k`, `Enter`, `Esc`/`q`). The `t` / `T` and `<leader>g` rows
  moved out of `Navigation` and the `:guide` row out of `Commands`, so each is
  listed once. A `help_pinned` entry that names one of them under its old
  section now warns that it matches no row; without a `section` it still works.
- Tested by `should_list_the_guide_keys_once_in_their_own_section` in
  `src/ui/help_popup.rs`.

## 2026-12-21: Fix: replies from outside stay in their thread

On branch `feat/local-comment-seen` (fixes the local threads below).

- A reply added outside the TUI (`tuicr review add --reply-to`, such as an
  agent's answer) now shows right under its thread. Before, the TUI appended
  it to the end of its list, so in the `Review Comments` section it showed
  under whichever general comment came last, and the TUI's next save wrote
  that order to disk. An external edit of a comment now keeps it where it is
  instead of moving it to the end.
- Sessions saved in the wrong order are fixed when they load: each reply moves
  right after the first comment of its thread, and threads keep their order.
  A reply whose first comment is gone stays where it is.
- Tested by `e2e/scenarios/comments/review_level_thread_order.py`.

## 2026-12-21: Review guide: an agent orders the hunks, tuicr walks them

On branch `feat/local-comment-seen` (builds on the agent marks below).

- An agent writes a reading order into a review: `tuicr review guide set
  --session <s> --username Claude --input <JSON|@FILE|->` with `{ "overview":
  "...", "stops": [ { "title": "...", "note": "...", "hunks": ["<path>@<key>"]
  } ] }`, most important stop first. It prints `{ "stops": 6, "hunks": 23,
  "replaced": false }` and replaces any guide there. `tuicr review guide show`
  prints it (`{ "guide": null }` when none), `tuicr review guide clear` removes
  it. Hunk ids come from `review hunks`, so PR sessions in practice.
- Refused, nothing saved: unknown fields, a malformed id, a path the session
  does not have, an empty or multi-line title or one over 80 characters, an
  overview over 2000 or a note over 1000 characters, no stops or more than 50,
  a stop without hunks, a hunk named twice (`hunk <id> is in stops 2 and 4`).
  A key the diff does not hold is accepted and shows as not in view.
- In the TUI: a message when a guide arrives (`Claude wrote a guide: 6 stops ·
  :guide opens it`, or `The guide was removed`); each guide hunk's header ends
  with a dimmed ` · 2/6 Round state machine` (after an agent's mark label when
  both apply); `t` jumps to the next unreviewed hunk in guide order across
  files, `T` back, and the status line says `Stop 2/6 · Round state machine ·
  hunk 1/3`; `:guide` (or `<leader>g`) opens a popup with the overview, a row
  per stop with its progress (`✓ 1. Schema change   2/2 reviewed`, `· 2 not
  in this view`), a row for the hunks no stop names, and the selected stop's
  note. `Enter` jumps to the stop's first unreviewed hunk (its first when all
  are reviewed), revealing it.
- Decisions: the diff and the tree keep their order and nothing is hidden; the
  guide is a `guide` field on the session (omitted when none), stored with
  hunk ids. `t` keeps no position: it reads the guide hunk under the cursor and
  walks on from there, skipping hunks reviewed with `R` or by `r` on their
  file, with no wrap-around. The TUI never edits a guide, so an external
  change is taken whole and a TUI save does not overwrite it. A PR's new head
  keeps the guide (keys hash the hunk's content). `review clear` keeps it; a
  session holding only a guide is kept. `t`, `T` and `<leader>g` were unbound.
- Not done: reordering the tree or the diff; notes drawn in the diff (the
  popup shows them); stop numbers in the file tree; `review hunks` for local
  sessions; editing a guide in the TUI (`guide set` replaces it whole); `t`
  walking hunks outside the guide (the popup counts them, `]` walks them);
  keeping `t` inside single-file view (it leaves it, like a `:marks` jump).
- Docs: `docs/REVIEW_CLI.md` (section "A guide for the reviewer"),
  `docs/CLI.md`, `docs/KEYBINDINGS.md` (section "Review guide"),
  `docs/INTERNALS.md`, help popup, `skills/tuicr/SKILL.md` (section "Write A
  Review Guide"). Tests: unit tests in `src/model/guide.rs`,
  `src/review_store.rs`, `src/review_cli.rs`, `src/cli.rs`,
  `src/app/tests/guide_tests.rs`, `src/app/tests/agent_hunk_marks_tests.rs`,
  `src/app/tests/default_keys_tests.rs`, `src/input/keymap.rs`; e2e
  `review/agent_guide_walk`.

## 2026-12-19: Agents mark hunks reviewed

On branch `feat/local-comment-seen` (builds on the dismiss and seen marks
below).

- An agent can mark hunks reviewed on the reviewer's behalf, three CLI
  commands: `tuicr review hunks` lists a PR session's hunks (add `--unreviewed`
  or `--path <prefix>`), `tuicr review mark --reason "<label>" --username
  Claude <id>...` marks them, `tuicr review unmark (<id>... | --reason <label>
  | --all)` takes marks back. An id is `<path>@<key>`, split on the last `@`.
  `hunks` works on PR sessions only. `mark` needs a reason of at most 120
  characters, a label such as `Imports`, not an explanation. `unmark` removes
  agent marks only; a hunk the reviewer marked with `R` stays.
- A marked hunk is an ordinary reviewed hunk: it folds, counts in progress and
  a file whose hunks are all marked reads as reviewed. `R` on it unmarks it.
  The header says who and why, dimmed, in both diff views, folded or open:
  `✓ @@ -1,4 +1,5 @@ · Claude: Imports`. A collapsed file that reads reviewed
  only through its marks, at least one by an agent, carries `· agent:
  Imports` (`agent: 3 hunks` when the reasons differ).
- A comment reopens a marked hunk. An agent's mark never stands on a hunk with
  a live (not dismissed) local line comment on one of its lines, on the
  comment's side. The TUI removes such marks after a load or reload, an
  external merge, and when the reviewer saves a comment, and says `Reopened 2
  agent-marked hunks that have comments` when it was not the reviewer's own
  keystroke. The reviewer's own `R` marks and remote forge comments never count.
  `review hunks` reports the same count per hunk (`comments`), from one shared
  function.
- `:marks` (action `agent-marks`, no default key) opens a popup of the marks in
  batches, one agent and one reason each: `Claude · Imports   14 hunks · 9
  files`, then `path:line` for each marked hunk this view contains, and `N more
  not in this view` for the rest. `j`/`k` move, `Enter` jumps to a hunk
  (revealing it like a `:summary` jump) or to a batch's first, `x` unmarks a
  batch (all its marks, in view or not) or one hunk, `Esc` / `q` close.
- When marks arrive from the CLI while the TUI is open the status line says
  `Claude marked 14 hunks reviewed · :marks lists them` (`Agents marked N
  hunks …` when several names), and the cursor keeps its row while the hunks
  above it fold.
- Decisions: the mark is the hunk key in `reviewed_hunks` plus a side map
  `agent_hunk_marks` (key to `{ by, reason }`, omitted from JSON when empty),
  so an older binary just sees reviewed hunks; the map is merged three-way per
  key, carried to new PR heads and pruned with the hunks. A reason is a label,
  so the same wording groups a batch. The comment rule is enforced in the TUI
  (the one place that always sees the session), not by refusing `mark`.
- Not done: `review hunks` for local sessions (it needs the diff, which only
  PR sessions can refetch); a default key for `:marks`; a flag on hunks that
  sit in test files, for the agent's own choice of what to mark.
- Docs: `docs/REVIEW_CLI.md` (section "Marking hunks reviewed for the
  reviewer"), `docs/KEYBINDINGS.md`, `docs/INTERNALS.md`, help popup. Tests:
  unit tests in `src/app/tests/agent_marks_tests.rs`,
  `src/app/tests/agent_hunk_marks_tests.rs`, `src/model/review.rs` and
  `src/review_cli.rs`; e2e `review/agent_marks_hunks_reviewed`.

## 2026-12-14: Dismiss an agent comment thread

On branch `feat/local-comment-seen` (builds on the seen marks below).

- `x` on a comment an agent started dismisses its whole thread; `x` again
  restores it (action `toggle-dismiss`, command `:dismiss`). It works in the
  diff, on a comment navigator row and on a `:summary` entry. Reply to the
  comment first to give a reason; there is no prompt.
- A dismissed thread leaves the diff, the comment navigator, `m` / `u`
  navigation, the new count, the forge submit and the export, and stays in the
  session as a record. The status bar shows `N dismissed`. `:summary` in the
  All scope lists dismissed threads dimmed with ` · dismissed`, and `x` there
  restores one.
- `tuicr review comments` reports `"dismissed": true`. `tuicr review delete`
  refuses a dismissed comment unless given `--force`, `clearc --type` leaves
  dismissed comments alone, and `review watch` no longer lists a dismissed
  `ask` thread. A reply added to a dismissed thread is dismissed too.
- Decisions: stored as a `dismissed` flag on each comment of the thread
  (omitted when `false`), so it carries over to new PR heads and merges with
  an agent's concurrent `review add` through the existing per-comment merge;
  a reply that lands in a dismissed thread afterwards is flagged on merge.
  Hidden, not collapsed, in the diff. Only a draft thread someone else
  started can be dismissed.
- Not done: tools outside this repo that post an agent's findings still need
  to read dismissed comments and leave them alone, and to keep unchanged
  findings when they post again, so seen marks survive a re-review.
- Docs: `docs/REVIEW_CLI.md` (section "Dismissing an agent thread"),
  `docs/KEYBINDINGS.md`, `docs/INTERNALS.md`, `skills/tuicr/SKILL.md`, help
  popup. Tests: unit tests in `src/app/tests/dismiss_tests.rs` and
  `src/review_store.rs`; e2e `comments/agent_comment_dismiss`.

## 2026-12-14: Agent comments read as new until marked seen

On branch `feat/local-comment-seen`.

- The `new` / seen marks of remote PR comments now also cover local comments
  someone else wrote: any comment whose author is not the reviewer's
  `username`, which is what an agent adds with `tuicr review add --username
  <name>`, its answers to `ask` questions included. It works in every review,
  not only a PR.
- A new comment carries `new` in its box badge (`[ISSUE @Claude new]`) and on
  its comment navigator row, and the status bar counts it (`NORMAL  3 new`),
  so an answer that arrives while the TUI is open is visible at once.
- `s` on a local comment marks its whole thread seen; `s` again marks it new.
  It works in the diff, on a navigator row and on a `:summary` entry.
  `:seen all` marks every remote and agent comment.
- New keys `u` / `U` (actions `next-new-comment` / `prev-new-comment`): jump
  to the next / previous comment not yet marked seen, remote or local,
  wrapping around. `m` / `M` still stop on every comment.
- The comment navigator draws `new` right after the row's type letter, before
  the path (`N new ● src/main.rs:42`). It used to come last, where a long
  path pushed it out of the pane. This applies to remote rows too.
- `:summary`'s New scope lists new agent comments, and is now offered outside
  PR mode as well (`a` cycles Pending, All, New in every review).
- A collapsed reviewed file counts new agent comments in its `(N new)`.
- Decisions: a mark is the comment's id plus a hash of its text, stored in
  the session's existing `seen_remote_comments` map, so an agent comment that
  is rewritten is new again, and a later reply in a seen thread is new on its
  own. The reviewer's own comments and comments already submitted to the
  forge never count as new and get no mark. Every agent comment of an
  existing session is new on the first open.
- Not done: hiding seen comments from the diff (the New scope and `u` / `U`
  cover the need); `review comments` does not report the marks; `u` / `U`
  only reach comments the diff draws, and say so when the rest are out of
  view (a filtered file, another commit).
- Docs: `docs/REVIEW_CLI.md` (new section "New and seen agent comments"),
  `docs/KEYBINDINGS.md`, `docs/GITHUB.md`, `docs/INTERNALS.md`,
  `skills/tuicr/SKILL.md`, help popup. Tests: unit tests in
  `src/app/tests/local_seen_tests.rs`; e2e
  `comments/agent_comments_new_until_seen`.

## 2026-12-11: Local comment threads and questions for an agent

On branch `feat/agent-threads`.

- Local comments can have replies. `a` on a local comment opens a reply in its
  thread; the reply is stored right after the thread's last comment and drawn
  with `├─↳` in its box's top border. Threads are one level deep (a reply to a
  reply joins the same thread) and a line can hold several. `dd` on a thread's
  first comment deletes its replies too. New optional comment field
  `reply_to`, omitted from session JSON when unset.
- A comment of type `ask` is a question for an agent session that watches the
  review. `tuicr review watch --session <s> --agent <name> [--type ask]
  [--once] [--interval-ms N]` prints one JSON line per thread that has an
  `ask` comment and whose newest comment is not by `<name>`, and keeps
  watching. The agent answers with `tuicr review add --reply-to <thread_id>`.
- Replies and threads that start with an `ask` comment are never submitted to
  the forge and are left out of the clipboard export.
- `:clearc <type>...` and `tuicr review clearc --type <type>` delete only
  comments of those types, with the replies of those that start a thread.
  `review comments` reports `reply_to`.
- Additive: a session without replies or `ask` comments behaves as before.
- Not done: the watcher prints no diff lines around the comment (the agent
  reads the file itself); `dd` on a thread's first comment does not ask
  before deleting its replies; replies keep their place after a submit prunes
  their submitted first comment, and then show as a thread of their own.
- Docs: `docs/REVIEW_CLI.md` (new section), `docs/CONFIG.md`,
  `docs/KEYBINDINGS.md`, `docs/CLI.md`, `skills/tuicr/SKILL.md`. Tests: unit
  tests in `src/model/thread.rs`; e2e
  `comments/thread_reply_and_ask_agent`.

## 2026-12-08: `tuicr review open` creates a PR session without the TUI

Merged into `main` directly, without a PR.

- `tuicr review add --session gh:o/r/pr/N` failed with `no PR session found`
  until someone had opened the PR in the TUI, so an agent could not leave
  comments on a PR the user had not opened yet. `tuicr review open <TARGET>
  [--repo <checkout>]` now fetches the PR and creates its session at the
  current head, or reports the one that exists without rewriting it. It
  prints `{slug, path, head_sha, created, carried, files}`; `files` are the
  paths `review add --target-file` accepts.
- The session is the one `tuicr pr` opens: the same target parsing
  (`forge::pr_open::parse_pr_target`, now shared with `tuicr pr`), the same
  repository resolution (a bare number goes to the checkout's `origin`, or a
  GitHub fork's upstream), `.tuicrignore` from the checkout, the configured
  `pr_comments_visibility`, and the same restore
  (`App::opened_pr_with_persisted_session`), so after new commits the review
  of the older head carries over (`carried: true`). Checks and conversation
  comments are not fetched.
- `TARGET` is a number, `owner/repo#N`, a PR URL, or a PR slug
  (`gh:owner/repo/pr/N[@host]`). `--repo` takes a checkout path only, unlike
  the `OWNER/REPO` selector of the other subcommands. Prefer a bare number
  with `--repo`: a URL or slug with a different owner spelling, or naming a
  fork, keys a session the user's `tuicr pr N` does not open.
- Not fixed: a TUI still open at an older head points the PR slug back at
  that head when it saves, so agents should pass the printed `path` to
  `--session`.
- Docs: `docs/REVIEW_CLI.md` (new section), `docs/CLI.md`, `README.md`,
  `docs/FORGES.md`, `docs/INTERNALS.md`, `skills/tuicr/SKILL.md`. Tests: unit
  tests in `src/review_cli.rs`, `src/cli.rs`, `src/forge/remote_comments.rs`;
  e2e `cli/review_open_pr_without_tui`,
  `cli/review_open_pr_carries_older_head`, `cli/review_open_pr_forge_error`
  (new; the fake `gh` gained `E2E_PR_MISSING`).

## 2026-12-08: Draft comments on a changed or removed file survive a PR head move

Merged into `main` directly, without a PR.

- When a PR got new commits, the new head's session kept the drafts of files
  the commits left unchanged, but dropped every unsubmitted comment on a file
  they changed. Those drafts now carry over as file comments: a line comment
  starts with `(was on line N)`, `(was on old line N)` or `(was on lines
  A-B)`, since its old line may hold other code in the new diff. File
  comments carry over as they are. Comments already submitted to the forge
  still stay with the old head.
- Drafts on a file the new head no longer has (the commits took it out of the
  PR or renamed it, or dropped the commit whose message it is) were dropped
  too. They now carry over as review comments that start with
  `(was on <path>)` or `(was on <path> line N)`.
- Applies to every way a new head is reached: `:e` in the TUI, reopening the
  PR, and `tuicr review open`.
- A TUI still open at the older head while `tuicr review open` created the new
  head's session loaded that session as it was when it reloaded at the new
  head, so comments written at the older head after `open` ran were lost. The
  TUI now adds them and saves the session. Only comments created after the
  new head's session are added, so one deleted there stays deleted; its
  reviewed marks are left as they are.
- Docs: `docs/GITHUB.md`, `docs/FORGES.md`, `docs/REVIEW_CLI.md`. Tests:
  unit tests in `src/app/tests/target_selector_tests.rs`.

## 2026-12-08: Remote comment badges link to the comment on the forge

Merged into `main` directly, without a PR.

- A remote comment's badge is now an OSC 8 terminal hyperlink to the
  comment's permalink: the thread header (`[github @alice]`), a reply
  (`↳ @bob`), a review summary header, a PR conversation comment header
  (`[NOTE @dave]`), and the author in `:summary`. No text is added. In
  iTerm2 (3.5.6+), Cmd-click opens it, including under tmux 3.4+ and
  Zellij.
- Links come from the URL each forge reports: GitHub, Gitea, Bitbucket
  Cloud and Gerrit. GitLab and Azure DevOps report none, so their badges
  stay plain (a GitLab pending draft summary links to the merge request).
  Only `http(s)://` URLs link; other bytes are percent-encoded
  so a URL cannot inject escape sequences.
- `src/ui/hyperlink.rs` is a shared helper for any span
  (`hyperlink::link_style`); the markdown rendering of comment bodies can
  reuse it for body links.
- Docs: `docs/GITHUB.md` (terminal setup for iTerm2, tmux, Zellij),
  `docs/KEYBINDINGS.md`, `docs/INTERNALS.md`. Tests: unit tests in
  `src/ui/hyperlink.rs`; e2e `pr/comment_badges_link_to_forge` (new).

## 2026-12-08: Warn when the editor opens a read-only PR copy

Merged into `main` directly, without a PR.

- In `tuicr pr`, `e` (and `<leader>v` / `<leader>x`) open a read-only copy
  of the PR's file from the cache dir when the checkout does not hold the PR
  head's version. The copy has no project around it, so imports and code
  navigation do not work, and the only sign was `(read-only PR copy)` in a
  3-second message. The first time a PR head's copy opens, a warning now
  stays in the status bar until the next message (or until a PR reload,
  range load or submit starts, so their spinners show):
  `[:messages] Read-only PR copy, no code navigation: checkout 9f8e7d6, PR
  head 1a2b3c4`. Other causes: `file has local changes` (git reports it
  changed), `local file differs from PR head …` (git sees no change, but
  the bytes differ: line endings, Git LFS, a symlink, non-UTF-8 text), or
  `no local checkout`.
- `:messages` shows the full explanation: the copy's path, why, and how to
  get the real file (`gh pr checkout <N>`, `glab mr checkout <N>`,
  `tea pr checkout <N>`, otherwise `git checkout <sha>`, or a worktree at
  the PR head; for local changes, stash or discard them).
- Once per PR head per session; later opens show the plain message. Files
  the PR deletes get no warning.
- `:messages` now opens for a warning that carries details (marked
  `[:messages]`), not only for errors.
- Left out on purpose: a notice at startup when the checkout is not at the
  PR head.
- Docs: `docs/KEYBINDINGS.md`, `?` help. Tests: unit tests in
  `src/app/editor_target.rs`, `src/app/tests/single_file_view_tests.rs`,
  `src/ui/status_bar.rs`; e2e `pr/editor_snapshot_warns_once` (new).

## 2026-12-07: Merged upstream (keymap refactor)

- Upstream now resolves every key through one table, `DEFAULT_BINDINGS` in
  `src/input/keymap.rs`. The fork's keys live there too, with the same keys
  and behaviour as before: `[` / `]` (hunks still to review), `s` (seen
  mark), `za` / `zo` / `zc` / `zR` / `zr` / `zM` / `zm` (bot comment folds)
  and `<leader>v` / `<leader>x` (Zellij split panes) in the review panes,
  and `a` (scope) and `s` (seen) in the `:summary` view.

## 2026-12-07: Open a reviewed file from the tree without un-reviewing it

Merged into `main` directly, without a PR.

- `Enter` on a reviewed file in the tree did not show it: the file stayed
  collapsed to its header, the cursor ran past it onto the next file, and
  the cursor never reached its header, so `r` (which drops the mark) was the
  practical way in. `Enter` in the tree, a click on a file row and `Enter` in
  the file picker now open a reviewed, generated or `Space`-collapsed file
  the way a summary jump does: the cursor lands on its first hunk, focus
  moves to the diff, and no `r` or `R` mark changes (`Reviewed file opened ·
  marks kept`). One file is open this way at a time.
- An opened file folds back as soon as the cursor moves to another file (any
  motion, jump, search or click). The cursor keeps its row when rows above
  it disappear. Reveals made by a summary or comment jump, `c`/`C` on a
  collapsed header, and `:N` / `--line` now fold back the same way. The
  overview, single-file view, the comment editor and a visual selection hold
  the fold until you leave them. `Space` on an opened file collapses it;
  `Space` again keeps it open.
- In an opened reviewed file (opened as above, expanded with `Space`, or in
  single-file view) hunks marked with `R` show their code, dimmed, instead
  of folding to their `✓ @@` header, so a file reviewed hunk by hunk can be
  read; line comments and gaps inside them show too. Elsewhere they still
  fold, `[` / `]` still skip them, and the progress counts are unchanged.
  The one hunk a summary jump reveals in a file that is not reviewed is
  dimmed the same way.
- `Space` on a file row in the tree expands or collapses it in the diff,
  like `Space` in the diff, and focus stays in the tree; the diff scrolls to
  the file's header. `Space` on a directory still toggles it. The tree hint
  reads `↵ open · space fold` (`I/E clear` left the hint; the help has it).
- Any jump to a collapsed file (`{` / `}`, `g`, the file picker) now lands on
  that file's header instead of the next file. In single-file view a jump
  from a reviewed file no longer skips the first row of the next one. `r` on
  another file from the tree keeps an opened file open and the diff cursor
  on its row.
- Left out on purpose: opening a reviewed file from the tree or the picker
  under `:set noreviewed` (it has no row there); keeping reveals across
  restarts.
- Docs: `docs/KEYBINDINGS.md`, `docs/INTERNALS.md`, the `?` help and the
  tree hint. Tests: e2e `tree/enter_opens_reviewed_file`,
  `tree/space_on_file_keeps_tree_focus`,
  `tree/all_hunks_marked_open_shows_code` (new),
  `help/pinned_rows_open_the_help` (updated); unit tests in
  `src/app/tests/reviewed_open_tests.rs` (new),
  `src/app/tests/decoration_skip_tests.rs`,
  `src/app/tests/comment_display_tests.rs`, `src/ui/row_height.rs`,
  `src/ui/styles.rs`, `src/ui/summary_popup.rs`. `e2e/COVERAGE.md` lists the
  tree scenarios.

## 2026-12-07: Pinned shortcuts at the top of the help panel

Merged into `main` directly, without a PR.

- The `?` help is long, so the few rows you keep looking up are a scroll or a
  search away. A new `help_pinned` config array copies chosen rows to a
  `Pinned` section the help opens with, in config order.
- An element is a row's key as the help shows it (`"za"`, `"zR/zM"`,
  `":summary"`, `"<leader>v"`, `<leader>` standing for the configured leader;
  the leader character itself works too, a space leader included: `" v"`),
  `{ key, section }` to take the row from one section when several share the
  key (`{ key = "Space", section = "File Tree" }`, the section matched by its
  title's start, ignoring case), or `{ key, desc }` for a custom row the help
  does not have. Keys match exactly and case-sensitively first, then on one
  part of a `/`-joined key (`za` finds `za/zo/zc`); the first row in help
  order wins.
- Pinned rows are copies: the original stays in its own section and the rest
  of the help is unchanged. A copy reuses the original description, lines its
  key up with the other pinned keys and names its section, dimmed
  (`· File Tree`). `/`, `n` / `N`, scrolling and panning cover the `Pinned`
  section, so a search finds the copy and the original. A row pinned twice is
  drawn once.
- An entry that matches no help row, or an element that is not a string or a
  table with a `key`, is skipped with a startup warning; the rest still
  applies. Unset or empty, the help is exactly as before.
- Docs: `docs/CONFIG.md` (option, `Pinned help rows` section, full example),
  `docs/KEYBINDINGS.md`. Tests: e2e `help/pinned_rows_open_the_help` (new);
  unit tests in `src/ui/help_pinned.rs`, `src/ui/help_popup.rs` and
  `src/config/mod.rs`.

## 2026-12-04: Collapse or hide noisy bot PR comments

Merged into `main` directly, without a PR.

- Upstream draws every remote PR comment in full, so a review bot such as
  CodeRabbit buries the human discussion under walkthroughs, prompts and
  badges.
- A new `comment_authors` config table maps a login to `"collapse"` or
  `"hide"`, matching ignoring case and a trailing `[bot]`. Unset, it is
  `{ coderabbitai = "collapse" }`; setting it replaces that default, and `{}`
  turns it off. It covers review thread comments and replies, review
  summaries and PR conversation comments.
- A collapsed comment keeps its header and shows its first meaningful line
  (HTML comments, tag-only and image-only lines, image badges, GitHub alert
  markers and CodeRabbit's severity line, `Major · …` or `_⚠️ Potential
  issue_ | _🟠 Major_`, skipped, so the stub is the finding's title; quote and
  heading markers, tags, inline images and emphasis dropped, backtick code
  kept as written), then `… N more lines (za to unfold)`, N counting every
  other line. Bodies under three lines, trailing blank lines not counted,
  never fold. `za` folds or unfolds the comment at the cursor (also from the
  diff line threads hang off, taking the first bot comment drawn there), `zo`
  only unfolds, `zc` only folds, `zR` / `zr` unfold every one and `zM` / `zm`
  fold them back. These replace the old fall-through of each second key
  (`zR` to `R`, `zr` to `r` marking the file reviewed, `zc` to `c`). `zR`'s
  message counts only the comments on screen. Unfolding lasts for the
  session only.
- A hidden comment is not drawn: in a mixed thread only its own comments go,
  and a thread, summary or PR comment of hidden authors only disappears with
  its section header if nothing else is left. The status bar shows
  ` N comments hidden (login) `, counting only what `:set hiddenauthors`
  would bring on screen (not threads on collapsed files, or on other files
  in single-file view); `:set hiddenauthors` (or
  `:comments showhidden`), `:set nohiddenauthors` and `:set hiddenauthors!`
  show or hide them for the session.
- `m` / `M` stop on folded comments and skip hidden ones, and now stop on PR
  conversation comments too (upstream skips them), so a folded CodeRabbit
  walkthrough is a stop. The comments navigator lists conversation comments
  as `conversation` and, after every drawn entry, the hidden ones dimmed and
  tagged ` · hidden`. `:summary`'s All scope lists hidden entries the same
  way. `Enter` on a hidden entry in either says how to show it, and so does
  `s` in the navigator. Hidden authors never count as new, and `s` never
  drops the seen mark of a comment that cannot be new (a hidden author's or
  your own), so dropping a hide rule later does not bring it back as new.
  `s` on a conversation comment with no id says it cannot be marked. Export
  (`y`, `:clip`, `--stdout`) and `Y` keep the full text. `/` matches a
  folded comment on its full text (now per comment, so a hit lands on the
  matching reply rather than the thread root) and never matches a hidden
  one.
- Fold and hide changes keep the cursor on the same row by identity, not by
  index, so it does not jump when rows above it come or go, nor when a
  thread's closing rule moves to a reply that was just shown or hidden. `za`
  keeps the comment's header on its screen row, and a view `zt` / `zz` left
  with empty space past the end is not snapped back.
- A diff row's remote threads now match only on a line number the row has
  on the thread's side, so a file-level thread (no line) no longer counts as
  hanging off every deleted (or, left side, added) line for `za` and `Y`.
- Left out on purpose: folding human comments or folding by length;
  auto-unfolding a search hit; revealing a single hidden comment from
  `:summary` or the navigator; per-forge rules. Hidden navigator entries sit
  at the end of the list, not where they would draw. Under `:set minimal` the
  hidden count shows only when the status bar does (with a message or in
  another mode); the navigator still lists the hidden entries.
- Docs: `docs/CONFIG.md`, `docs/GITHUB.md`, `docs/KEYBINDINGS.md`,
  `docs/INTERNALS.md`, the `?` help. Tests: e2e
  `pr/bot_comments_folded_and_hidden` (new, fixture variant `bot_comments`);
  unit tests in `src/app/tests/comment_display_tests.rs` (new),
  `src/forge/remote_comments.rs`, `src/ui/comment_panel.rs`,
  `src/ui/pr_info_panel.rs`, `src/ui/row_height.rs`, `src/ui/status_bar.rs`,
  `src/config/mod.rs`, `src/app/tests/default_keys_tests.rs`,
  `src/handler.rs`, `src/input/action.rs`, and the updated message in
  `src/app/tests/seen_tests.rs`.

## 2026-12-03: `[` / `]` jump to hunks still to review

Merged into `main` directly, without a PR.

- Upstream's `[` / `]` stop on every hunk, including those already marked with
  `R` and those in reviewed files.
- `[` / `]` now skip hunks marked with `R` and files that read reviewed. In
  single-file view they cross into the next or previous file that has a hunk
  left to review. With nothing left below, `]` stays put and says so; with
  nothing above, `[` goes to the top, as before. Collapsed files (generated,
  or shut with `Space`) are passed over as before, and the message says when
  the hunks left are in them.
- Plain hunk-by-hunk stepping is still there as `:next-hunk` / `:prev-hunk`
  (the `next-hunk` / `prev-hunk` actions), stopping on every hunk shown. The new actions are
  `next-unreviewed-hunk` / `prev-unreviewed-hunk`. Counts work as before
  (`3]`).
- Docs: `docs/KEYBINDINGS.md`, `docs/INTERNALS.md`, the `?` help. Tests: e2e
  `diff/hunk_jumps_skip_reviewed_hunks` (new) and `review/hunk_mark_save_resume`
  (steps with `:next-hunk` to reach a marked hunk); unit tests in
  `src/app/tests/hunk_marks_tests.rs`.

## 2026-12-03: A file with every hunk marked reads reviewed

Merged into `main` directly, without a PR.

- Upstream kept a file unchecked in the tree, expanded and uncounted in
  `Files · x/N` however many of its hunks were marked with `R`; only `r`
  reviewed a file.
- Marking a file's last open hunk with `R` now reviews the file: it is checked
  in the tree, counts in the files fraction, collapses, hides under
  `:set noreviewed`, and `:stage` stages it. The cursor lands where `r` would
  put it. Marking a hunk of a file already marked with `r` leaves the view as
  it is.
- `r` on such a file reopens it and drops its hunk marks. `r` on a file marked
  with `r` and only partly `R`-marked keeps the hunk marks it had.
- Only the screen reads it this way: the sessions list, the exit summary and
  the persisted `reviewed` flag still count `r` alone.
- Hunk review keys are now cached per file, so the reviewed checks the tree
  and the renderers make every frame no longer rehash the file's lines.
- Docs: `docs/KEYBINDINGS.md` (review progress, hiding reviewed files),
  `docs/INTERNALS.md`. Tests: e2e `tree/all_hunks_marked_reads_reviewed`
  (new); `review/reviewed_marks_and_progress`,
  `review/external_session_edit_merged` and `tree/reviewed_files_hidden_burn_down`
  updated, since `R` on a fixture file's only hunk now reviews the file; unit
  tests in `src/app/tests/hunk_marks_tests.rs`, and updated unit tests that
  relied on a single marked hunk leaving its file unreviewed.

## 2026-12-03: File reviewed marks cover only the diff on screen

Merged into `main` directly, without a PR.

- Upstream keeps one reviewed flag per file for the whole review, so in a
  commit-by-commit pass a file marked in one commit stayed reviewed (and
  collapsed) in every later commit that changed it.
- `r` now marks the file's diff as shown. Each file keeps the set of diffs it
  was marked in (`reviewed_diffs` in the session JSON, a hash per diff), and is
  reviewed in the current view only when that view's diff is in the set.
- In practice: mark a file in commit 1, select commit 2, and the file is
  unreviewed and expanded if commit 2 changes it. Commit 1 still shows the
  mark. The whole range is a view of its own, so per-commit marks do not roll
  up into it.
- Files without hunks (binary, too large, rename-only) hash the same in every
  commit, so with a narrowed selection their key also includes the selected
  commits.
- A new push or a working-tree edit gives a new diff, so a changed file
  becomes unreviewed as before; going back to a diff you marked marks it again.
- Sessions saved before this change load as reviewed for the diff they were
  saved with. The old `reviewed` field is still written, set for the
  session's full scope, for `tuicr review`, the sessions list and older
  binaries.
- Hunk marks (`R`) are unchanged.
- Docs: `docs/KEYBINDINGS.md` (inline commit selector), `docs/INTERNALS.md`.
  Tests: e2e `review/file_mark_scoped_to_commit_view` (new) and
  `review/marks_survive_narrow_and_widen` (updated to the new behaviour);
  unit tests in `src/model/review.rs` and `src/app/tests/`.

## 2026-12-03: New and seen remote PR comments

Landed in [#4](https://github.com/jacekbj/tuicr/pull/4).

- Remote comments you have not seen are tagged `new`: in thread and review
  badges (`[github @alice new]`, `↳ @bob new` on a reply), on PR conversation
  comments (`[NOTE new @dave]`), on comment navigator rows, and as
  `· 2 comments (1 new)` on a collapsed reviewed file. The status bar counts
  them: `NORMAL  3 new`.
- On the first open every existing comment is new, except your own (by your
  forge login). An in-place edit (body changed) or a new reply makes a seen
  comment or thread new again.
- `s` marks the thread, review summary or conversation comment at the cursor
  seen; `s` again marks it new. It also works on the selected comment
  navigator row and `:summary` entry. `:seen` and `:seen all` (everything)
  are the commands.
- `:summary`: in PR mode `a` cycles Pending → All → **New** (remote entries
  not yet seen). New entries carry `· new`; `s` in New drops the entry.
- Marks are stored in the review session as comment id → body hash, saved with
  `:w` like reviewed marks, carried to new PR heads and merged with other
  tuicr instances. Nothing is sent to the forge. Conversation comments now
  carry GitHub's `IC_` id (the URL stands in where a forge has none).
- Left out on purpose: marking seen when the cursor merely visits a comment,
  periodic refetching, re-expanding a reviewed file for a new comment.
- Docs: `docs/GITHUB.md` ("New and seen comments"), `docs/KEYBINDINGS.md`,
  `docs/INTERNALS.md`, help popup. Tests: e2e `pr/unseen_comments_marked_seen`
  (fixture variant `comments_edited`); unit tests in
  `src/app/tests/seen_tests.rs`.

## 2026-12-03: Review progress in hunks and lines

Landed in [#3](https://github.com/jacekbj/tuicr/pull/3).

- The file tree title shows the share of hunks and changed lines reviewed next
  to the files fraction: `Files · 3/12 · 41% hunks · 37% lines`.
- A hunk counts when its file is reviewed (`r`) or the hunk is marked (`R`).
  Lines are the added and removed lines of counted hunks; context lines are
  left out. Percentages round down, so `100%` means done.
- Counts cover the same files as the files fraction: `i`/`e` filters apply,
  `:set noreviewed` does not, and generated files drop out when
  `[generated] count` is off.
- The tree widens to fit the full title, within its cap of a fifth of the
  terminal. A narrower tree shows `Files · 3/12 · 41%h · 37%l`, then just
  `Files · 3/12`.
- Docs: `docs/KEYBINDINGS.md` ("Review progress"), `docs/CONFIG.md`,
  `docs/INTERNALS.md`. Tests: e2e `tree/progress_hunks_and_lines` (and
  `tree/width_fits_content` updated for the wider title); unit tests in
  `src/app/tests/review_progress_tests.rs` and `src/ui/file_list.rs`.

## 2026-12-03: Comments overview in `:summary` (All scope)

Landed in [#2](https://github.com/jacekbj/tuicr/pull/2).

- In `:summary`, `a` switches between **Pending** (unsubmitted local drafts,
  as before) and **All**: every comment of the review in diff order. All
  lists review summaries, review-level comments and threads, and PR
  conversation comments first, then each file's comments and remote threads
  by line. The scope holds until tuicr exits.
- All includes submitted local comments and every remote thread, whatever
  `:comments` shows. Resolved threads are dimmed; outdated ones are labelled
  `outdated` but stay at full weight, because they may still need resolving.
- `Enter` jumps to any entry:
  - A reviewed or collapsed file is expanded in place, as before.
  - A file hidden by `:set noreviewed` or an `i`/`e` pattern is shown for the
    jump (new, in both scopes); the setting is unchanged.
  - A thread hidden by `:comments` is drawn on its own for the jump; the
    `:comments` setting is unchanged.
  - These reveals last until the next summary jump. Running any `:comments`
    command drops a revealed thread.
- Remote and submitted comments are read-only: `dd` warns and keeps them.
- A thread on a file the diff lacks is listed but cannot be jumped to.
- Left out on purpose: resolving threads (tracked separately), a
  `collapsereviewed` toggle, and `m`/`M` reaching comments on collapsed files.
- Docs: `docs/KEYBINDINGS.md`, `docs/GITHUB.md`, `docs/INTERNALS.md`, help
  popup, status-bar hint. Tests: e2e `pr/summary_all_comments_jump`,
  `comments/summary_jump_reveals_hidden_reviewed`; unit tests in
  `src/app/tests/summary_all_scope_tests.rs`.

## 2026-12-03: Open the focused file in a Zellij split pane

Landed in `e69d915` ([#1](https://github.com/jacekbj/tuicr/pull/1)).

- Inside Zellij, `<leader>v` (`:vsplit`, `:vs`) opens the focused file in
  `$EDITOR` in a new pane to the right. `<leader>x` (`:split`, `:sp`) opens it
  in a pane below.
- The editor opens at the line `e` would open. tuicr stays on screen; reload
  with `:e` after editing. The pane closes when the editor exits.
- Outside Zellij the keys only show a warning. `e` is unchanged.
- Each trigger opens a new pane: an open editor pane is not reused (decided
  against; a new pane per open is fine).
- Docs: `docs/KEYBINDINGS.md`, help popup. Test: e2e scenario
  `local/editor_split_pane`.
