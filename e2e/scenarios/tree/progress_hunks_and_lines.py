#!/usr/bin/env python3
# Fork feature: the tree title reports review progress as files, % of hunks and % of changed lines. `R` on a hunk
# moves only the percentages; `r` on a file counts all its hunks. A narrow tree abbreviates to `%h`/`%l`.
# Unit tests: src/app/tests/review_progress_tests.rs, src/ui/file_list.rs.
from e2e import Scenario, because, repos, scenario

LINES = [f"line {n}" for n in range(1, 21)]


@scenario
def main(s: Scenario) -> None:
    repo = repos.empty_repo(s.dir / "repo")
    repos.write(repo / "a.txt", "one\n")
    repos.write(repo / "b.txt", "\n".join(LINES) + "\n")
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    # a.txt: one hunk of 2 changed lines. b.txt: lines 1 and 20 change, far enough apart for two hunks of 2 each.
    repos.write(repo / "a.txt", "two\n")
    edited = ["first edit", *LINES[1:19], "last edit"]
    repos.write(repo / "b.txt", "\n".join(edited) + "\n")
    # A fifth of 200 columns leaves room for the full title.
    tui = s.start("-w", cwd=repo, cols=200)
    with because("tree title does not report hunk and line progress"):
        tui.wait_for("Files · 0/2 · 0% hunks · 0% lines")
    tui.keys("r")  # the diff opens on a.txt
    with because("`r` on a.txt did not count its one hunk of three"):
        tui.wait_for("Files · 1/2 · 33% hunks · 33% lines")
    tui.cursor_on("first edit")
    tui.keys("R").wait_for("Hunk marked reviewed")
    with because("`R` on a b.txt hunk did not move the percentages"):
        tui.wait_for("Files · 1/2 · 66% hunks · 66% lines")
    # 150 columns cap the tree at 30: the full title no longer fits, the abbreviated one does.
    tui.resize(150, 45)
    with because("narrow tree did not abbreviate the percentages"):
        tui.wait_for("Files · 1/2 · 66%h · 66%l")
    tui.quit()
