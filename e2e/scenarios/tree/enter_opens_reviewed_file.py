#!/usr/bin/env python3
# Fork feature: `Enter` on a reviewed file in the tree opens it in the diff without un-reviewing it: the body shows,
# the cursor lands on its first hunk, the tree keeps it checked and counted, and it folds back once the cursor moves
# to another file. `}` onto a collapsed file lands on its header, not the next file. Baseline left the file collapsed
# and the cursor on the next file, so only `r` (dropping the mark) showed it.
from e2e import Scenario, because, repos, scenario

B_BODY = "B_BODY changed line"


@scenario
def main(s: Scenario) -> None:
    repo = repos.empty_repo(s.dir / "repo")
    for name in ("a", "b", "c"):
        repos.write(repo / f"{name}.txt", f"{name} one\n")
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    repos.write(repo / "a.txt", "a two\n")
    repos.write(repo / "b.txt", B_BODY + "\n")
    repos.write(repo / "c.txt", "c two\n")
    tui = s.start("-w", cwd=repo, cols=200)
    tui.wait_for("Files · 0/3")

    tui.cursor_on(B_BODY).keys("r")
    tui.wait_for("Files · 1/3").wait_for(r"▣ M b\.txt").wait_gone(B_BODY)

    # landing: `}` from a.txt stops on the collapsed b.txt header, not on c.txt
    tui.keys("{").settle().keys("}").settle()
    with because("`}` onto a collapsed file must land on its own header"):
        assert "═══ ✓ b.txt" in tui.cursor_row(), tui.screen()

    # tree Enter on b.txt: the tree follows the diff, so the selection is on b.txt
    tui.keys(";h").settle().keys("Enter")
    with because("`Enter` on a reviewed file must show its body and keep its mark"):
        tui.wait_for(B_BODY).wait_for("Reviewed file opened · marks kept")
    tui.expect(r"┌ b\.txt ─").expect("Files · 1/3").expect(r"▣ M b\.txt")
    with because("the cursor lands on the opened file's first hunk"):
        assert "@@" in tui.cursor_row(), tui.screen()

    # moving to another file folds it back; the mark stays
    tui.keys("}")
    with because("the opened file folds back once the cursor leaves it"):
        tui.wait_gone(B_BODY)
    tui.wait_for(r"┌ c\.txt ─").expect("Files · 1/3").expect(r"▣ M b\.txt")
    tui.quit()
