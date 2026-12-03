#!/usr/bin/env python3
# Fork: a file marked reviewed (`r`) while one commit is selected is reviewed in that commit's view only. A later
# commit that changes the file again shows it unreviewed and expanded, binary files included; going back to the
# first commit shows the mark again. Baseline kept one reviewed flag per path, so c3's changes stayed collapsed.
from e2e import Scenario, because, repos, scenario


@scenario
def main(s: Scenario) -> None:
    r = repos.fresh(s.dir / "repo")
    repos.run(r, "git", "init", "-q", "-b", "main", str(r))
    repos.write(r / "a.txt", "one\n")
    repos.write(r / "data.bin", b"\x00\x01base\x00")
    repos.git(r, "add", "-A")
    repos.git(r, "commit", "-qm", "c1")
    repos.write(r / "a.txt", "one\ntwo\n")
    repos.write(r / "data.bin", b"\x00\x02second\x00")
    repos.git(r, "commit", "-qam", "c2")
    c2 = repos.git(r, "rev-parse", "HEAD")[:7]
    repos.write(r / "a.txt", "one\ntwo\nthree\n")
    repos.write(r / "data.bin", b"\x00\x03third\x00")
    repos.git(r, "commit", "-qam", "c3")
    c3 = repos.git(r, "rev-parse", "HEAD")[:7]

    tui = s.start("-r", "HEAD~2..HEAD", cwd=r)
    tui.wait_for("Files · 0/2").keys("Escape")
    # c2 alone: its commit message, a.txt and data.bin
    tui.keys(")").wait_for(rf"Commit Message \({c2}").expect("Files · 0/3").settle()
    tui.cursor_on(r"\btwo\b").keys("r").wait_for("Files · 1/3").settle()
    tui.cursor_on(r"data\.bin").keys("r").wait_for("Files · 2/3").settle()

    # c3 alone changes both files again: neither may carry c2's mark
    tui.keys("(").wait_for(rf"Commit Message \({c3}").settle()
    with because("c3 changes a.txt and data.bin again, so c2's reviewed marks must not carry over"):
        tui.expect("Files · 0/3").expect(r"▢ M a\.txt").expect(r"▢ M data\.bin").expect(r"\bthree\b")

    # Back on c2 the marks are still there
    tui.keys(")").wait_for(rf"Commit Message \({c2}").settle()
    with because("c2's marks belong to c2's view and must survive visiting c3"):
        tui.expect("Files · 2/3").expect(r"▣ M a\.txt").expect(r"▣ M data\.bin")

    # The whole range was never marked: per-commit marks do not roll up
    tui.keys(")").wait_gone(r"Commit Message \(").settle()
    with because("the cumulative diff of a.txt and data.bin was never marked reviewed"):
        tui.expect("Files · 0/2")
    tui.quit()
