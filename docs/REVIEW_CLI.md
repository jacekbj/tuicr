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
<forge> — read only in tuicr`.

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

### Clearing questions and answers

`tuicr review clearc --type ask --type reply` (or `:clearc ask reply` in the
TUI) deletes the comments of those types. A thread whose first comment is
deleted goes with all its replies, so an `ask` thread disappears entirely, and a
normal comment with an `ask` question under it stays without its replies.
`clearc` with no `--type` clears every comment, as before.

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
