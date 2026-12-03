#!/usr/bin/env python3
# Fork feature: remote PR comments read as new until marked seen. A new comment's badge carries `new` and the status
# bar counts them; `s` marks the thread at the cursor seen, `:summary`'s New scope lists the rest, `s` there marks an
# entry, and `:seen all` marks everything. The marks are saved by comment id and body, so an in-place edit makes a
# comment new again, while the viewer's own reply never counts. Unit tests: src/app/tests/seen_tests.rs.
from e2e import Scenario, because, scenario

OPEN = "remote open thread: please reword"


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    variant = s.dir / "variant"
    variant.write_text("comments_overview\n")
    tui = s.pr_open(env={"E2E_VARIANT_FILE": str(variant)})
    tui.wait_for(OPEN)
    with because("an unseen thread is not tagged new"):
        tui.wait_for(r"\[github @bob new\]")
    # Three threads (two hidden by `:comments unresolved`), a review summary and a conversation comment.
    with because("the status bar does not count new comments"):
        tui.wait_for(r"^ NORMAL  5 new ")

    tui.cursor_on(OPEN).keys("s").wait_for("Marked seen")
    tui.wait_for(r"\[github @bob\]").wait_for(r"^ NORMAL  4 new ")

    tui.cmd("summary").wait_for(r"Pending Comments")
    tui.keys("a").wait_for(r"All Comments \(5\)")
    tui.keys("a")
    with because("the New scope does not leave out the seen thread"):
        tui.wait_for(r"New Comments \(4\)")
    tui.reject(OPEN)
    tui.keys("s").wait_for(r"New Comments \(3\)")
    tui.keys("Escape").wait_gone("SUMMARY")

    tui.cmd("seen all").wait_for("Marked 3 comments seen")
    tui.wait_gone(r"^ NORMAL  \d+ new ")
    tui.save()
    seen = s.session()["seen_remote_comments"]
    assert {"PRRC_1", "PRR_1", "IC_1"} <= seen.keys(), f"seen marks not saved by comment id: {seen}"

    # The forge now serves PRRC_1 edited in place, plus a reply by the viewer (`reviewer`).
    variant.write_text("comments_edited\n")
    tui.cmd("e")
    tui.wait_for(OPEN + r" \(edited\)").wait_for("my own reply: done")
    with because("an edited comment did not read as new again"):
        tui.wait_for(r"\[github @bob new\]")
    with because("the viewer's own reply counted as new"):
        tui.wait_for(r"^ NORMAL  1 new ")
    tui.reject(r"↳ @reviewer new")
    tui.quit()
