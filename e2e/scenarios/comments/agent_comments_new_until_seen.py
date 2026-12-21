#!/usr/bin/env python3
# Fork feature: a local comment someone else wrote (an agent through `review add --username`) reads as new until the
# reviewer marks it seen. Its box badge and its comment navigator row carry `new` (on the row before the path), the
# status bar counts them, `u` / `U` stop only on new comments, `s` marks the thread at the cursor seen, an agent's
# reply to the reviewer's question is new while the question is not, and `:seen all` marks the rest. The marks are
# saved with the session. Unit tests: src/app/tests/local_seen_tests.rs.
import json

from e2e import Scenario, because, scenario

FIRST = "agent finding one"
SECOND = "agent finding two"
MINE = "my own question"
ANSWER = "agent answer"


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

    add(2, FIRST, "--username", "Claude")
    add(3, MINE)
    add(4, SECOND, "--username", "Claude")
    tui.wait_for(SECOND, 15)
    with because("an agent comment is not tagged new in its box"):
        tui.wait_for(r"@Claude new\] L2 ")
    with because("the navigator row does not start with the new tag"):
        tui.wait_for(r"new ● README\.md:2")
    with because("the status bar does not count the two agent comments"):
        tui.wait_for(r"^ NORMAL  2 new ")

    tui.keys("g").keys("u").wait_for("New comment 1/2")
    tui.keys("u")
    with because("u stopped on the reviewer's own comment"):
        tui.wait_for("New comment 2/2")
    tui.keys("U").wait_for("New comment 1/2")

    tui.keys("s").wait_for("Marked seen")
    tui.wait_for(r"@Claude\] L2 ").wait_for(r"^ NORMAL  1 new ")
    tui.keys("u").wait_for("New comment 1/1")

    mine = next(c["id"] for c in json.loads(sess("comments")) if c["content"] == MINE)
    sess("add", "--reply-to", mine, "--username", "Claude", ANSWER)
    tui.wait_for(ANSWER, 15)
    with because("the agent's answer did not read as new"):
        tui.wait_for(r"^ NORMAL  2 new ")

    tui.cmd("seen all").wait_for("Marked 2 comments seen")
    tui.wait_gone(r"^ NORMAL  \d+ new ")
    tui.keys("u").wait_for("No new comments")
    tui.save()
    seen = s.session()["seen_remote_comments"]
    assert mine not in seen, f"the reviewer's own comment got a seen mark: {seen}"
    assert len(seen) == 3, f"seen marks of the three agent comments not saved: {seen}"
    tui.quit()
