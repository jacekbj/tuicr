# Fork changes

Features and fixes in this fork (`jacekbj/tuicr`) that are not in upstream
`agavra/tuicr`. Newest first. Upstream's own history is in `CHANGELOG.md`,
which git-cliff generates; this file is kept separately so upstream merges
don't conflict with it.

Each entry says what changed, how to use it, and where it landed.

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
