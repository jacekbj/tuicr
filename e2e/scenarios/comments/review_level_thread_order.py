#!/usr/bin/env python3
# Review-level threads stay together: an agent's `review add --reply-to` answer to the first of two general comments
# is drawn right under it, not after the later comment, and a follow-up from the TUI (`a`) joins the same thread; the
# saved order matches the screen.
import json

from e2e import Scenario, scenario

QUESTION = "a general question"
LATER = "a later general note"
ANSWER = "the agent answer"
FOLLOW_UP = "my follow up"


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    repo = s.dir / "repo"
    active = [x["slug"] for x in json.loads(s.cli("review", "list", "--repo", repo)) if x.get("active")]
    assert active, f"no active session in review list: {s.cli('review', 'list', '--all')}"
    slug = active[0]

    def sess(cmd: str, *args: object) -> str:
        return s.cli("review", cmd, "--repo", repo, "--session", slug, *args)

    def on_screen() -> list[str]:
        screen = tui.screen()
        shown = [text for text in (QUESTION, ANSWER, FOLLOW_UP, LATER) if text in screen]
        return sorted(shown, key=screen.index)

    question_id = json.loads(sess("add", "--type", "ask", QUESTION))["id"]
    tui.wait_for(QUESTION, 15)
    sess("add", "--type", "note", LATER)
    tui.wait_for(LATER, 15)

    sess("add", "--reply-to", question_id, "--type", "reply", "--username", "Claude", ANSWER)
    tui.wait_for(ANSWER, 15)
    assert on_screen() == [QUESTION, ANSWER, LATER], on_screen()

    tui.cursor_on(ANSWER)
    tui.comment(FOLLOW_UP, key="a")
    assert on_screen() == [QUESTION, ANSWER, FOLLOW_UP, LATER], on_screen()
    tui.save()
    contents = [c["content"] for c in json.loads(sess("comments"))]
    assert contents == [QUESTION, ANSWER, FOLLOW_UP, LATER], contents
    tui.quit()
