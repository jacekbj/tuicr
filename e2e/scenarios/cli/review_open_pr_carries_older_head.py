#!/usr/bin/env python3
# The user reviewed PR #1 at head 2222..; it then moves to 4444... `tuicr review open` creates the new head's session
# with the user's draft and reviewed mark carried over, the agent adds to it, and the TUI at the new head shows both.
import json

from e2e import Scenario, forge, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open()
    forge.pr_comment(tui, "user draft on the old head")
    tui.keys("r").wait_for(r"✓.*src/greet\.rs")
    tui.save()
    tui.keys(":q", "Enter")
    tui.wait_exit()

    repo = s.dir / "repo"
    moved = {"E2E_VARIANT": "moved_head"}
    opened = json.loads(s.cli("review", "open", "1", "--repo", repo, env=moved))
    print(f"opened={opened}")
    assert opened["head_sha"] == "4" * 40, opened
    assert opened["created"] and opened["carried"], opened
    assert len(s.session_files()) == 2, "the old head's session must stay on disk"

    s.cli(
        "review",
        "add",
        "--session",
        opened["path"],
        "--target-file",
        "src/greet.rs",
        "--line",
        "2",
        "--username",
        "Claude",
        "agent note on the new head",
    )
    session = json.loads(open(opened["path"]).read())
    greet = session["files"]["src/greet.rs"]
    contents = sorted(c["content"] for cs in greet["line_comments"].values() for c in cs)
    assert contents == ["agent note on the new head", "user draft on the old head"], contents
    assert greet["reviewed"], "the reviewed mark of the unchanged file was not carried"

    tui = s.start("pr", "1", cwd=repo, env=moved, keep=True)
    tui.wait_for("Add greeting and tweak README")
    # still reviewed, so collapsed to its header, which counts both comments
    tui.wait_for(r"✓ src/greet\.rs \[A\] · 2 comments")
    tui.keys(":q", "Enter")
    tui.wait_exit()
