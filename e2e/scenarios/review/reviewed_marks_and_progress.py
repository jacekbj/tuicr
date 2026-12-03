#!/usr/bin/env python3
# r toggles file reviewed (the progress counter follows), R toggles hunk reviewed; both persist with :w, scoped to the
# file they were made on. R on a file's only hunk reviews the file on screen, but the saved file flag stays r's alone.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.diff()
    tui.expect("Files · 0/8")
    tui.keys("r").wait_for("Files · 1/8").expect(r"✓ M README\.md|✓.*README\.md")
    tui.keys("r").wait_for("Files · 0/8")
    tui.keys("r").wait_for("Files · 1/8")
    # hunk reviewed: src/main.rs has one hunk, so marking it reviews the file and folds it
    tui.cursor_on(r'println!\("hello"\)')
    tui.keys("R").wait_for("Files · 2/8").wait_gone(r'println!\("hello"\)')
    tui.save()
    files = s.session()["files"]
    reviewed = sorted(p for p, f in files.items() if f["reviewed"])
    hunks = {p: len(f["reviewed_hunks"]) for p, f in files.items() if f["reviewed_hunks"]}
    assert reviewed == ["README.md"], f"reviewed files {reviewed}, want only README.md"
    assert hunks == {"src/main.rs": 1}, f"reviewed hunks {hunks}, want one in src/main.rs"
    # r on the folded file reopens it and drops its hunk mark
    tui.cursor_on(r"═══ ✓ src/main\.rs").keys("r").wait_for(r'println!\("hello"\)').wait_for("Files · 1/8")
    tui.wait_gone("Saved to")  # the first save's message expires, so the next one is this save's
    tui.save()
    assert s.session()["files"]["src/main.rs"]["reviewed_hunks"] == [], "the hunk mark survived the toggle-off"
    tui.quit()
