#!/usr/bin/env python3
# Fork feature: a file reviewed hunk by hunk (every hunk marked with `R`) opened with `Enter` in the tree shows each
# hunk's code (dimmed) under its `✓ @@` header, and the progress counts stay as they were. Baseline opened it to a
# stack of folded hunk headers with no code.
from e2e import Scenario, because, repos, scenario

LINES = [f"line {n}" for n in range(1, 21)]


@scenario
def main(s: Scenario) -> None:
    repo = repos.empty_repo(s.dir / "repo")
    repos.write(repo / "a.txt", "one\n")
    repos.write(repo / "b.txt", "\n".join(LINES) + "\n")
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    # a.txt: one hunk. b.txt: lines 1 and 20 change, far enough apart for two hunks.
    repos.write(repo / "a.txt", "two\n")
    edited = ["first edit", *LINES[1:19], "last edit"]
    repos.write(repo / "b.txt", "\n".join(edited) + "\n")
    tui = s.start("-w", cwd=repo, cols=200)
    tui.wait_for("Files · 0/2 · 0% hunks · 0% lines")

    tui.cursor_on("first edit").keys("R").wait_for("Hunk marked reviewed").settle()
    tui.cursor_on("last edit").keys("R")
    tui.wait_for("Files · 1/2 · 66% hunks · 66% lines").expect(r"▣ M b\.txt").wait_gone("first edit")

    # the tree follows the diff, so its selection is on b.txt
    tui.keys(";h").settle().keys("Enter")
    with because("an opened file reviewed hunk by hunk must show each marked hunk's code"):
        tui.wait_for("first edit").wait_for("last edit")
    tui.expect(r"✓ @@").expect("Reviewed file opened · marks kept")
    with because("opening must not change any mark or count"):
        tui.expect("Files · 1/2 · 66% hunks · 66% lines").expect(r"▣ M b\.txt")
    tui.quit()
