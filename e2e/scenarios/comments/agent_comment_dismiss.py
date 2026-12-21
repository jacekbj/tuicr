#!/usr/bin/env python3
# Fork feature: `x` dismisses the thread of an agent comment. It leaves the diff and the status bar's new count,
# the bar shows `N dismissed`, `review comments` reports `dismissed` on the thread (a reply added afterwards
# included), `review delete` refuses it without --force, `:summary` All lists it dimmed and `x` there restores it.
# The flag is saved with the session. Unit tests: src/app/tests/dismiss_tests.rs.
import json

from e2e import Scenario, because, scenario

KEPT = "agent finding kept"
DROPPED = "agent finding dropped"
ANSWER = "agent follow-up"


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    repo = s.dir / "repo"
    active = [x["slug"] for x in json.loads(s.cli("review", "list", "--repo", repo)) if x.get("active")]
    assert active, f"no active session in review list: {s.cli('review', 'list', '--all')}"
    slug = active[0]

    def sess(cmd: str, *args: object) -> str:
        return s.cli("review", cmd, "--repo", repo, "--session", slug, *args)

    def add(line: int, text: str, *args: object) -> dict:
        return json.loads(sess("add", "--target-file", "README.md", "--line", line, *args, text))

    add(2, DROPPED, "--username", "Claude")
    add(4, KEPT, "--username", "Claude")
    tui.wait_for(KEPT, 15)
    tui.wait_for(r"^ NORMAL  2 new ")

    tui.keys("g").keys("m").wait_for(DROPPED)
    tui.keys("x").wait_for("Dismissed the thread")
    with because("the dismissed thread left the diff and the count"):
        tui.wait_gone(DROPPED)
        tui.wait_for(KEPT)
        tui.wait_for(r"^ NORMAL  1 new  1 dismissed ")

    tui.save()
    comments = {c["content"]: c for c in json.loads(sess("comments"))}
    assert comments[DROPPED].get("dismissed") is True, comments[DROPPED]
    assert "dismissed" not in comments[KEPT], comments[KEPT]
    dropped_id = comments[DROPPED]["id"]

    with because("an agent's reply to a dismissed thread is dismissed too"):
        reply = json.loads(sess("add", "--reply-to", dropped_id, "--username", "Claude", ANSWER))
        assert reply["dismissed"] is True, reply
    refused = s.cli_result("review", "delete", "--repo", repo, "--session", slug, "--comment-id", dropped_id)
    assert refused.rc != 0 and "dismissed" in refused.out, refused

    tui.cmd("summary").wait_for("Pending Comments")
    tui.wait_gone(DROPPED)
    tui.keys("a").wait_for("All Comments")
    tui.wait_for(DROPPED).wait_for("dismissed").wait_for(ANSWER, 15)
    tui.keys("x").wait_for("Restored the thread")
    tui.keys("Escape")
    tui.wait_for(DROPPED)
    with because("the restored thread counts again, with the agent's follow-up"):
        tui.wait_for(r"^ NORMAL  3 new ")
    tui.save()
    assert not s.session_has('"dismissed"'), "restoring left dismissed flags in the session"
    tui.quit()
