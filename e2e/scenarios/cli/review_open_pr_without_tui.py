#!/usr/bin/env python3
# `tuicr review open 1 --repo <checkout>` creates the PR's session without the TUI; `review add` writes to the
# printed path; a second open reports the same file untouched; `tuicr pr 1` then shows the agent's comment.
import json

from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    repo = repos.pr_repo(s.dir / "repo")
    opened = json.loads(s.cli("review", "open", "1", "--repo", repo))
    print(f"opened={opened}")
    assert opened["slug"] == "gh:octo/demo/pr/1", opened
    assert opened["head_sha"] == "2" * 40, opened
    assert opened["created"] and not opened["carried"], opened
    assert opened["files"] == ["README.md", "src/greet.rs"], opened
    assert [str(p) for p in s.session_files()] == [opened["path"]], s.session_files()

    s.cli(
        "review",
        "add",
        "--session",
        opened["path"],
        "--target-file",
        "src/greet.rs",
        "--line",
        "1",
        "--username",
        "Claude",
        "agent suggestion",
    )
    saved = s.session_json()

    again = json.loads(s.cli("review", "open", "1", "--repo", repo))
    assert again["path"] == opened["path"], again
    assert not again["created"] and not again["carried"], again
    assert s.session_json() == saved, "a second open rewrote the session"
    # the slug resolves to the same session, so `--session <slug>` reads it back
    comments = json.loads(s.cli("review", "comments", "--session", opened["slug"]))
    assert [(c["location"], c["author"]) for c in comments] == [("src/greet.rs:1", "Claude")], comments

    calls = (s.dir / "forge.log").read_text()
    views = [a for a in (json.loads(line)["argv"] for line in calls.splitlines()) if a[:3] == ["pr", "view", "1"]]
    assert views, calls
    # checks and conversation comments feed only the TUI's PR panel, so `pr view` asks for neither
    fields = {f for a in views for f in a[a.index("--json") + 1].split(",")}
    assert not fields & {"statusCheckRollup", "comments"}, fields
    assert "reviewThreads" not in calls, "review open fetched review threads, which a session does not hold"

    tui = s.start("pr", "1", cwd=repo, keep=True)
    tui.wait_for("Add greeting and tweak README")
    tui.wait_for("agent suggestion")
    tui.check("Claude", "the agent's comment lost its author badge")
    tui.keys(":q", "Enter")
    tui.wait_exit()
    assert s.session_comments() == ["agent suggestion"], s.session_comments()
