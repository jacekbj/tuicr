#!/usr/bin/env python3
# `tuicr review open` on a PR the forge does not have exits 1 with the forge's message and writes no session.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    repo = repos.pr_repo(s.dir / "repo")
    r = s.cli_result("review", "open", "99", "--repo", repo, env={"E2E_PR_MISSING": "1"})
    print(r)
    assert r.rc == 1, r
    assert "Could not resolve to a PullRequest with the number of 99" in r.out, r
    assert s.session_files() == [], s.session_files()
