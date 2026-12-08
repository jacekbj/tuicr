#!/usr/bin/env python3
# Fork feature: a remote comment's badge is an OSC 8 hyperlink to the comment on the forge, so Cmd-click (iTerm2) opens
# it. Covers the thread header `[github @bob]`, a reply's `↳ @reviewer`, the review summary header, the PR
# conversation comment header, and the author in `:summary`. No text is added: the plain screen is unchanged. tmux keeps
# OSC 8 in `capture-pane -e`, merging a link's cells into one span. Unit tests: src/ui/hyperlink.rs.
import re

from e2e import Scenario, because, scenario

PR = "https://github.com/octo/demo/pull/1"


def linked(tui_screen: str, url: str) -> list[str]:
    """The texts on screen that link to url."""
    return re.findall(r"\x1b\]8;[^;]*;" + re.escape(url) + r"\x1b\\(.*?)\x1b\]8;;\x1b\\", tui_screen)


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("comments_edited")
    tui.wait_for("my own reply: done").wait_for("conversation note: thanks for the PR")
    tui.expect(r"├── \[github @bob new\] L2 ─")  # the plain text is as before
    scr = tui.screen(colors=True, join=False)
    for url, text in (
        (f"{PR}#discussion_PRRC_1", r"\[github @bob new\]"),
        (f"{PR}#discussion_PRRC_4", r"↳ @reviewer( new)?"),
        (f"{PR}#pullrequestreview-1", r"\[github @erin new\]"),
        (f"{PR}#issuecomment-1", r"\[NOTE new @dave\]"),
    ):
        texts = [re.sub(r"\x1b\[[0-9;:]*m", "", t) for t in linked(scr, url)]
        with because(f"{text} does not link to {url} (the trailing space stays plain)"):
            assert len(texts) == 1 and re.fullmatch(text, texts[0]), texts
    with because("comment bodies or borders are linked"):
        assert len(re.findall(r"\x1b\]8;[^;]*;h", scr)) == 4, scr

    tui.cmd("summary").wait_for(r"Pending Comments")
    tui.keys("a").wait_for(r"All Comments")
    scr = tui.screen(colors=True, join=False)
    for url, text in (
        (f"{PR}#discussion_PRRC_1", "@bob"),
        (f"{PR}#discussion_PRRC_4", "↳ @reviewer"),
        (f"{PR}#pullrequestreview-1", "@erin"),
        (f"{PR}#issuecomment-1", "@dave"),
        (f"{PR}#discussion_PRRC_2", "@carol"),  # resolved and outdated threads are listed too
        (f"{PR}#discussion_PRRC_3", "@frank"),
    ):
        texts = [re.sub(r"\x1b\[[0-9;:]*m", "", t) for t in linked(scr, url)]
        with because(f"the :summary author {text} does not link to {url}"):
            assert texts == [text], texts
    with because("other :summary text is linked"):
        assert len(re.findall(r"\x1b\]8;[^;]*;h", scr)) == 6, scr
    tui.keys("Escape").wait_gone("SUMMARY")
    tui.quit()
