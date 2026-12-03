#!/usr/bin/env python3
# `:set noreviewed` hides files marked reviewed (tree, diff); `r` then moves on to the next file; the tree title keeps
# counting them; a file with every hunk `R`-marked hides as well; `:set reviewed` brings them back.
from e2e import Scenario, because, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    # first file is reviewed (still shown)
    tui.keys("g").keys("r").wait_for("Files · 1/8")
    tui.expect(r"▣ M README\.md")  # reviewed rows carry ▣
    tui.cmd("set noreviewed")
    tui.wait_gone(r"▣ M README\.md")
    tui.wait_for("Files · 1/8")  # the progress fraction still counts the hidden file
    tui.wait_for("reviewed hidden")
    # burn-down: marking the file under the cursor hides it
    tui.keys("r").wait_for("Files · 2/8")
    # data.bin left the tree; the next file is up: the diff pane is titled gone.txt
    tui.wait_gone(r"M data\.bin").expect(r"D gone\.txt")
    with because("`r` under :set noreviewed did not move on to the next file"):
        tui.wait_for(r"┌ gone\.txt ─")
    # `R` on gone.txt's only hunk reviews the file, so it hides like one marked with `r`
    tui.cursor_on("delete me")  # onto a deleted line, inside gone.txt's only hunk
    tui.keys("R").wait_for("Files · 3/8")
    with because("a file with every hunk marked with `R` must hide under :set noreviewed"):
        tui.wait_gone(r"D gone\.txt")
    tui.save()
    gone = s.session()["files"]["gone.txt"]
    # the saved file flag counts `r` alone
    assert gone["reviewed_hunks"] and not gone["reviewed"], f"R did not mark only the hunk of gone.txt: {gone}"
    tui.keys(":reviewed", "Enter")  # bare :reviewed toggles back to showing
    tui.wait_for(r"▣ M README\.md").reject("reviewed hidden")
    tui.quit()
