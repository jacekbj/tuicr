# Fork changes

Features and fixes in this fork (`jacekbj/tuicr`) that are not in upstream
`agavra/tuicr`. Newest first. Upstream's own history is in `CHANGELOG.md`,
which git-cliff generates; this file is kept separately so upstream merges
don't conflict with it.

Each entry says what changed, how to use it, and where it landed.

## 2026-12-03: `[` / `]` jump to hunks still to review

Not merged yet (branch `feat/unreviewed-hunk-nav`).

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

Not merged yet (branch `feat/unreviewed-hunk-nav`).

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

Not merged yet (branch `fix/per-view-file-reviewed`).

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
