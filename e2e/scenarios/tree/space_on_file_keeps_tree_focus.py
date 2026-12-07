#!/usr/bin/env python3
# Fork feature: `Space` on a file row in the tree expands or collapses that file in the diff, like `Space` in the
# diff, while focus stays in the tree (its hint stays on the status line and `j` moves the tree, not the diff). The
# reviewed mark is kept. Baseline jumped to the file and moved focus to the diff, as `Enter` did.
from e2e import Scenario, because, repos, scenario

B_BODY = "B_BODY changed line"
TREE_HINT = r"j/k move · ↵ open · space fold"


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
    # 80 columns: the longer tree hint must still fit beside the mode chip. The tree starts hidden this narrow.
    tui = s.start("-w", cwd=repo, cols=80)
    tui.wait_for(B_BODY).keys(";e").wait_for("Files · 0/3")
    tui.cursor_on(B_BODY).keys("r")
    tui.wait_for(r"▣ M b\.txt").wait_gone(B_BODY)

    # the tree follows the diff, so its selection is on b.txt
    tui.keys(";h").wait_for(TREE_HINT)
    tui.keys("Space")
    with because("`Space` on a file row must expand it in the diff"):
        tui.wait_for(B_BODY).wait_for("File expanded")
    with because("focus must stay in the tree (its hint comes back once the message clears)"):
        tui.wait_for(TREE_HINT)
    tui.expect(r"▣ M b\.txt").expect("Files · 1/3")

    # `j` moves the tree selection, not the diff cursor
    before = tui.cursor_row()
    tui.keys("j").settle()
    with because("`j` after tree `Space` must move the tree, not the diff"):
        assert tui.cursor_row() == before, tui.screen()

    # back on b.txt, `Space` collapses it again
    tui.keys("k").settle().keys("Space")
    with because("a second `Space` on the file row must collapse it"):
        tui.wait_gone(B_BODY).wait_for("File collapsed")
    tui.wait_for(TREE_HINT).expect(r"▣ M b\.txt")
    tui.quit()
