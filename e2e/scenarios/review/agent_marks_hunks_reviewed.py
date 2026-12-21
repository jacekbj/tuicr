#!/usr/bin/env python3
# Fork feature: an agent marks hunks reviewed through `tuicr review mark` while the TUI is open. The hunks fold, the
# header says who marked them and why, a message announces the arrival, `:marks` lists the batch, and `x` there
# unmarks it. Needs a PR session (`review hunks`), so it runs against the fake forge's PR #1.
# Unit tests: src/app/tests/agent_marks_tests.rs.
import json

from e2e import Scenario, because, repos, scenario


@scenario
def main(s: Scenario) -> None:
    repo = repos.pr_repo(s.dir / "repo")
    tui = s.start("pr", "1", cwd=repo)
    tui.wait_for("Add greeting and tweak README")
    slug = "gh:octo/demo/pr/1"

    def sess(cmd: str, *args: object) -> str:
        return s.cli("review", cmd, "--repo", repo, "--session", slug, *args)

    hunks = json.loads(sess("hunks"))["hunks"]
    assert len(hunks) >= 2, hunks
    ids = [h["id"] for h in hunks]
    print(f"hunks={ids}")

    sess("mark", "--username", "Claude", "--reason", "Imports", *ids)
    with because("the marks arrived in the open TUI"):
        tui.wait_for(rf"Claude marked {len(ids)} hunks reviewed · :marks lists them", 15)
        # each fixture file is one hunk, so both files fold to a header that names the agent
        tui.wait_for(r"✓ README\.md \[M\] · agent: Imports")
        tui.wait_for(r"✓ src/greet\.rs \[A\] · agent: Imports")

    tui.cmd("marks").wait_for(f"Agent marks: {len(ids)} hunks")
    tui.wait_for(rf"Claude · Imports   {len(ids)} hunks · 2 files")
    tui.wait_for(r"src/greet\.rs:\d+")
    tui.keys("j", "j", "Enter")  # the second hunk row: jump, which reveals the folded hunk
    with because("the jump revealed the hunk, whose header carries the label"):
        tui.wait_gone("Agent marks")
        tui.wait_for(r"✓ @@.* · Claude: Imports")

    tui.cmd("marks").wait_for(f"Agent marks: {len(ids)} hunks")
    tui.keys("x").wait_for(rf"Unmarked {len(ids)} hunks \(Claude: Imports\)")
    tui.wait_for("No hunks marked by an agent")
    tui.keys("Escape")
    tui.wait_gone("Claude: Imports")
    with because("the unmark is saved with the session"):
        tui.save()
        assert json.loads(sess("hunks"))["progress"]["agent_marked"] == 0
        assert not s.session_has("agent_hunk_marks"), "the session still holds agent marks"
    tui.quit()
