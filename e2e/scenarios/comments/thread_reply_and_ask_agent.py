#!/usr/bin/env python3
# Local threads and questions for an agent: an `ask` comment is reported by `review watch --once`; the agent's
# `review add --reply-to` answer lands under it (before a later comment on the same line), drawn with `├─↳`, and
# stops the report; `a` in the TUI adds a follow-up that brings the thread back; `:clearc ask reply` removes the
# thread and keeps the normal comment on the same line.
import json

from e2e import Scenario, scenario

QUESTION = "what does line four do?"
ANSWER = "it prints the second line"
FINDING = "a real finding"
FOLLOW_UP = "and why so?"


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    repo = s.dir / "repo"
    active = [x["slug"] for x in json.loads(s.cli("review", "list", "--repo", repo)) if x.get("active")]
    assert active, f"no active session in review list: {s.cli('review', 'list', '--all')}"
    slug = active[0]

    def sess(cmd: str, *args: object) -> str:
        return s.cli("review", cmd, "--repo", repo, "--session", slug, *args)

    def waiting() -> list[dict]:
        out = sess("watch", "--agent", "Claude", "--once")
        return [json.loads(line) for line in out.splitlines() if line.strip()]

    def contents() -> list[str]:
        return [c["content"] for c in json.loads(sess("comments"))]

    sess("add", "--target-file", "README.md", "--line", "4", "--type", "ask", QUESTION)
    tui.wait_for(QUESTION, 15)
    sess("add", "--target-file", "README.md", "--line", "4", "--type", "issue", FINDING)
    tui.wait_for(FINDING, 15)

    threads = waiting()
    assert [[c["content"] for c in t["comments"]] for t in threads] == [[QUESTION]], threads
    assert threads[0]["location"] == "README.md:4", threads

    sess("add", "--reply-to", threads[0]["thread_id"], "--type", "reply", "--username", "Claude", ANSWER)
    tui.wait_for(ANSWER, 15)
    tui.wait_for("├─↳")
    assert waiting() == [], "an answered thread is still reported"
    assert contents() == [QUESTION, ANSWER, FINDING], contents()

    tui.cursor_on(ANSWER)
    tui.comment(FOLLOW_UP, key="a")
    threads = waiting()
    assert [[c["content"] for c in t["comments"]] for t in threads] == [[QUESTION, ANSWER, FOLLOW_UP]], threads

    tui.cmd("clearc ask reply").wait_for("Cleared 3 comments")
    tui.wait_gone(ANSWER)
    tui.save()
    assert contents() == [FINDING], contents()
    tui.quit()
