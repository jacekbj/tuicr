#!/usr/bin/env python3
# Covers #770: the file tree is as wide as its widest row, capped at a fifth of the terminal.
# Baseline always gave it a fifth, so at 160 columns two short paths sat in a 32-column panel.
# Fork: the title also asks for room for its hunk and line progress, so the row here is wider than that title.
from e2e import Scenario, because, repos, scenario

LONG = "src/a_rather_long_file_name_to_size_tree.rs"


@scenario
def main(s: Scenario) -> None:
    repo = repos.empty_repo(s.dir / "repo")
    repos.write(repo / "notes.txt", "one\n")
    repos.write(repo / LONG, "one\n")
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    repos.write(repo / "notes.txt", "two\n")
    repos.write(repo / LONG, "two\n")
    tui = s.start("-w", cwd=repo, cols=250)
    # `  ▢ M a_rather_long_file_name_to_size_tree.rs` is 45 columns; one column of space and both borders make 48,
    # so 11 rules follow the 35-column title and the diff's border starts right after.
    with because("file tree not sized to its widest row"):
        tui.wait_for(r"^┌ Files · 0/2 · 0% hunks · 0% lines ─{11}┐┌")
    # A fifth of 80 columns is 16, narrower than the row: the cap wins, and the title falls back to the files count.
    tui.resize(80, 45)
    with because("file tree not capped at a fifth of the terminal"):
        tui.wait_for(r"^┌ Files · 0/2 ─┐┌")
    tui.quit()
