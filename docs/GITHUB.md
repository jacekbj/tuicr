# GitHub

tuicr reviews GitHub pull requests through the [GitHub CLI](https://cli.github.com/) (`gh`).

## Setup

Install `gh` and authenticate:

```bash
gh auth login
```

tuicr shells out to `gh` for every GitHub operation and stores no tokens of its own. Reviews are
submitted as whatever account `gh` is logged into. For GitHub Enterprise Server, log `gh` into
that host (`gh auth login --hostname ghe.example.com`); tuicr passes the host to `gh`.

## Open a pull request

```bash
tuicr pr                          # the PR for the branch checked out here
tuicr pr 125                      # a PR on this checkout's repository (a fork's upstream parent)
tuicr pr owner/repo#125           # a PR on another repository
tuicr pr https://github.com/owner/repo/pull/125
tuicr pr 125 --remote upstream    # resolve the repository from a named remote
```

`tuicr` with no arguments opens the review target selector; its Pull Requests tab lists open PRs,
and `r` cycles all open PRs, PRs requesting your review (or the `[forge] pr_search` query when set),
and PRs requesting you by name (leaving out team requests). See [KEYBINDINGS.md](KEYBINDINGS.md#commit-selection--review-target-selector).

GitHub is the fallback forge: a remote whose host no other forge claims is treated as GitHub,
which is how Enterprise hosts are picked up. `--repo-url` overrides detection
([CLI.md](CLI.md#flags)).

When you reopen a pull request you have reviewed before, tuicr preselects the commits newer than
your latest submitted review and marks the commits that review already covered with `✓`
([KEYBINDINGS.md](KEYBINDINGS.md#inline-commit-selector)).

When the PR has new commits since you last saved its review, your review carries over to the new
head: reviewed marks of files the new commits left unchanged, your unsubmitted comments, and the
description's reviewed mark. A line comment on a file the new commits changed becomes a file
comment that starts with `(was on line N)` (or `old line N`, `lines A-B`), because that line may now
hold other code. A comment on a file the new commits took out of the PR or renamed becomes a
review comment that starts with `(was on <path>)` or `(was on <path> line N)`. Comments already
submitted stay with the old head.

## Submit a review

`:submit` opens a picker with four events:

| Event | Result |
|-------|--------|
| Comment | Posts your inline and review-level comments without changing approval state. |
| Approve | Posts your comments and approves the pull request. |
| Request changes | Posts your comments and requests changes. |
| Draft | Creates a pending review that only you can see, to finish on GitHub. |

`:submit comment`, `:submit approve`, `:submit request-changes` and `:submit draft` skip the
picker. The whole review, including multi-line comments and suggestions (`s` in visual mode), is
created in one request against the head commit you reviewed (in a commit subset, the newest
selected commit). Review-level comments become the
review body. Comments on a commit message cannot be posted inline, so they go into the review body.

## Existing comments

Unresolved review threads from GitHub show inline in the diff. `:comments all` also shows
resolved and outdated threads, `:comments hide` hides them. `:summary` then `a` lists every thread whatever
`:comments` shows, along with review summaries and PR conversation comments, and `Enter` jumps to any of them
([KEYBINDINGS.md](KEYBINDINGS.md)). Set `show_pr_comments = false` to skip
fetching PR conversation comments, and `show_pr_checks = true` to show CI check rollups
([CONFIG.md](CONFIG.md#options)). A copied review (`y`) lists unresolved threads under
`## Existing GitHub Comments`.

### New and seen comments

Remote comments you have not seen yet are tagged `new`: in their badge (`[github @alice new]`,
`↳ @bob new` on a reply), on their comment navigator row, and as `[NOTE new @dave]` on a PR
conversation comment. The status bar counts them (`NORMAL  3 new`), and a reviewed file that stays
collapsed says how many of its threads are new (`· 2 comments (1 new)`).

- On the first open every existing comment is new, except your own (by your forge login).
- `s` on a thread, review summary or conversation comment marks it seen; `s` again marks it new.
  `s` works on the selected row of the comment navigator and of `:summary` too.
- `:seen all` marks every comment seen.
- `:summary`'s **New** scope (`a` after All) lists what is left; marking an entry there drops it.
- Marks are kept per comment id together with a hash of its body, so a comment edited in place
  (a bot rewriting its walkthrough, say) is new again, and so is a thread that gets a new reply.
- Marks are saved with the review session (`:w`), like reviewed marks, and carry over when the
  PR gets new commits. Nothing is sent to the forge.

Forges that report comment ids (GitHub, GitLab and others) get the tags; a comment without an
id or URL is never tagged.

`u` / `U` jump to the next / previous new comment. Local comments an agent wrote into the session
are tagged, counted and marked the same way, in any review, not only a PR
([REVIEW_CLI.md](REVIEW_CLI.md#new-and-seen-agent-comments)).

### Open a comment on GitHub

A remote comment's badge is a terminal hyperlink (OSC 8) to the comment on the forge: the thread
header (`[github @alice]`), a reply (`↳ @bob`), a review summary header, a PR conversation
comment header (`[NOTE @dave]`), and the author in `:summary`. Nothing extra is drawn; terminals
that support OSC 8 underline the badge (iTerm2 draws a dashed underline by default).

- **iTerm2:** Cmd-click the badge (Cmd-hover underlines it first). tuicr captures the mouse, but
  iTerm2 3.5.6 and later keep a Cmd-click on a link from reaching it. Option-click is not needed.
- **tmux:** needs 3.4 or later. iTerm2 is detected automatically; for other terminals add
  `set -as terminal-features ',xterm-256color:hyperlinks'` (or `',*:hyperlinks'`) to
  `~/.tmux.conf` and reattach. `tmux display -p '#{client_termfeatures}'` lists `hyperlinks` when
  it works. `set -g mouse on` does not get in the way.
- **Zellij:** works by default; do not set `osc8_hyperlinks false`. In terminals other than iTerm2,
  hold Shift with the terminal's link modifier (Cmd-Shift-click in Ghostty), since Zellij's mouse
  mode takes plain clicks.
- Other forges: Gitea, Bitbucket Cloud and Gerrit comments link the same way. GitLab and Azure
  DevOps do not report a comment URL yet, so their badges are plain text, except a GitLab pending
  draft summary, which links to the merge request.

### Bot comments: collapse or hide

Review bots post long comments. The `comment_authors` table in the config
([CONFIG.md](CONFIG.md#options)) says, per login, whether a comment is folded to a stub or not
drawn at all:

```toml
comment_authors = { coderabbitai = "collapse", "sonarcloud[bot]" = "hide" }
```

- With no `comment_authors` key, `coderabbitai = "collapse"` applies. Setting the key replaces that
  default rather than adding to it: list `coderabbitai = "collapse"` again to keep it, or write
  `comment_authors = {}` to turn folding off.
- Logins match ignoring case and a trailing `[bot]`, so `coderabbitai` matches
  `coderabbitai[bot]` and `CodeRabbitAI`.
- A **collapsed** comment (review thread comment or reply, review summary, or PR conversation
  comment) keeps its header and shows its first meaningful line, then
  `… N more lines (za to unfold)`. Finding that line skips HTML comments, lines of only HTML tags
  or images, image badges, CodeRabbit's severity line (`Major · Functional Correctness · …`, or
  `_⚠️ Potential issue_ | _🟠 Major_`, so the stub is the finding's title) and GitHub alert
  markers (`> [!NOTE]`); quote and heading markers, tags, inline images and emphasis are dropped
  from the line, but backtick code is kept as written (`Vec<u8>`, `__init__`). N counts every
  other line of the body, blank and markup lines included. Bodies under three lines (trailing
  blank lines not counted) are never folded.
- `za` folds or unfolds the comment at the cursor (on a thread's closing line, or on the diff line
  threads hang off, the first bot comment drawn under it); `zo` only unfolds and `zc` only folds.
  `zR` (or `zr`) unfolds every bot comment, `zM` (or `zm`) folds them all again; `zR`'s message
  counts only the comments on screen. What you unfold stays unfolded until tuicr exits; nothing is
  saved.
- A **hidden** comment is not drawn. In a thread with other authors only the hidden author's
  comments go; the first comment left takes the thread header. A thread, review summary or PR
  comment of hidden authors only disappears, and a section header with nothing left to show goes
  with it. The status bar counts what is hidden (`2 comments hidden (sonarcloud)`), leaving out
  threads that would not draw anyway: those `:comments` hides, and those on files that are
  collapsed (reviewed, generated, `Space`) or, in single-file view, not shown. Under
  `:set minimal` the status bar is blank while idle, so the count shows only with a message or in
  another mode; the comments navigator still lists what is hidden.
- `:set hiddenauthors` (or `:comments showhidden`) draws hidden comments for the session,
  `:set nohiddenauthors` hides them again, `:set hiddenauthors!` toggles.
- Comments by hidden authors never count as new, shown or not, and `s` leaves their seen marks
  alone (as it does for your own). Folded ones count as usual.
- `m` / `M` stop on folded comments, PR conversation comments included (a folded walkthrough is
  a stop), and skip hidden ones. The comments navigator lists PR conversation comments as
  `conversation`, and after every drawn entry the hidden ones, dimmed and tagged ` · hidden`;
  `Enter` or `s` on one says how to show it. `:summary` (All scope) lists hidden entries in full, dimmed
  and tagged ` · hidden`.
- Copying the review (`y`, `:clip`, `--stdout`) and `Y` on a folded comment keep the full text.
- `/` matches a folded comment on its full text and lands on its stub; it never matches a hidden
  comment.

## Troubleshooting

- **`GitHub integration requires gh`**: install the GitHub CLI and run `gh auth login`.
- **`GitHub authentication failed`**: run `gh auth login` for the host named in the message.
- **`GitHub token lacks pull request write permission`**: the `gh` token cannot write reviews to
  this repository; log in with an account or token that can.
- **`You already have a pending review on this PR`**: GitHub allows one pending review per user.
  Submit or discard the existing one on GitHub, then retry.
- **`HTTP 406: Sorry, the diff exceeded the maximum number`** or **`exceeds the 3000-file REST API limit`**:
  GitHub does not send the diff of a PR this large. Run `tuicr pr` in a checkout that holds the PR's base
  and head commits (for example, after `git fetch origin pull/<N>/head`). tuicr then reads the diff from git.
- **`the selected commit is not part of this PR`**: the PR was force-pushed since you opened it.
  Reload with `:e` and submit again.
