# Review Session CLI

`tuicr review` exposes persisted review sessions without opening the TUI. It is
intended for scripts and coding agents that need to inspect or update tuicr's
saved review state.

Interactive TUI sessions create a persisted session file as soon as a review
target becomes active, so agents can resolve the announced slug immediately.
If that auto-created file still has no comments and no reviewed files when the
TUI exits, tuicr removes it.

While a TUI is open, tuicr records the active session in
`active_sessions.json` beside the storage manifest with the process id, slug,
session path, and last-seen timestamp. `tuicr review list` also includes an
`active` boolean so agents can select the live session without guessing from
timestamps.

Session arguments accept any of:

- a local slug from `tuicr review list`
- a PR slug, e.g. `gh:slatedb/slatedb/pr/1745` (PR slugs resolve without `--repo`)
- an absolute or relative path to a session JSON file (anything ending in
  `.json` or that exists on disk is treated as a direct path)

## Commands

```bash
tuicr review list --repo .                            # checkout + its repo's PR sessions
tuicr review list --repo slatedb/slatedb              # all sessions for a forge repo
tuicr review list --all                               # every session across all repos
tuicr review comments --session agavra/tuicr@main/worktree
tuicr review comments --session gh:slatedb/slatedb/pr/1745
tuicr review open 1745 --repo .                       # create a PR's session without the TUI
tuicr review hunks --session gh:slatedb/slatedb/pr/1745 --unreviewed   # list a PR's hunks
tuicr review mark --session gh:slatedb/slatedb/pr/1745 --reason Imports <id>...
tuicr review unmark --session gh:slatedb/slatedb/pr/1745 --reason Imports
tuicr review guide set --session gh:slatedb/slatedb/pr/1745 --input @guide.json   # reading order
tuicr review guide show --session gh:slatedb/slatedb/pr/1745
tuicr review guide clear --session gh:slatedb/slatedb/pr/1745
```

All `tuicr review` commands emit JSON by default. Timestamps are RFC3339 strings
so callers can parse them without locale-specific handling.

## The `--repo` selector

`--repo` is a repo selector, not just a path. It accepts:

- a checkout path (default `.`) — matches that checkout's local sessions and,
  via its `origin` remote, any PR sessions for the same repo
- a forge coordinate: `owner/repo`, `host/owner/repo`, `forge:host/owner/repo`,
  or a repo / PR URL — matches local and PR sessions by `owner/repo`

This is how PR sessions become discoverable. PR review sessions are keyed by
forge coordinates rather than a local checkout, so naming the repo — either by
standing in its checkout or passing `--repo slatedb/slatedb` — surfaces them.
`list` emits a usable slug for each; pass a PR slug to `--session` to read or
annotate it (no `--repo` needed, since PR slugs are self-contained).

A PR slug names the forge's default host (`gh:` is github.com) implicitly. A PR
session on any other host (a GitHub Enterprise server, a self-hosted GitLab,
and always Gerrit) is listed and resolved with an `@<host>` suffix, e.g.
`gh:owner/repo/pr/42@ghe.example.com`; a hostless slug never reaches it.

```bash
# from anywhere:
tuicr review list --repo slatedb/slatedb
#   -> [ ..., { "slug": "gh:slatedb/slatedb/pr/1745", "kind": "pr", ... } ]
tuicr review comments --session gh:slatedb/slatedb/pr/1745
```

Azure DevOps repos live under `organization/project/repository`, so their
`owner` is `org/project` and a bare `owner/repo` selector cannot name them. Use
a URL form, which is recognized by host:

```bash
tuicr review list --repo dev.azure.com/myorg/myproject/_git/myrepo
tuicr review list --repo git@ssh.dev.azure.com:v3/myorg/myproject/myrepo
#   -> [ ..., { "slug": "az:myorg/myproject/myrepo/pr/123", "kind": "pr", ... } ]
```

GitLab groups nest the same way, so a repo under `group/subgroup` has
`group/subgroup` as its owner:

```bash
tuicr review list --repo https://gitlab.com/org/team/svc
tuicr review list --repo git@gitlab.com:org/team/svc.git
#   -> [ ..., { "slug": "gl:org/team/svc/pr/123", "kind": "pr", ... } ]
```

The `forge:<host>/<owner>/<repo>` form is the path tuicr stores for PR sessions
and keeps every owner segment, so `forge:dev.azure.com/myorg/myproject/myrepo`
and `forge:gerrit.example.org/a/tools` (owner `a`) select exactly that repo.
A path whose repo segment is empty (`forge:host/owner/.git`) is not a valid
selector.

`--repo` for `add` / `comments` is only consulted when resolving a *local*
slug; PR slugs and JSON paths ignore it.

## Open a PR session without the TUI

`review add` writes only to a session that exists, and a PR session normally
exists only after the PR has been opened in the TUI. `tuicr review open` creates
it without the TUI, so an agent can comment on a PR before the user opens it:

```bash
tuicr review open 42 --repo /path/to/checkout
tuicr review add --session <path> --target-file src/main.rs --line 10 \
  --username "Claude" "This branch never closes the file."
```

It fetches the PR as `tuicr pr 42` run in that checkout would, through the
same forge CLI and its login (`gh auth login` and so on), and prints one object:

```json
{
  "slug": "gh:owner/repo/pr/42",
  "path": "/Users/alice/Library/Application Support/tuicr/reviews/sessions/1c9e0f6a2b7d4e85.json",
  "head_sha": "4e1f0c2d9b8a7f6e5d4c3b2a1908f7e6d5c4b3a2",
  "created": true,
  "carried": false,
  "files": ["README.md", "src/main.rs"]
}
```

- `created` is `false` when a session at the PR's current head already exists,
  made by the TUI or an earlier `open`. That session is reported as it is and
  not rewritten, so `open` is safe to run before every batch of comments.
- A new session starts the way `tuicr pr` would start it. The
  `pr_comments_visibility` config applies, and when the PR was reviewed at an
  older head, that review is carried over (`carried` is `true`): reviewed marks
  of files the new commits left unchanged, unsubmitted comments, and the
  description's reviewed mark. A line comment on a file the new commits changed
  becomes a file comment that starts with `(was on line N)` (or `old line N`,
  `lines A-B`), because its line may now hold other code. A comment on a file
  the new commits took out of the PR or renamed becomes a review comment that
  starts with `(was on <path>)` or `(was on <path> line N)`. Comments already
  submitted to the forge stay with the older head. The older head's session
  stays on disk.
- A TUI still open at the older head adds the comments written there after
  `open` ran to the new head's session when it reloads at the new head. The
  new head's session keeps its own reviewed marks, and a comment `open` carried
  that was then deleted from it stays deleted.
- `files` lists the paths `review add --target-file` accepts.
- Checks and PR conversation comments are not fetched; only the TUI shows them.

`TARGET` is anything `tuicr pr` accepts (`42`, `owner/repo#42`, a PR URL) or a
PR slug such as `gh:owner/repo/pr/42`. `--repo` is a checkout path (default
`.`), not the `OWNER/REPO` selector the other subcommands take. A bare number is
looked up on the checkout's `origin` repository (for a GitHub fork, its
upstream), and the checkout's `.tuicrignore` applies when it is a checkout of
the PR's repository.

Prefer a bare number with `--repo` set to the checkout the user runs `tuicr pr`
in. The session is keyed by the repository as the target spells it, so a URL or
slug whose owner or name differs in case, or that names a fork instead of its
upstream, creates a session that the user's `tuicr pr 42` never opens.

Pass the printed `path` to `--session` rather than the slug. A PR slug resolves
to the head its PR was last saved at, so a TUI still open at an older head of
the PR points the slug back at that head whenever it saves.

## Add Comments

Use flags for quick manual comments:

```bash
tuicr review add --session agavra/tuicr@main/worktree \
  --target-file src/main.rs \
  --line 42 \
  --side new \
  --type issue \
  "Handle the empty case here."
```

Target flags:

- omit `--target-file` for a review-level comment
- pass `--target-file <path>` for a file-level comment
- add `--line <n>` for a line comment
- add `--end-line <n>` for a range comment
- use `--side old|new` for inline comments
- use `--username <name>` to identify the comment author; otherwise tuicr uses
  the configured `username` or `"user"`

## Delete and clear comments

Delete one comment by id:

```bash
tuicr review delete --session agavra/tuicr@main/worktree --comment-id <id>
```

The id is the `id` field reported by `tuicr review comments`. Deleting a
comment that does not exist is an error. Only local drafts can be deleted: a
comment already pushed to the forge is refused with `Comment already pushed to
<forge> — read only in tuicr`. A comment of a dismissed thread
([Dismissing an agent thread](#dismissing-an-agent-thread)) is refused unless you pass
`--force`.

Clear every comment in a session:

```bash
tuicr review clearc --session agavra/tuicr@main/worktree
```

`clearc` keeps review marks. `clear` also resets them:

```bash
tuicr review clear --session agavra/tuicr@main/worktree
```

All three commands remove the session itself once nothing is left — no
comments and no review marks — the same cleanup the TUI performs on exit.
A session open in a running tuicr is kept, so an agent can empty it and keep
adding to it while the TUI watches. If the TUI created that session it removes
it on exit when still empty; otherwise the empty session stays behind, hidden
on the Sessions tab (`a` shows it, `dd` deletes it).

## Threads and questions for an agent

Local comments can have replies. A reply belongs to the thread of the comment it
answers, and threads are one level deep: a reply to a reply joins the same
thread. In the TUI, `a` on a local comment opens a reply; replies are drawn
right under their thread with `├─↳` in the box's top border, and a line can hold
several threads. Deleting a thread's first comment deletes its replies.

Threads stay local. Replies, and threads whose first comment has the `ask`
type, are never submitted to the forge and are left out of the clipboard
export. A session without replies or `ask` comments works exactly as before.

### Asking an agent

A comment of type `ask` is a question for an agent session that watches the
review. Define the type in `comment_types` (see
[CONFIG.md](CONFIG.md#comment-types)) so it can be picked with Tab:

```toml
{ id = "ask", label = "ask agent", definition = "Question for the watching agent session. The agent answers in the thread; no code changes." },
```

The agent runs `review watch`. It prints one JSON line for each thread that has
an `ask` comment and whose newest comment is not by the agent's author name,
then keeps reading the session and prints threads that start waiting later. A
thread is printed again when a new comment makes it wait again, such as a
follow-up question under an answer.

```bash
tuicr review watch --session <path> --agent Claude      # keeps running
tuicr review watch --session <path> --agent Claude --once   # print and exit
```

```json
{"thread_id":"<id>","location":"src/main.rs:42","path":"src/main.rs","start_line":42,"end_line":42,"side":"new","comments":[{"id":"<id>","comment_type":"ask","author":"user","content":"Why is this cloned?", "...": "..."}]}
```

The agent answers with a reply. The reply takes the thread's file, line and
side, so it needs no target flags (and refuses `--target-file` and `--input`):

```bash
tuicr review add --session <path> --reply-to <thread_id> --type reply \
  --username Claude "Because parse() takes ownership."
```

`--type` on `watch` names the question type (default `ask`); `--interval-ms`
sets how often the session is read (default 2000). Replies show `reply_to` in
`tuicr review comments`.

### New and seen agent comments

A local comment whose author is not the reviewer (`username` in the config, `user` by default)
reads as **new** in the TUI until the reviewer marks it seen. That covers an agent's review
comments and its answers to `ask` questions, so pass `--username` on every `review add`.

- A new comment carries `new` in its box badge (`[ISSUE @Claude new]`) and at the start of its
  comment navigator row. The status bar counts new comments (`NORMAL  3 new`), so an answer that
  arrives while the TUI is open shows up there.
- `u` / `U` jump to the next / previous new comment; `m` / `M` still stop on every comment.
- `s` on a comment marks its whole thread seen, and `s` again marks it new. It works in the diff,
  on a comment navigator row and on a `:summary` entry. `:seen all` marks everything.
- `:summary`'s **New** scope (`a` twice) lists what is left, including comments the diff does not
  draw.
- A mark holds the comment's id and a hash of its text, so a comment the agent rewrites is new
  again, and a later reply in a seen thread is new on its own.
- The reviewer's own comments and comments already submitted to the forge never count as new.
- Marks are saved with the session (`seen_remote_comments`, shared with the marks of remote PR
  comments) and are not reported by `review comments`.

### Dismissing an agent thread

`x` on a comment an agent started dismisses its whole thread; `x` again restores it. The reviewer
can reply to the comment first to say why. A dismissed thread leaves the diff, the comment
navigator, `m` / `u` navigation, the new count, the forge submit and the export, but stays in the
session as a record, so a later review can read it and not raise the same finding again.

- The status bar counts dismissed threads (`2 dismissed`). `:summary` in the All scope lists them
  dimmed with ` · dismissed`, and `x` there restores one. Only a draft thread someone else started
  can be dismissed; delete your own comments with `dd`.
- `tuicr review comments` reports `"dismissed": true` on every comment of a dismissed thread. A
  reply added to a dismissed thread is dismissed too.
- `tuicr review delete` refuses a dismissed comment unless given `--force`, and `clearc --type`
  leaves dismissed comments in place.
- Dismissed threads carry over to a new PR head like other drafts. The flag is stored on the
  comments (`dismissed`, omitted when `false`).

### Clearing questions and answers

`tuicr review clearc --type ask --type reply` (or `:clearc ask reply` in the
TUI) deletes the comments of those types. A thread whose first comment is
deleted goes with all its replies, so an `ask` thread disappears entirely, and a
normal comment with an `ask` question under it stays without its replies.
`clearc` with no `--type` clears every comment, as before.

## Marking hunks reviewed for the reviewer

The reviewer marks a hunk reviewed with `R` in the TUI. To speed a review up, an agent can list a
PR session's hunks and mark the boring ones reviewed too (imports, reformatting, the same edit
repeated across files), each with a short reason. Do this only when the reviewer asked for it. The
marks are ordinary reviewed-hunk marks: the hunk collapses, counts toward progress, and a file
whose hunks are all marked reads as reviewed. The reviewer sees every mark with who made it and
why, and can unmark any hunk with `R`.

In the TUI each marked hunk carries ` · Claude: Imports` after its header, `:marks` lists the
batches (one name, one reason) and unmarks a batch or a hunk with `x`, and a message announces
marks that arrive while it is open. A mark never stands on a hunk with a live local line comment:
the TUI reopens such a hunk whenever it loads, merges or saves one, so a mark made on a hunk that
has a comment is undone (see [KEYBINDINGS.md](KEYBINDINGS.md#review-progress)).

```bash
tuicr review hunks --session gh:owner/repo/pr/42 --repo /path/to/checkout --unreviewed
tuicr review mark --session gh:owner/repo/pr/42 --username "Claude" --reason "Imports" \
  'src/main.rs@hunk-content-v1:1c9e0f6a2b7d4e85:0' 'src/lib.rs@hunk-content-v1:77aa3b21c0de9f10:0'
tuicr review unmark --session gh:owner/repo/pr/42 --reason "Imports"
```

### Hunk ids

A hunk is named `<path>@<hunk key>`: the file's path as the session keys it, then the key tuicr
stores for a reviewed hunk (it hashes the hunk's content, so unrelated edits above it do not
change it). `review hunks` prints the id of every hunk. Split an id on its **last** `@`, since a
path may contain one and a key never does.

### `review hunks`

`tuicr review hunks --session <SESSION> [--repo <CHECKOUT>] [--path <PREFIX>] [--unreviewed]`

PR sessions only: any other session fails with `review hunks supports PR sessions only`. It
fetches the PR's diff the way `review open` does (same forge CLI, same `.tuicrignore` when
`--repo` is a checkout of the PR's repository), so the keys match the TUI's. It does not create
or change the session. When the PR has moved past the session's head it fails and asks you to run
`tuicr review open` again.

```json
{
  "session": "/Users/alice/Library/Application Support/tuicr/reviews/sessions/1c9e0f6a2b7d4e85.json",
  "head_sha": "4e1f0c2d9b8a7f6e5d4c3b2a1908f7e6d5c4b3a2",
  "progress": { "hunks": 14, "reviewed": 3, "agent_marked": 2 },
  "hunks": [
    {
      "id": "src/main.rs@hunk-content-v1:1c9e0f6a2b7d4e85:0",
      "path": "src/main.rs",
      "hunk": 1,
      "old_start": 1, "old_lines": 4, "new_start": 1, "new_lines": 5,
      "added": 1, "removed": 0,
      "reviewed": false,
      "comments": 0,
      "group": "9a41c07be2d3",
      "text": "@@ -1,4 +1,5 @@\n use std::io;\n+use std::fmt;\n fn main() {}\n"
    }
  ]
}
```

- `progress` counts every hunk of the PR before `--path` and `--unreviewed` apply. A hunk of a file
  the reviewer marked reviewed with `r` counts as reviewed.
- `hunk` is the 1-based position in the file; `added` and `removed` count changed lines.
- A reviewed hunk adds `reviewed_by`: `"agent"` with `agent` (the name given to `mark`) and
  `reason`, or `"user"`. A hunk reviewed only through the file-level `r` mark is `"user"` with
  `"file_reviewed": true`.
- `comments` is the number of local line comments that are not dismissed and sit on a line of the
  hunk (a range comment counts when any of its lines does). Never mark a hunk with `comments > 0`.
- `group` is a short hash of the hunk's changed lines only (`+` and `-` lines, trimmed, no context).
  It appears when at least two hunks of the PR share it, which finds the same edit repeated across
  files.
- `text` is the hunk as unified diff text. A hunk with more than 40 changed lines has no `text`
  and carries `"truncated": true`; read it from the diff if you need it.
- `--path` keeps hunks whose path starts with the prefix; `--unreviewed` keeps hunks nobody has
  marked.

### `review mark`

`tuicr review mark --session <SESSION> --reason <TEXT> [--username <NAME>] <ID>...`

It reads and writes the session file only, so it works for any session and fetches nothing. For
each id the path must be a file of the session, and the key is stored as a reviewed hunk with
the agent's name (`--username`, default `agent`) and the reason.

- `--reason` is required and trimmed, at most 120 characters. It is a label the reviewer reads on
  the hunk, such as `Imports` or `Same rename as in other files`, not an explanation.
- A hunk that is already reviewed, by the reviewer or an agent, is left as it is.
- A key the current diff does not hold is stored all the same; the TUI drops it when it loads.

```json
{ "marked": 2, "already_reviewed": 1, "unknown": ["src/gone.rs@hunk-content-v1:0000000000000001:0"] }
```

`unknown` lists the ids whose path is not a file of the session, and is omitted when empty. A
malformed id (no `@`) fails the whole command and nothing is saved.

### `review unmark`

`tuicr review unmark --session <SESSION> (<ID>... | --reason <TEXT> | --all)`

Takes exactly one selector: hunk ids, every mark whose reason is exactly `--reason`, or `--all`.
It removes agent marks only. A selected hunk the reviewer marked stays reviewed.

```json
{ "unmarked": 2, "left_user_marks": 1, "not_marked": 0 }
```

### How the marks are stored

Each file in the session gets `agent_hunk_marks`, from hunk key to `{ "by", "reason" }`, omitted
when empty. The key is also in `reviewed_hunks`, so everything that reads reviewed hunks works
unchanged. An entry whose key is not reviewed is stale and dropped when the session loads or the
hunk disappears from the diff. Pressing `R` on an agent-marked hunk unmarks it, and a mark made
with `R` never has an entry. A PR's new head keeps the agent mark of every hunk that is still in
the diff. An agent's edit to the session file while the TUI is open merges in like other review
marks. A session that holds only agent marks counts as having review state, so `unmark` removes
it when it becomes empty and no TUI has it open, as `delete` does.

## A guide for the reviewer

A reviewer can ask for a pull request in the order its changes matter, from the most important
to the least, with a short explanation of each part. tuicr does not decide that order: an agent
writes it into the session as a **guide**. A guide is an overview plus an ordered list of
**stops**; a stop has a title, a note, and the ids of its hunks (from `review hunks`, so PR
sessions in practice). tuicr labels the hunks, walks the reviewer through them in the guide's
order, and shows the notes. The diff and the file tree keep their order: nothing is reordered or
hidden.

```bash
tuicr review hunks --session gh:owner/repo/pr/42 --repo /path/to/checkout
tuicr review guide set --session gh:owner/repo/pr/42 --username "Claude" --input @guide.json
tuicr review guide show --session gh:owner/repo/pr/42
tuicr review guide clear --session gh:owner/repo/pr/42
```

### `review guide set`

`tuicr review guide set --session <SESSION> [--username <NAME>] --input <JSON|@FILE|->`

Stores the guide, **replacing** the one there. `--username` names its author (default `agent`).
`--input` takes literal JSON, `@path/to/file.json`, or `-` for stdin:

```json
{
  "overview": "Adds round tracking to the game loop.",
  "stops": [
    { "title": "Round state machine",
      "note": "The new states and their transitions. Stop 3's handler drives them.",
      "hunks": ["src/round.rs@hunk-content-v1:1c9e0f6a2b7d4e85:0",
                "src/round.rs@hunk-content-v1:77aa3b21c0de9f10:1"] },
    { "title": "Imports",
      "hunks": ["src/main.rs@hunk-content-v1:9a41c07be2d34f11:0"] }
  ]
}
```

```json
{ "stops": 2, "hunks": 3, "replaced": false }
```

`overview` and `note` are optional. Texts are trimmed. Refused, with a message naming the
offender, and nothing saved:

- a field the payload does not define (a typo such as `"note "` fails instead of being dropped);
- an id without `@`, or whose path is not a file of the session (up to five are listed);
- an overview over 2000 characters, a note over 1000;
- no stops, or more than 50;
- a title that is empty, longer than 80 characters, or holds a line break;
- a stop without hunks;
- a hunk named twice, in one stop or in two (`hunk <id> is in stops 2 and 4`).

A key that the current diff does not hold, on a path the session has, is accepted: the TUI counts
that hunk as not in view.

### `review guide show` and `review guide clear`

`show` prints `{ "guide": null }`, or the guide in the shape `set` takes plus `by`:

```json
{ "guide": { "by": "Claude", "overview": "...", "stops": [ { "title": "...", "note": "...", "hunks": ["..."] } ] } }
```

`clear` prints `{ "cleared": true }` (`false` when there was none). A session left with nothing
else is then removed when no TUI has it open, as `unmark` does.

### What the reviewer sees

- A message when a guide arrives while the TUI is open: `Claude wrote a guide: 6 stops · :guide
  opens it` (or `The guide was removed`).
- Each guide hunk's header ends with a dimmed ` · 2/6 Round state machine`: the stop's number,
  the number of stops, the title (cut at 40 characters). After an agent's mark label when the hunk
  has both.
- `t` jumps to the next hunk in the guide's order that is not reviewed, across files; `T` goes
  back. The status line says `Stop 2/6 · Round state machine · hunk 1/3`.
- `:guide` (or `<leader>g`) opens a popup with the overview, one row per stop with its progress,
  and the selected stop's note; `Enter` jumps to the stop. A last row counts the hunks no stop
  names.

See [KEYBINDINGS.md](KEYBINDINGS.md#review-guide).

### How the guide is stored

The session gets a `guide` field in the shape `show` prints, omitted when there is none. `review
clear` and `clearc` keep it: only `guide clear` removes it. A session that holds only a guide
counts as having review state. The TUI never edits a guide, so when the CLI writes one while the
TUI is open, the TUI takes the CLI's version whole, and the TUI's own saves do not overwrite it.
A PR's new head keeps the guide: hunk keys hash the hunk's content, so stops over unchanged hunks
still match and the rest read as not in view. Run `guide set` again after the head moves.

## JSON Input

For machine input, pass a JSON payload with `--input`. The value can be literal
JSON, `@path/to/payload.json`, or `-` to read stdin.

```bash
tuicr review add --session agavra/tuicr@main/worktree --input - <<'JSON'
{
  "type": "issue",
  "content": "Handle the empty case here.",
  "file": "src/main.rs",
  "line": 42,
  "side": "new"
}
JSON
```

Flat JSON fields:

- `content`: required comment text
- `type` or `comment_type`: comment classification, defaults to `none` (untyped, no `[TYPE]` tag)
- `file`: file path; omit for a review-level comment
- `line`: line number for a line comment
- `start_line` and `end_line`: range bounds
- `side`: `old` or `new`, defaults to `new`
- `username` or `author`: comment author; uses the same fallback as
  `--username`

Nested targets are also accepted:

```json
{
  "comment_type": "suggestion",
  "content": "This range can be simplified.",
  "target": {
    "type": "line_range",
    "file": "src/main.rs",
    "start_line": 10,
    "end_line": 14,
    "side": "old"
  }
}
```

Target types:

- `review`
- `file`
- `line`
- `line_range` or `range`

Inside `target`, `kind` is accepted as an alias for `type`, and `-` is read as `_`, so
`"kind": "line-range"` works. When `type` is omitted it is inferred from the
fields present: no `file` means `review`, `file` alone means `file`, a `line` or
`start_line` means `line`, and an added `end_line` means `line_range`.

## Output

`list` returns a JSON array:

```json
[
  {
    "slug": "agavra/tuicr@main/worktree",
    "kind": "local",
    "path": "/Users/alice/Library/Application Support/tuicr/reviews/sessions/9f6c1b3e09a54e2a.json",
    "updated_at": "2026-05-22T17:20:00.123456+00:00",
    "comment_count": 1,
    "reviewed_count": 0,
    "file_count": 3,
    "anchor": "main",
    "active": true
  }
]
```

With `--all`, PR sessions appear alongside local ones with `"kind": "pr"` and a
PR slug:

```json
[
  {
    "slug": "gh:slatedb/slatedb/pr/1745",
    "kind": "pr",
    "path": "/Users/alice/Library/Application Support/tuicr/reviews/sessions/172e168db0d525e5.json",
    "updated_at": "2026-05-22T17:20:00.123456+00:00",
    "comment_count": 0,
    "reviewed_count": 0,
    "file_count": 12,
    "anchor": "pr/1745",
    "active": false
  }
]
```

`comments` returns a JSON array:

```json
[
  {
    "id": "79c9b3e1-0a7a-4efe-9d43-f7085d7c1a82",
    "location": "src/main.rs:42",
    "path": "src/main.rs",
    "start_line": 42,
    "end_line": 42,
    "side": "new",
    "comment_type": "issue",
    "author": "alice",
    "lifecycle_state": "local_draft",
    "created_at": "2026-05-22T17:20:00.123456+00:00",
    "content": "Handle the empty case here."
  }
]
```

`open` returns one object, described in
[Open a PR session without the TUI](#open-a-pr-session-without-the-tui).

`add` returns the new comment as a single object with the same fields as one
`comments` entry (not an array).

`delete` returns the id it removed:

```json
{
  "deleted": "79c9b3e1-0a7a-4efe-9d43-f7085d7c1a82"
}
```

`clearc` and `clear` return how many comments they removed and how many files
lost review marks (`unreviewed` is always `0` for `clearc`):

```json
{
  "cleared": 3,
  "unreviewed": 1
}
```

Timestamps are RFC 3339 in UTC with a `+00:00` offset and, when nonzero,
sub-second digits.

The `author` field is the username stored with the comment. It is present in
the JSON emitted by both `review add` and `review comments`.
