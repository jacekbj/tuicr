#!/usr/bin/env python3
# Fork feature (comments overview): Enter in :summary jumps to a comment in a file hidden by `:set noreviewed`. The file
# is shown for the jump without turning `show_reviewed` back on or clearing its reviewed mark. Baseline refused with
# "That comment is hidden by the current diff or filters".
from e2e import Scenario, scenario

COMMENT = "comment in a hidden file"


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    tui.cursor_on("4 ▌ second line")  # README.md, the first file
    tui.comment(COMMENT)
    tui.keys("g").keys("r").wait_for("Files · 1/8")
    tui.cmd("set noreviewed")
    tui.wait_gone(r"▣ M README\.md").wait_gone(COMMENT)

    tui.cmd("summary").wait_for(r"Pending Comments \(1\)").expect(COMMENT)
    tui.keys("Enter").wait_gone("SUMMARY")
    tui.wait_for(COMMENT).wait_for("second line")
    tui.reject("hidden by the current diff or filters", 1)
    tui.check("reviewed hidden", "the jump turned `:set reviewed` back on")
    tui.check("Files · 1/8", "the jump cleared README.md's reviewed mark")
    tui.quit()
