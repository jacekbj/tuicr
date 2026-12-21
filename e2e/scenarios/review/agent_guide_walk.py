#!/usr/bin/env python3
# Fork feature: an agent writes a review guide through `tuicr review guide set` while the TUI is open. A message
# announces it, each guide hunk's header carries its stop, `t` walks the unreviewed guide hunks in the guide's order
# (not the diff's), `:guide` lists the stops with their progress and notes, and `review guide clear` removes it.
# Needs a PR session (`review hunks`), so it runs against the fake forge's PR #1.
# Unit tests: src/app/tests/guide_tests.rs.
import json

from e2e import Scenario, because, repos, scenario


@scenario
def main(s: Scenario) -> None:
    repo = repos.pr_repo(s.dir / "repo")
    tui = s.start("pr", "1", cwd=repo)
    tui.wait_for("Add greeting and tweak README")
    slug = "gh:octo/demo/pr/1"

    def sess(*args: object) -> str:
        return s.cli("review", *args, "--repo", repo, "--session", slug)

    hunks = json.loads(sess("hunks"))["hunks"]
    by_path = {h["path"]: h["id"] for h in hunks}
    assert set(by_path) == {"README.md", "src/greet.rs"}, hunks

    # the guide reverses the diff's order: the diff shows README.md first
    guide = {
        "overview": "Adds a greeting.",
        "stops": [
            {"title": "Greeting", "note": "The new greet function.", "hunks": [by_path["src/greet.rs"]]},
            {"title": "Docs", "hunks": [by_path["README.md"]]},
        ],
    }
    out = json.loads(sess("guide", "set", "--username", "Claude", "--input", json.dumps(guide)))
    assert out == {"stops": 2, "hunks": 2, "replaced": False}, out

    with because("the guide arrived in the open TUI"):
        tui.wait_for(r"Claude wrote a guide: 2 stops · :guide opens it", 15)
        tui.wait_for(r"@@.* · 1/2 Greeting")
        tui.wait_for(r"@@.* · 2/2 Docs")

    with because("t follows the guide's order, not the diff's"):
        tui.keys("t").wait_for(r"Stop 1/2 · Greeting · hunk 1/1")
    tui.keys("R")
    with because("t skips the reviewed hunk and goes to the next stop"):
        tui.keys("t").wait_for(r"Stop 2/2 · Docs · hunk 1/1")

    tui.cmd("guide").wait_for("Guide by Claude: 2 stops")
    tui.wait_for(r"✓ 1\. Greeting   1/1 reviewed")
    tui.wait_for(r"2\. Docs   0/1 reviewed")
    tui.keys("k").wait_for("The new greet function")
    tui.keys("Escape").wait_gone("Guide by Claude")

    shown = json.loads(sess("guide", "show"))["guide"]
    assert shown["by"] == "Claude", shown
    assert [st["title"] for st in shown["stops"]] == ["Greeting", "Docs"], shown

    assert json.loads(sess("guide", "clear")) == {"cleared": True}
    with because("the cleared guide left the open TUI"):
        tui.wait_gone("2/2 Docs", 15)
        tui.wait_for("The guide was removed")
    with because("the TUI's save does not bring the guide back"):
        tui.save()
        assert not s.session_has('"guide"'), "the session still holds a guide"
    tui.quit()
