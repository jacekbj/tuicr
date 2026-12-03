#!/usr/bin/env python3
# Inside Zellij, `<leader>v` / `:vsplit` open the file at the cursor's line in a new pane to the right, and
# `<leader>x` / `:split` in a pane below; tuicr stays on screen. Outside Zellij they warn and open nothing.
# `zellij` is a stub that records its arguments, so no pane is really opened.
from e2e import Scenario, Tui, repos, scenario, wait_grep


@scenario
def main(s: Scenario) -> None:
    d = s.dir
    repo = repos.git_repo(d / "repo")
    log = d / "zellij.args"
    repos.write(d / "bin" / "zellij", f'#!/bin/sh\nprintf "%s\\n" "$*" >> "{log}"\n').chmod(0o755)
    s.pre_path.append(str(d / "bin"))
    editor = {"EDITOR": f"{d}/ed/vim"}

    def open_review(env: dict[str, str], name: str | None = None) -> Tui:
        tui = s.start("-w", cwd=repo, env=env, name=name)
        tui.wait_for("unstaged line").keys("Escape").cursor_on("unstaged line")
        return tui

    outside = open_review(editor, f"{s.name}_outside")
    outside.keys(";v").wait_for("Split panes need Zellij")
    outside.cmd("split").wait_for("Split panes need Zellij")
    assert not log.exists(), f"zellij was called outside Zellij: {log.read_text()}"
    outside.quit()

    tui = open_review({**editor, "ZELLIJ": "0"})
    pane = r"^action new-pane --direction {} --close-on-exit --cwd .*/repo -- .*/ed/vim \+5 .*/README\.md$"
    for keys, direction, where in (
        (";v", "right", "to the right"),
        (";x", "down", "below"),
        (":vsplit", "right", "to the right"),
        (":split", "down", "below"),
    ):
        if keys.startswith(":"):
            tui.cmd(keys[1:])
        else:
            tui.keys(keys)
        tui.wait_for(f"Opened README.md in a pane {where}")
        wait_grep(log, pane.format(direction))
        log.unlink()
    tui.wait_for("unstaged line")  # the review is still on screen, not handed to an editor
    tui.quit()
