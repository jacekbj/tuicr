# Keybindings

Full reference. Press `?` inside tuicr for an in-app version of this list.

`<leader>` defaults to `;`. Override it with `leader = ","` in `~/.config/tuicr/config.toml`.

## Navigation

| Key | Action |
|-----|--------|
| `j` / `↓` | Scroll down |
| `k` / `↑` | Scroll up |
| `h` / `←` | Scroll left |
| `l` / `→` | Scroll right |
| `Ctrl-e` / `Ctrl-y` | Scroll the view down / up one line; the cursor moves only to stay on screen |
| `Ctrl-d` / `Ctrl-u` | Half page down / up |
| `Ctrl-f` / `Ctrl-b` / `PageDown` / `PageUp` | Full page down / up |
| `g` / `G` | Go to first / last file |
| `{N}G` | Go to source line N in current file |
| `{N}{motion}` | Vim-style count prefix — repeats `j` / `k` / `h` / `l` / `{` / `}` / `[` / `]` `N` times |
| `{` / `}` | Jump to previous / next file |
| `<leader>p` | Open the file picker (see below) |
| `[` / `]` | Jump to previous / next hunk still to review, skipping hunks marked with `R` and reviewed files (`:prev-hunk` / `:next-hunk` stop on every hunk shown, marked or not) |
| `t` / `T` | Jump to the next / previous hunk still to review in the review guide's order, across files (see [Review guide](#review-guide)) |
| `<leader>g` | Open the review guide (`:guide`) |
| `m` / `M` | Jump to next / previous comment, PR conversation comments included; they stop on folded bot comments and skip comments by hidden authors |
| `u` / `U` | Jump to next / previous comment not yet marked seen (`s`), wrapping around: remote comments, and local comments someone else wrote ([REVIEW_CLI.md](REVIEW_CLI.md#new-and-seen-agent-comments)) |
| `/` | Search within diff (case-insensitive regex); matches on diff content are highlighted and the status bar shows the `[current/total]` position (headers, comments, and PR info are searchable but not highlighted). A folded bot comment matches on its full text (the hit lands on its stub); a comment by a hidden author never matches |
| `n` / `N` | Next / previous search match (wraps around) |
| `Esc` | Clear search-match highlighting; the pattern is kept so `n` / `N` still work |
| `Enter` | Expand or collapse hidden context between hunks |
| `Shift-Enter` | Expand the whole gap at the cursor at once (or collapse it) |
| `zt` | Scroll cursor to top of screen |
| `zz` | Center cursor on screen |
| `zb` | Scroll cursor to bottom of screen |
| `za` | Fold or unfold the bot comment at the cursor (PR mode; authors set to `collapse` in `comment_authors`, see [GITHUB.md](GITHUB.md#bot-comments-collapse-or-hide)) |
| `zo` / `zc` | Unfold / fold the bot comment at the cursor (PR mode) |
| `zR` / `zM` | Unfold / fold every bot comment (PR mode); `zr` / `zm` do the same. Before these existed, each fell through to its second key (`zr` to `r`, marking the file reviewed) |
| `Ctrl-l` | Clear and redraw the whole screen |

`Ctrl-l` works in every mode, including while typing a comment, a `:` command or
a search. Use it when the terminal leaves stale text on screen, for example after
a font size change in a window that wasn't visible. tuicr also redraws in full
whenever the terminal reports a resize.

`Ctrl-c` also works in every mode: the first press shows "Press Ctrl+C again to
exit" (and cancels a comment being typed), and a second press within 2 seconds
quits at once, without the unsaved-changes warning `:q` gives.

## File picker

`<leader>p` opens a popup over the diff that lists the files in the review, so you
can jump to one without showing the file list. It lists only the files on screen:
the file tree's `i` / `e` filters and hidden reviewed files (`:set reviewed!`)
apply. The diff's current file starts selected.

| Key | Action |
|-----|--------|
| `j` / `↓` | Select next file |
| `k` / `↑` | Select previous file |
| `/` | Filter paths by case-insensitive substring; the list narrows as you type. `↑` / `↓` move the selection, `Enter` opens it and closes, `Esc` drops the filter and keeps the popup open |
| `Enter` | Open the selected file, the same as `Enter` in the file tree: a reviewed or collapsed file opens with its marks kept (single-file view switches to it) |
| `Esc` | Close without moving |

## Diff search

Diff `/` search uses the Rust `regex` syntax, case-insensitively by default,
like the file-tree include/exclude filters. For example, `foo|bar` matches either
word, `^fn\s+` finds function declarations, and `foo\.bar` matches a literal dot.
Plain-text searches keep their existing Unicode case folding. The same compiled
pattern drives navigation and highlighting in both diff layouts; side-by-side
columns are matched independently. Zero-width matches (such as `^`) are navigable
but have no characters to highlight. An invalid expression reports an error
without moving the cursor or replacing the previous valid search; `n` / `N` can
still repeat that search. File-tree and help `/` searches remain text searches.

## Help

Press `?` to open help. With `help_pinned` set, it opens with a `Pinned`
section holding copies of the rows you chose; the rows also stay in their own
sections. See [Pinned help rows](CONFIG.md#pinned-help-rows).

| Key | Action |
|-----|--------|
| `/` | Search within help (case-insensitive) |
| `n` / `N` | Next / previous help search match |
| `j` / `k` | Scroll down / up |
| `h` / `l` | Pan left / right |
| `Ctrl-d` / `Ctrl-u` | Half page down / up |
| `Ctrl-f` / `Ctrl-b` / `PageDown` / `PageUp` | Full page down / up |
| `g` / `G` | Go to top / bottom |
| `q` / `?` / `Esc` | Close help |

## File tree

| Key | Action |
|-----|--------|
| `Space` | Toggle the directory; on a file, expand or collapse it in the diff (as `Space` in the diff) while focus stays in the tree; the diff scrolls to it |
| `Enter` | Toggle the directory; on a file, open it in the diff and focus the diff. A reviewed, generated or collapsed file opens with its marks kept and folds back when you move to another file |
| `o` | Expand all directories |
| `O` | Collapse all directories |
| `i` | Filter to files matching a regex (include) |
| `e` | Filter out files matching a regex (exclude) |
| `I` | Clear the include filter |
| `E` | Clear the exclude filter |
| `/` | Search file paths (substring) |
| `n` / `N` | Next / previous file-path match |

These keys are only active while the file tree is focused — in the diff, `i` still
edits the comment at the cursor and `/` still searches the diff.

### Review progress

The tree title reports progress three ways: files reviewed, and the share of
hunks and of changed lines reviewed (`Files · 3/12 · 41% hunks · 37% lines`). A
file is reviewed when it is marked with `r` or every one of its hunks is marked
with `R`; it is then checked in the tree and collapsed like any reviewed file,
and `r` on it reopens it, dropping those hunk marks. A hunk counts when its file
is reviewed or the hunk itself is marked with `R`; lines are the added and
removed lines of those hunks, context left out.
Percentages round down, so `100%` means nothing is left. The tree widens to fit
the title within its usual cap; when it cannot, the title shortens to
`Files · 3/12 · 41%h · 37%l`, then to `Files · 3/12`. A diff with no hunks (only
binary files, say) shows the files count alone.

A hunk marked with `R` folds to its `✓ @@` header. In a reviewed file you have
opened (`Enter` in the tree or the file picker, a click on its tree row, `Space`,
a summary jump, or single-file view), its marked hunks show their code, dimmed,
so a file reviewed hunk by hunk can still be read. `[` / `]` still skip them and
the progress counts are unchanged; opening a file never changes a mark.

A hunk an agent marked reviewed (`tuicr review mark`, see
[REVIEW_CLI.md](REVIEW_CLI.md#marking-hunks-reviewed-for-the-reviewer)) is an ordinary marked hunk
that also says who and why, dimmed, after its header: `✓ @@ -1,4 +1,5 @@ · Claude: Imports`, in
both diff views, folded or open. A file that reads reviewed only because all its hunks are marked,
at least one by an agent, carries `· agent: Imports` on its collapsed header (`agent: 3 hunks` when
the agent's reasons differ). `R` on a marked hunk unmarks it, as for your own marks. An agent's mark
never stands on a hunk with a live local line comment (not dismissed, on a line of the hunk, on the
side the comment was made on): a load, a reload, an external merge or a comment you save reopens the
hunk, with the message `Reopened 2 agent-marked hunks that have comments`; your own `R` marks stay.
When marks arrive while tuicr is open, the status line says so (`Claude marked 14 hunks reviewed ·
:marks lists them`) and the cursor keeps its place.

### Review guide

An agent can write a reading order into the review (`tuicr review guide set`, see
[REVIEW_CLI.md](REVIEW_CLI.md#a-guide-for-the-reviewer)): stops, most important first, each with a
title, a note and its hunks. The diff and the tree keep their order. Each guide hunk's header ends
with its stop, dimmed: `@@ -1,4 +1,5 @@ · 2/6 Round state machine` (after an agent's mark label when
it has one). `t` jumps to the next hunk of the guide that is not reviewed (by `R`, or by `r` on its
file), in the guide's order and across files, and the status line says where you are: `Stop 2/6 ·
Round state machine · hunk 1/3`. `T` goes back. Both start from the guide hunk under the cursor, or
from the start (the end for `T`) when the cursor is on none, and stop at the end without wrapping.
Like a `:marks` jump, they reveal a folded hunk and leave single-file view. Hunks the guide does not
name are not visited; `]` walks them. `:guide` (or `<leader>g`) opens a popup with the overview, a row
per stop (`✓ 1. Schema change   2/2 reviewed`, with `· 2 not in this view` for hunks this diff does
not hold), a last row for the hunks no stop names, and the selected stop's note; it opens on the
stop under the cursor. When a guide arrives while tuicr is open, the status line says so (`Claude
wrote a guide: 6 stops · :guide opens it`).

### Filtering

`i` and `e` take case-insensitive regexes matched against each file's **full
relative path** (`^src/`, `\.rs$`, `test|spec`). Both can be active at once:
include runs first, then exclude removes from what's left.

A filter is not just a tree view — hidden files also disappear from the diff
pane, from `{`/`}` file navigation, `[`/`]` hunk navigation, and from the file
and `+/-` counts in the header. The tree title reports how much is hidden
(`Files · 2/12 · 12 of 58`), and the active patterns show in its bottom border.

Enter applies, `Esc` cancels, `Ctrl-u` clears the line. Reopening a prompt
pre-fills the pattern already applied, so submitting an emptied buffer is the
same as `I` / `E`. An invalid regex reports the error and leaves the prompt open
so it can be fixed. Comments on hidden files are not deleted and still export —
filters are a view, not an edit.

Filters are session-local: they are not written to the review session and reset
when tuicr restarts, but they survive a `:e` reload.

### Hiding reviewed files

`:set noreviewed` / `:set reviewed` / `:set reviewed!` (or the bare `:reviewed`)
hide or show files already marked reviewed with `r`. There is deliberately no
single-key binding: `H` is a vim motion, and this is a command-only feature. Like
`i` / `e`, hidden files leave the tree, the diff pane, `{`/`}` and `[`/`]`
navigation, `/` search, and the `+/-` counts in the header — so the header reports
the diff still left to review.

Two things stay deliberately unaffected. The tree title keeps counting reviewed
files in its `reviewed/total` fraction, since scoping it to the visible rows would
collapse it to `0/n` exactly when progress matters most; the bottom border carries
a `reviewed hidden` cue instead. And a file with only some of its hunks marked
with `R` is not hidden: a file hides once it is marked with `r` or every one of
its hunks is marked with `R`.

While hiding, `r` becomes a burn-down loop: marking the file you are reading moves
you to the next unreviewed file, wrapping at the end. A hidden file cannot be
un-reviewed, because `r` can no longer reach it — `:set reviewed` brings it back.
Start a session with them hidden via `show_reviewed = false` in `config.toml`.

### Search

`/` moves only the tree selection to the next matching path, expanding collapsed
parents as needed, and leaves the diff viewport where it was — press `Enter` to
open it in the diff. `n` / `N` step matches and wrap around. Search only ever
considers files that pass the active filters.

## Panel focus

| Key | Action |
|-----|--------|
| `Tab` / `Shift-Tab` | Cycle focus forward / backward between file list, comment navigator, diff, and commit selector |
| `<leader>h` | Move focus one panel left (side-by-side: new side → old side → file list; mirrored when `file_list_position = "right"`) |
| `<leader>l` | Move focus one panel right (side-by-side: file list → diff → old side → new side; mirrored when `file_list_position = "right"`) |
| `<leader>k` | Move focus up (comments to files, or diff/files to commit selector when visible) |
| `<leader>j` | Move focus down (files to comments when visible, otherwise diff) |
| `<leader>e` | Toggle file list visibility |
| `<leader>f` | Toggle single-file view (also `:focus` / `:f`) |
| `<leader>s` | Toggle commit selector visibility (also `:set commits!`) |
| `<leader>n` | Toggle relative line numbers (also `:set relativenumber!`) |
| `Enter` | Open the selected file (when file list is focused) |

## Comment navigator

Shown below the file tree when local comments or visible remote PR threads exist.
The title shows the selected comment's position and the total (`Comments · 17/38`).

| Key | Action |
|-----|--------|
| `j` / `k` | Move selection |
| `h` / `l` | Scroll rows left / right |
| `Enter` | Jump to selected comment |
| `s` | Mark the selected comment seen, or new again: a remote comment, or a local one someone else wrote |
| `x` | Dismiss the selected agent thread |

A row the reviewer has not seen yet reads `new` right after its type letter, before the path
(`N new ● src/main.rs:42`), so the tag stays in view however long the path is
([GITHUB.md](GITHUB.md#new-and-seen-comments), [REVIEW_CLI.md](REVIEW_CLI.md#new-and-seen-agent-comments)).

## Review actions

| Key | Action |
|-----|--------|
| `r` | Toggle file reviewed (on the PR description: mark it reviewed and collapse it to one row) |
| `R` | Toggle hunk reviewed (marking a file's last open hunk reviews the file); the hunk folds to its header, except in an opened reviewed file, where its code shows dimmed |
| `x` | Dismiss the thread of the agent comment at the cursor, or restore it: it leaves the diff, the navigator, the counts, the submit and the export ([REVIEW_CLI.md](REVIEW_CLI.md#dismissing-an-agent-thread)) |
| `s` | Mark the comment at the cursor seen, or new again: a remote comment ([GITHUB.md](GITHUB.md#new-and-seen-comments)), or the thread of a local comment someone else wrote ([REVIEW_CLI.md](REVIEW_CLI.md#new-and-seen-agent-comments)) |
| `Space` | Expand / collapse the file under the cursor, independent of reviewed/generated status (diff panel; no effect in single-file view; also `Space` on a file row in the tree) |
| `c` | Add line comment (or file comment if not on a diff line) |
| `C` | Add file comment |
| `<leader>c` | Add review comment |
| `v` / `V` | Enter visual mode for range comments |
| Paste | Start a line comment on the cursor line holding the pasted text (diff focused) |
| `dd` | Delete comment at cursor (a thread's first comment takes its replies with it); on your own Gerrit draft, asks to confirm and deletes it from Gerrit |
| `i` | Edit comment at cursor (vim: text cursor at start) |
| `A` | Edit comment at cursor with text cursor at end (vim mode only) |
| `a` | Reply in the thread of the local comment at cursor; replies are drawn under the thread with `├─↳` (see [REVIEW_CLI.md](REVIEW_CLI.md#threads-and-questions-for-an-agent)) |
| `e` | Open focused file in `$EDITOR` |
| `<leader>v` | Open focused file in `$EDITOR` in a Zellij pane to the right |
| `<leader>x` | Open focused file in `$EDITOR` in a Zellij pane below |
| `y` | Copy review to clipboard |
| `Y` | Copy the comment at cursor to clipboard |

Pasting text (bracketed paste) outside a text input opens a comment the way
`c` does and fills it with the pasted text, so voice-to-text tools that paste
their transcript don't need `c` first. On a mouse or visual selection it opens a
range comment instead. Newlines are kept, and the comment stays open to finish
or save; with `comment_vim` it opens in Insert mode. With no diff line under the
cursor (a file or hunk header) the paste is dropped, like `c`. While a comment
or a prompt (`:`, `/`, the file-tree, theme-picker and file-picker filters) is
open, the text goes there.
A paste also cancels a half-typed key sequence (`z`, `Z`, `d`, the leader, a
count, or a first `Ctrl+C`), so the key after it can't finish one.

In PR review, `r` with the cursor anywhere on the PR description marks the
description reviewed and collapses it to its `═══ ✓ PR #N title` row; `r` on that
row expands it again. The mark is saved with the session like a file's reviewed
mark (`:w`), carries over when the PR gets new commits, and `:clear` resets it.

Files marked `linguist-generated` or `gitlab-generated` in `.gitattributes` start
collapsed to their header, labelled `[generated]`. `Space` in the diff expands or
collapses the file under the cursor, whether it is generated, reviewed, or neither,
without changing its reviewed mark. Pressing `r` on the file, `:clear`, or a change to
the file's diff drops that override, so new or freshly reviewed changes fall back to
the default. A collapsed header shows how many comments its hidden body holds
(`· 2 comments`); `c`/`C` on the header, a summary jump, `Enter` in the tree or the
file picker, a click on its tree row, or `--line` opens the file until the cursor
moves to another file, when it folds back. `Space` on an opened file collapses it;
`Space` again keeps it open.
`:set nogenerated` shows every generated file; see
[Generated files](CONFIG.md#generated-files) for the config.

`e` opens the file at the cursor's line. Terminal editors (`vim`, `nvim`, `nano`, …)
take over the screen and tuicr reloads the diff once they exit. Windowed editors
(`code`, `cursor`, `zed`, `subl`, …) open in their own window while tuicr stays on
screen; reload with `:e` after editing. Adding `--wait` to the editor command opts a
windowed editor back into the blocking behaviour. Set the `editor` config key to
override `$EDITOR`.

Inside Zellij, `<leader>v` (`:vsplit`) and `<leader>x` (`:split`) open a terminal
editor in a new pane to the right of tuicr's or below it, at the same line `e` would,
and the pane closes when the editor exits. tuicr stays on screen; reload with `:e`
after editing. Outside Zellij they only show a warning. Windowed editors open their
own window as they do with `e`.

In PR review `e` opens the revision under review, not whatever the checkout
happens to hold. When the local file *is* that revision you get the real file and
your edits land in it; otherwise — wrong branch checked out, file added or deleted
by the PR, no checkout at all — tuicr writes a read-only copy of the PR's content
to a private per-user cache directory and opens that, so the text and the line the cursor sits on
match the diff. The status bar names which one you got, e.g.
`Opened src/main.rs @ 1a2b3c4 (read-only PR copy)`. Binary files are only opened
from the checkout, never copied.

A copy lives outside the repository, so the editor's language server finds no
project around it: imports do not resolve and go to definition does not work. The
first time a PR head's copy opens, a warning says so with the reason, e.g.
`Read-only PR copy, no code navigation: checkout 9f8e7d6, PR head 1a2b3c4` (or: the
file has local changes, it differs from the PR head without any change git sees,
such as line endings or Git LFS, or there is no checkout). It stays until the next
message, or until a PR reload, range load or submit starts. `:messages` shows the
full explanation and how to get the real file: check out the PR head
(`gh pr checkout <N>`, `glab mr checkout <N>`, `tea pr checkout <N>`, or the commit),
run `tuicr pr` from a worktree there, or stash the local changes. Later opens for
the same head show only the message above. A file the PR deletes gets no warning,
since no checkout of the PR head holds it.

## Visual mode

| Key | Action |
|-----|--------|
| `j` / `k` | Extend selection down / up |
| `Ctrl-d` / `Ctrl-u` | Extend selection by half a page down / up |
| `Ctrl-f` / `Ctrl-b`, `PageDown` / `PageUp` | Extend selection by a full page down / up |
| `c` / `Enter` | Create comment for selected range |
| `s` | Start an editable suggestion prefilled with the selected code lines |
| Paste | Create comment for selected range holding the pasted text |
| `y` | Copy the selected source lines to the clipboard and leave visual mode |
| `Esc` / `v` / `V` | Cancel selection |

Range comments must stay within one file: if the selection spans files, `c` / `Enter` warns "Invalid selection" and cancels visual mode without creating a comment.

In side-by-side view the selection stays in the pane it started in: the motions above skip rows that have no line on that side, and `y` copies only that pane's text.

Suggestions replace whole lines on the new side of a single diff hunk. Selections
across gaps (including deleted-only rows) or expanded context are rejected.
Unchanged context between added code blocks is included in the suggestion.
GitLab suggestions can include at most 100 lines above the final selected line.

## Comment mode

| Key | Action |
|-----|--------|
| `Tab` / `Shift-Tab` | Cycle comment type forward / backward (per `comment_types` order) |
| `Enter` / `Ctrl-Enter` / `Ctrl-s` | Save comment |
| `Shift-Enter` / `Alt-Enter` / `Ctrl-j` / `Ctrl-k` | Insert newline (with `comment_vim = true`, `Alt-Enter` saves instead) |
| `←` / `→` | Move cursor left / right |
| `↑` / `↓` | Move cursor up / down one displayed row (default editor) |
| `Ctrl-a` / `Home` / `Cmd-←` | Move cursor to line start |
| `Ctrl-e` / `End` / `Cmd-→` | Move cursor to line end |
| `Ctrl-←` / `Alt-←` / `Alt-b` | Move cursor one word left |
| `Ctrl-→` / `Alt-→` / `Alt-f` | Move cursor one word right |
| `Ctrl-w` / `Alt-Backspace` / `Cmd-Backspace` | Delete word |
| `Ctrl-u` | Clear the whole comment |
| `Esc` / `Ctrl-c` | Cancel |

In the default editor, Up/Down move through wrapped rows and explicit newlines.
The cursor keeps its column where possible and restores it after crossing a
shorter row. Horizontal movement or editing sets the column for subsequent
vertical movement. Up/Down stop at the first or last row.

With `comment_vim = true` the box uses [`edtui`](https://github.com/preiter93/edtui)
modal editing (Normal/Insert/Visual: `hjkl`, `w`/`b`/`e`, `dd`/`D`/`ciw`/`x`,
`u`/`Ctrl-r`, visual `v`+`y`/`d`/`p`). From Normal mode `:w` (or `Enter` twice)
saves and `:q` (or `Esc`/`q` twice) cancels — the first press arms the action
and the header shows a confirm hint. `Alt-Enter` (Option+Enter) accepts and
`Alt-Esc` discards directly (no double-press) — Alt is the one modified
`Enter`/`Esc` that reaches the app across terminals, including browser/web
terminals like zellij web. `Tab` cycles the comment type in Normal
mode and inserts `comment_tab_width` spaces (default 4) in Insert mode; `Ctrl-s`
also saves.

## Commands

In command mode,
`Tab` and `Shift-Tab` complete or cycle command names.

| Command | Action |
|---------|--------|
| `:{N}` | Jump to new-side line N in current file |
| `:o{N}` | Jump to old-side line N in current file (matches deletions) |
| `:w` (`:write`) | Save session |
| `:e` (`:reload`) | Reload diff files |
| `:edit` | Open focused file in `$EDITOR` |
| `:vsplit` (`:vs`) | Open focused file in `$EDITOR` in a Zellij pane to the right |
| `:split` (`:sp`) | Open focused file in `$EDITOR` in a Zellij pane below |
| `:clip` (`:export`) | Copy review to clipboard |
| `:clipq` | Copy review to clipboard and quit without saving, like `:q!` (stays open when nothing was copied) |
| `:file <path>` | Write the same review to `<path>`, replacing any file there (`~/` means home) |
| `:copy-url` | Copy the open PR URL to clipboard (PR mode) |
| `:summary` | Show all pending local-draft comments, or with `a` every comment of the review, then the ones not yet marked seen; `j`/`k` select, `dd` deletes, `s` marks seen, `x` dismisses or restores an agent thread, and `Enter` jumps |
| `:marks` | List the hunks agents marked reviewed, in batches (one agent, one reason: `Claude · Imports   14 hunks · 9 files`), each batch followed by its hunks that this view contains, as `path:line`; `j`/`k` select, `Enter` jumps to a hunk (or a batch's first), revealing it, `x` unmarks a batch (all its marks, in view or not) or a hunk, `Esc` / `q` close. No default key (`agent-marks`) |
| `:diff` | Toggle diff view (unified / side-by-side) |
| `:theme` | Open the runtime theme picker (live preview; `/` filters, `Enter` keeps it for the session, `Esc` reverts) |
| `:theme <name>` | Apply `<name>` for this session directly, without opening the picker |
| `:focus` (`:f`) | Toggle single-file view |
| `:guide` | Open the review guide an agent wrote: the overview, one row per stop with its progress (`  2. Round state machine   1/3 reviewed`), a row for the hunks no stop names, and the selected stop's note; `j`/`k` select, `Enter` jumps to the stop's first hunk still to review (its first when all are), revealing it, `Esc` / `q` close. Also `<leader>g` (`guide`) |
| `:next-hunk` / `:prev-hunk` | Jump to the next / previous hunk shown, marked with `R` or not (`]` / `[` skip marked ones); like `]` / `[`, they pass over collapsed files |
| `:stage` | Stage reviewed files (unstaged diffs only) |
| `:vim` (`:set vim!`) / `:novim` (`:set novim`) / `:set vim` | Toggle / disable / enable vim modal editing in the comment box (overrides `comment_vim`) |
| `:commits` (`:targets`) | Select commits to review |
| `:prs` | Open the review target selector on Pull Requests |
| `:sessions` (`:reviews`) | Resume a saved review for this checkout |
| `:submit` | Open submit picker (Comment / Approve / Request changes / Draft) |
| `:submit comment` | Submit a Comment review |
| `:submit approve` | Submit an Approve review |
| `:submit request-changes` | Submit a Request-changes review |
| `:submit draft` | Submit a Draft (pending) review |
| `:comments unresolved` | Show unresolved remote comments (PR mode, default) |
| `:comments all` | Show all remote comments including resolved and outdated |
| `:comments hide` | Hide remote comments in PR mode |
| `:set hiddenauthors` (`:comments showhidden`) / `:set nohiddenauthors` | Show / hide again the comments of authors `comment_authors` hides (PR mode, this session only) |
| `:set hiddenauthors!` | Toggle showing comments by hidden authors |
| `:seen` | Mark the comment at the cursor seen, or new again (a remote comment, or a local one someone else wrote) |
| `:dismiss` | Dismiss the agent thread at the cursor, or restore it (same as `x`) |
| `:seen all` | Mark every remote comment, and every local comment someone else wrote, seen |
| `:set wrap` | Enable line wrap in diff view |
| `:set wrap!` (`:wrap`) | Toggle line wrap in diff view |
| `:set relativenumber` / `:set norelativenumber` | Enable / disable relative rendered-row numbers |
| `:set relativenumber!` | Toggle relative rendered-row numbers |
| `:set worddiff` / `:set noworddiff` | Enable / disable word-level emphasis of changed words |
| `:set worddiff!` | Toggle word-level emphasis of changed words |
| `:set commits` | Show inline commit selector |
| `:set nocommits` | Hide inline commit selector |
| `:set commits!` | Toggle inline commit selector |
| `:set reviewed` | Show files already marked reviewed |
| `:set noreviewed` | Hide files already marked reviewed |
| `:set reviewed!` / `:reviewed` | Toggle files already marked reviewed |
| `:set generated` | Collapse files marked generated in `.gitattributes` |
| `:set nogenerated` | Show generated files |
| `:set generated!`, `:generated` | Toggle generated file collapse |
| `:set minimal` / `:set nominimal` | Enable / disable minimal UI (no header, idle footer, or diff frame) |
| `:set minimal!` | Toggle minimal UI |
| `:clear` | Clear all comments and reviewed marks |
| `:clearc` | Clear comments without clearing reviewed marks |
| `:clearc <type>...` | Clear only comments of these types (with the replies of those that start a thread), e.g. `:clearc ask reply` |
| `:help` (`:h`) | Open the help screen |
| `:messages` | Open full details for the current error, or for a warning marked `[:messages]` |
| `:version` | Show tuicr version |
| `:update` | Check for updates |
| `:q` (`:quit`) | Quit (warns on unsaved comments; discards review-only state unless the saved session holds comments, e.g. added by `tuicr review add`) |
| `:q!` (`:quit!`) | Force quit |
| `:x` / `:wq` | Save and quit (prompts to copy if comments exist; see `copy_on_quit`) |
| `ZZ` | Save and quit; when comments exist, copies the review to the clipboard without the prompt `:wq` shows (see `copy_on_quit`; stays open and reports the error if the save fails) |
| `ZQ` | Quit without saving |
| `?` | Toggle help |

Pressing bare `q` no longer quits by default; it prints a reminder to use `:q` instead. Set
`q_quits = true` to restore `q` as a quit key in review modes.

On a review opened from a symbolic revision expression (`tuicr -r main..HEAD`), `:e` resolves the
expression again before reloading. Commits made since the review opened join the same session:
reviewed marks on unchanged files stay, changed files reset, and comments remain. A range pinned
to explicit commit SHAs keeps its original commits. A combined review (`-r … -w`) keeps its
original range: `:e` refreshes only its staged/unstaged rows.

`:wq`, `:x`, and `ZZ` copy the review to the clipboard when comments exist. By default `:wq`/`:x`
ask first and `ZZ` copies without asking. Set `copy_on_quit = "always"` to never be asked, or
`copy_on_quit = "never"` to quit without copying, for example when an agent reads the comments
through `tuicr review`. `--stdout` always exports to stdout regardless of this setting.

The summary replaces the diff while leaving the file sidebar visible when it is open. The first
pending comment is selected when the summary opens. Use `j`/`k` to select the next
or previous comment and `g`/`G` to select the first or last; the view scrolls automatically to
keep the selection visible. `Ctrl-d`/`Ctrl-u` and `Ctrl-f`/`Ctrl-b` (or `PageDown`/`PageUp`)
scroll by half or full pages. `Enter` returns to the continuous diff and jumps to the selected
comment, leaving single-file view if necessary, while `Esc` or `q` returns without jumping. Reviewed files and hunks are revealed for the jump without
losing their reviewed state, and so is a file hidden by `:set noreviewed` or an `i`/`e`
pattern: it stays on screen until the next summary jump, with the setting unchanged.
Press `dd` to delete the selected local draft, including comments whose original file or line
is absent from the current diff. Other comments are kept. Return with `Esc` and use `:w` to
save the deletion, following the existing diff-view deletion workflow.

`a` switches the summary between **Pending** (local drafts not yet submitted, the default) and
**All**, and the choice holds until tuicr exits. All lists every comment in diff order: remote
review summaries, review-level comments and threads and PR conversation comments first, then each
file's comments and remote threads by line. It includes submitted local comments and every
remote thread whatever `:comments` shows; resolved threads are dimmed, and outdated ones are
labelled but not dimmed. `Enter` jumps to any of them. A thread that `:comments` hides is drawn
on its own for the jump, until the next summary jump or `:comments` command; `:comments` itself is
unchanged. A thread on a file the diff lacks is listed but cannot be jumped to. Remote and
submitted comments are read-only, so `dd` leaves them alone. Comments by authors that
`comment_authors` hides are listed dimmed with ` · hidden`, in full; `Enter` on one explains that
`:set hiddenauthors` draws them. In a thread the diff draws in part, each hidden comment carries
its own `@author · hidden` line.

`a` goes on from All to **New**: the entries you have not marked seen (remote comments, and
local comments someone else wrote), in All's order, then back to Pending. Every entry of All and
New that is new carries ` · new`. `s` marks the selected entry seen (again: new); in New it then
leaves the list. `s` on a local comment marks its whole thread. `x` dismisses the selected agent
thread, or restores it; dismissed threads are listed in All only, dimmed with ` · dismissed`
([REVIEW_CLI.md](REVIEW_CLI.md#dismissing-an-agent-thread)). See
[GITHUB.md](GITHUB.md#new-and-seen-comments) and
[REVIEW_CLI.md](REVIEW_CLI.md#new-and-seen-agent-comments).

The theme picker lists every bundled theme plus any local `*.toml` themes in the theme directory.
`j`/`k` move the selection and immediately repaint the UI with that theme (live preview) without
saving anything. `/` opens a filter prompt — type to narrow the list by substring, `Enter` applies
the filter and returns to navigation, `Esc` discards the filter edit without changing the list.
`Enter` on the picker itself keeps the currently previewed theme for the rest of the session. Like
other `:` toggles, the choice is not written to `config.toml`; set `theme = "<name>"` there to keep
it. `Esc` on the picker reverts the preview to whatever theme was active before it opened.

Not every forge supports every event:

| Event | GitHub | GitLab | Gitea | Bitbucket | Azure DevOps | Gerrit |
|---|---|---|---|---|---|---|
| `comment` | yes | yes | yes | yes | yes | yes |
| `approve` | yes | yes | yes | yes | yes (vote +10) | yes (vote +2) |
| `request-changes` | yes | yes | yes | yes | yes (vote -10) | yes (vote -1) |
| `draft` | yes | yes | yes | yes | yes (plain comment) | yes |

Bitbucket `draft` posts pending comments that the author publishes from Bitbucket's own UI.
Azure DevOps has no pending-review primitive, so `draft` posts as a plain comment with no vote.
Gitea requires a review summary for `request-changes` and `draft`, and for `comment` when there
are no inline comments; inline comments alone do not satisfy it. GitLab `draft` creates draft
notes that the author publishes from GitLab's own "Submit review" UI. Gerrit `draft` stores draft
comments that the author publishes from Gerrit's Reply UI.

GitLab, Bitbucket and Azure DevOps post a submit as several requests. If one fails midway, the
comments that already posted are locked and not posted again; the rest stay local drafts. Retry
with the same command. `:submit request-changes` may run with nothing left but the vote (a bare
retry); GitHub rejects an empty request-changes review, so it needs a comment there.

## Commit selection / review target selector

| Key | Action |
|-----|--------|
| `Tab` / `Shift-Tab` | Switch between Local, Pull Requests, and Sessions tabs |
| `j` / `k` | Move selection |
| `Space` | Toggle local commit selection |
| `Enter` | Confirm local commit range, open PR, load more PRs, or resume a saved review |
| `/` | Filter currently loaded PR rows locally |
| `r` | In Pull Requests tab, cycle all open PRs / PRs requesting your review (the `pr_search` query on GitHub when set) / (GitHub) PRs requesting you by name |
| `a` | In Sessions tab, show or hide saved reviews holding no progress |
| `dd` | In Sessions tab, delete the saved review under the cursor (asks to confirm) |
| `Esc` | Return to the diff |
| `:q` | Quit |

In a Git repo the Local tab always starts with "Unstaged changes" and "Staged changes" rows,
even when a side is empty. An empty row is dimmed and marked "(no changes)", here and in the
inline commit selector. Picking one opens an empty review that says "No staged changes" or
"No unstaged changes" in the diff pane for as long as it stays empty, and so does `:e` once a
side has emptied. The cursor starts on the first row with something to review, so `Enter` on a clean
tree still opens the newest commit. Jujutsu and Mercurial list a row only while its side has
changes.

In the Pull Requests tab, `r` steps through the list scopes the forge supports and
refetches the first page: all open PRs, then PRs requesting your review, then back. On
GitHub a third scope, `requested (me)`, sits between "requested" and "all": it lists only
PRs that request your review by name, leaving out requests made to a team you belong to.

The Sessions tab lists saved reviews for the current checkout, so you can pick one
instead of retyping the commit range it was opened with. Rows show the review target,
comment count, reviewed files, and age. Reviews with no comments and no reviewed files
are omitted; press `a` to show them. Selecting a saved PR review re-fetches it from the
forge, the same as opening it from the Pull Requests tab.

Opening a different local target (a commit selection on the Local tab, or a saved review
on the Sessions tab) first saves the review on screen, so its unsaved marks and comments
are kept. If that save fails, the switch is aborted and the current review stays open
with its unsaved changes. The commit pane of the replaced review is closed, and focus
returns to the diff if it was in that pane.

Press `dd` to delete the saved review under the cursor. tuicr asks to confirm first. The
review this tuicr has open can be deleted too: its comments and reviewed marks are dropped
with the file, and a later save starts a fresh review. A review open in *another* tuicr is
refused, since that process would write it straight back. Combine `a` with `dd` to clear
out empty sessions left behind by a crash, or by `tuicr review delete`/`clear` emptying a
review another tuicr had open.

## Inline commit selector

Shown at the top of the diff when reviewing multiple commits. Focus it with `<leader>k` or `Tab`.
When opening a GitHub PR or GitLab MR you have reviewed before, tuicr may preselect only commits
newer than your latest submitted review; commits already covered by that review are marked with
`✓`. Use `Space` to expand or adjust the range, or `Enter` to jump to a single commit. Bitbucket does not record which
commit an approval covered, so no commits are preselected there.

When exactly one commit is selected, its message is shown above its diff as a
`Commit Message (<sha>)` entry, in local and pull request reviews alike. A review of a single
commit, including a single-commit pull request, shows the message without the selector. Comments
on a commit message in a pull request are submitted in the review summary rather than inline.
When a pull request opens with a narrowed range, the message appears once the selected range has
loaded. When the PR's diff base or its known commit list changes, a reload resets the selection to
all commits.

A file's reviewed mark covers the diff you saw when you pressed `r`. Marked while one commit is
selected, the file is reviewed in that commit's view only: a later commit that changes it again
shows it unreviewed and expanded, and returning to the first commit shows the mark again. The same
goes for any narrowed range and for the whole range, so marking every commit one by one does not
mark the cumulative diff. Files without hunks (binary, too large, rename-only) are keyed to the
selected commits as well, so they do not carry over either. Hunk marks (`R`) follow the hunk's
content, so a hunk left unchanged by a later commit stays reviewed in every view that shows it.

| Key | Action |
|-----|--------|
| `j` / `k` | Navigate commits |
| `Space` | Toggle commit selection (updates diff) |
| `Enter` | Select only the commit under the cursor, unselecting the others (updates diff) |
| `(` / `)` | Cycle through individual commits |
| `Esc` | Return focus to diff |

## Confirm dialogs

| Key | Action |
|-----|--------|
| `y` / `Enter` | Yes |
| `n` / `Esc` | No |

## Submit

Bare `:submit` opens the action picker:

| Key | Action |
|-----|--------|
| `j` / `k` | Move between Comment / Approve / Request changes / Draft |
| `Enter` | Submit the selected event |
| `Esc` | Cancel |

When some local comments cannot be posted inline (their lines are not in the
forge's diff), a resolver lists them first:

| Key | Action |
|-----|--------|
| `j` / `k` | Move between comments |
| `Enter` / `Space` | Toggle the comment between "Move to summary" and "Omit" |
| `s` | Continue to the submit |
| `Esc` | Cancel the submit |

The final confirmation (`:submit <event>`) takes:

| Key | Action |
|-----|--------|
| `y` / `Enter` | Submit |
| `n` / `Esc` | Cancel |
| `r` | Reload the PR, when the modal warns that its head moved since the review opened |

## Mouse

Mouse support is on by default. Disable with `mouse = false` in config.

| Action | Effect |
|--------|--------|
| Wheel up / down | Scroll the panel under the cursor (file list, comment navigator, diff, commit list, or help popup) without moving the cursor line |
| Click on a file | Open that file in the diff, as `Enter` in the tree does (a reviewed or collapsed file opens with its marks kept and folds back when you move to another file) |
| Click on a directory | Expand or collapse it |
| Click on a diff line | Position the cursor on that line |
| Click on a commit | Toggle selection (or expand the row to load more) |
| Drag in diff | Highlight a range; press `y` to copy the selected source lines, or paste to comment on them |
| Cmd-click a remote comment badge (iTerm2) | Open the comment on the forge ([GITHUB.md](GITHUB.md#open-a-comment-on-github)) |

For full native terminal selection across the UI, hold your terminal's bypass modifier while dragging (usually **Shift** or **Option/Alt**, depending on the terminal).
