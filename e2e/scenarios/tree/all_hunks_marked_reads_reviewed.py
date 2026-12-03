#!/usr/bin/env python3
# Fork feature: a file whose hunks are all marked reviewed with `R` reads as reviewed: checked in the tree and counted
# in the files fraction. `r` on it reopens the file and drops its hunk marks. Baseline kept the file unchecked and
# uncounted however many of its hunks were marked.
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
    tui.expect("Files · 0/2 · 33% hunks")  # one of two hunks: b.txt is not reviewed yet
    tui.expect(r"▢ M b\.txt")
    tui.cursor_on("last edit").keys("R").settle()
    with because("every hunk of b.txt is marked, so the file must read as reviewed"):
        tui.wait_for("Files · 1/2 · 66% hunks · 66% lines").expect(r"▣ M b\.txt")
    tui.expect(r"═══ ✓ b\.txt \[M\]")

    # r on the reviewed file reopens it, hunk marks included
    tui.cursor_on(r"═══ ✓ b\.txt").keys("r")
    with because("`r` on a file reviewed through its hunks must reopen it and drop the hunk marks"):
        tui.wait_for("Files · 0/2 · 0% hunks · 0% lines").expect(r"▢ M b\.txt").expect("first edit")
    tui.quit()
