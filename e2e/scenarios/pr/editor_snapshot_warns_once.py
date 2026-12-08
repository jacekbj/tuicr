#!/usr/bin/env python3
# Fork feature: when `e` in a PR opens a read-only snapshot because the checkout is not at the PR head, a sticky
# warning names both short SHAs and says code navigation won't work; `:messages` explains why and how to get the real
# file (`gh pr checkout 1`). It shows once per PR head: the next `e` says only "(read-only PR copy)". Unit tests:
# pr_editor_target_* in src/app/tests/single_file_view_tests.rs and snapshot_* in src/app/editor_target.rs.
from e2e.core import TIMEOUT
from e2e.forge import pr_editor_snapshot

from e2e import Scenario, because, repos, scenario, wait_file

PR_HEAD = "2222222"


@scenario
def main(s: Scenario) -> None:
    t = pr_editor_snapshot(s)
    local = repos.git(s.dir / "repo", "rev-parse", "--short=7", "HEAD")
    with because("opening a snapshot does not warn with both SHAs"):
        t.wait_for(rf"\[:messages\] Read-only PR copy, no code navigation: checkout {local}, PR head {PR_HEAD}")

    t.cmd("messages").wait_for(r"Messages \(j/k scroll")
    with because(":messages does not explain the warning"):
        # The overlay wraps the line after the long checkout path, so match short pieces.
        t.wait_for(rf"is at {local},")
        t.wait_for(r"Why: The checkout at")
        t.wait_for(r"gh pr checkout 1")
    t.keys("q").wait_gone(r"Messages \(j/k scroll")

    argv = s.dir / "editor.argv"
    argv.unlink()
    t.keys("e")
    wait_file(argv, TIMEOUT)
    with because("the second open of the same PR head is not the plain message"):
        t.wait_for(rf"Opened src/greet.rs @ {PR_HEAD} \(read-only PR copy\)")
    t.reject(r"\[:messages\]")
