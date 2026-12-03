#!/usr/bin/env python3
# Fork feature: `[` / `]` jump to the previous / next unreviewed hunk, skipping hunks marked with `R`, across files.
# `:next-hunk` / `:prev-hunk` still stop on every hunk. Baseline `]` stopped on the marked hunk.
from e2e import Scenario, because, repos, scenario

LINES = [f"line {n}" for n in range(1, 51)]


@scenario
def main(s: Scenario) -> None:
    repo = repos.empty_repo(s.dir / "repo")
    repos.write(repo / "a.txt", "\n".join(LINES) + "\n")
    repos.write(repo / "b.txt", "one\n")
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    # a.txt: three hunks (lines 1, 25 and 50). b.txt: one hunk.
    edited = ["edit one", *LINES[1:24], "edit two", *LINES[25:49], "edit three"]
    repos.write(repo / "a.txt", "\n".join(edited) + "\n")
    repos.write(repo / "b.txt", "two\n")
    tui = s.start("-w", cwd=repo)
    tui.wait_for("Files · 0/2")

    tui.cursor_on("edit two").keys("R").wait_for("Hunk marked reviewed").settle()
    tui.keys("g").wait_for(r"▶ +@@ -1,")  # a.txt's first hunk
    tui.keys("]")
    with because("`]` must skip the hunk marked reviewed and land on a.txt's third hunk"):
        tui.wait_for(r"▶ +@@ -47,")
    tui.keys("[")
    with because("`[` must skip the hunk marked reviewed on the way back"):
        tui.wait_for(r"▶ +@@ -1,")
    tui.keys("]").wait_for(r"▶ +@@ -47,")
    tui.keys("]")
    with because("`]` must cross into b.txt's unreviewed hunk"):
        tui.wait_for(r"┌ b\.txt ─+ ").wait_for(r"▶ +@@ -1 \+1 @@")

    # Plain hunk-by-hunk navigation stays available as a command
    tui.keys("{").wait_for(r"┌ a\.txt ─+ ")
    tui.keys("g").wait_for(r"▶ +@@ -1,")
    tui.cmd("next-hunk")
    with because("`:next-hunk` must still stop on the reviewed hunk"):
        tui.wait_for(r"▶ ✓ @@ -22,")
    tui.cmd("prev-hunk")
    tui.wait_for(r"▶ +@@ -1,")
    tui.quit()
