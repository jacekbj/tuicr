#!/usr/bin/env python3
# Covers jacekbj/tuicr#2 (fork): `a` in :summary switches to the All scope, which lists remote threads (resolved
# muted, outdated at full weight), review summaries and PR conversation comments next to local comments. Enter jumps to
# any of them: a resolved thread hidden by `:comments unresolved` is drawn for the jump, and a file hidden by
# `:set noreviewed` is shown for it, without changing either setting. Remote entries are read-only.
from e2e import Scenario, scenario

RESOLVED = "remote resolved thread: fine now"
OUTDATED = "remote outdated thread: still relevant"
GREET_BODY = "hello from the PR"


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("comments_overview")
    tui.wait_for("remote open thread: please reword").wait_for("conversation note: thanks for the PR")
    tui.reject(RESOLVED, 1).reject(OUTDATED, 1)  # the default `:comments unresolved` hides both

    # Mark src/greet.rs reviewed and hide reviewed files: the resolved thread's file leaves the diff.
    tui.keys("}").cursor_on("1[╭ ]▌ pub fn greet").keys("r")
    tui.cmd("set noreviewed")
    tui.wait_gone(GREET_BODY)

    tui.cmd("summary")
    tui.wait_for(r"Pending Comments \(0\)").wait_for("No pending comments")
    tui.keys("a")
    tui.wait_for(r"All Comments \(5\)")
    for text in (
        "review summary: looks good overall",
        "conversation note: thanks for the PR",
        "remote open thread: please reword",
        OUTDATED,
        RESOLVED,
    ):
        tui.expect(text)
    tui.expect(r"README\.md:3 · @frank · outdated").expect(r"src/greet\.rs:2 · @carol · resolved")

    # Remote comments are read-only.
    tui.keys("d", "d").wait_for("read-only")

    # The resolved thread is last: Enter draws it in its hidden file.
    tui.keys("G", "Enter")
    tui.wait_gone("SUMMARY")
    tui.wait_for(RESOLVED).wait_for(GREET_BODY)
    row = tui.cursor_row()
    assert "@carol" in row, f"the cursor is not on the resolved thread: {row!r}"
    tui.check("remote open thread: please reword", "the jump changed `:comments unresolved`")
    tui.reject(OUTDATED, 1)  # only the target thread is drawn

    # The scope is kept for the session; the outdated thread (next to last) jumps the same way.
    tui.cmd("summary").wait_for(r"All Comments \(5\)")
    tui.keys("G", "k", "Enter").wait_gone("SUMMARY")
    tui.wait_for(OUTDATED)
    row = tui.cursor_row()
    assert "@frank" in row, f"the cursor is not on the outdated thread: {row!r}"
    tui.reject(RESOLVED, 1)  # the previous jump's thread is hidden again
    tui.cmd("summary").wait_for(r"All Comments \(5\)")
    tui.keys("a").wait_for(r"New Comments \(5\)")  # PR mode adds the New scope after All
    tui.keys("a").wait_for(r"Pending Comments \(0\)")
    tui.keys("Escape").wait_gone("SUMMARY")
    tui.quit()
