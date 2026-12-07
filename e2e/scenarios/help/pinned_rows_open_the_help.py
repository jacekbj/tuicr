#!/usr/bin/env python3
# Fork feature: config.toml `help_pinned`: the ? help opens with a "Pinned" section holding copies of the named
# rows (a key, a key picked from a section, a custom row) in config order, each tagged with its source section; the
# originals stay in their own sections. An entry that matches no help row is a startup warning and is skipped.
import re

from e2e import Scenario, repos, scenario

TITLE = r"Help \(j/k scroll, h/l pan, / search\)"
FOLD_ROW = r"za/zo/zc\s+Toggle / unfold / fold the bot comment at cursor"


def index_of(lines: list[str], pattern: str, start: int = 0) -> int:
    """Index of the first line at or after `start` matching `pattern`, -1 if none."""
    return next((i for i in range(start, len(lines)) if re.search(pattern, lines[i])), -1)


@scenario
def main(s: Scenario) -> None:
    repo = repos.git_repo(s.dir / "repo")
    repos.write(
        s.dir / "config" / "tuicr" / "config.toml",
        'help_pinned = ["za", { key = "Space", section = "File Tree" }, { key = "gx", desc = "My pinned note" },'
        ' "no-such-key"]\n',
    )
    tui = s.start("-r", "HEAD~2..HEAD", cwd=repo, keep=True)  # keep: the config written above
    tui.wait_for("Files · 0/8")
    tui.wait_for(r"""help_pinned' entry "no-such-key" matches no help row""")
    tui.keys("?").wait_for(TITLE).wait_for("Pinned")
    lines = tui.screen(join=False).split("\n")
    pinned = index_of(lines, r"│\s*Pinned\s")
    fold_copy = index_of(lines, FOLD_ROW + r".*· Navigation")
    space_copy = index_of(lines, r"Space\s+Toggle directory / fold file, stay in tree\s+· File Tree")
    custom = index_of(lines, r"gx\s+My pinned note")
    navigation = index_of(lines, r"│\s*Navigation\s")
    fold_original = index_of(lines, FOLD_ROW, navigation + 1) if navigation >= 0 else -1
    screen = "\n".join(lines)
    assert pinned >= 0, f"no Pinned header\n{screen}"
    assert pinned < fold_copy < space_copy < custom < navigation, (
        f"pinned rows are not at the top in config order "
        f"(Pinned {pinned}, za {fold_copy}, Space {space_copy}, gx {custom}, Navigation {navigation})\n{screen}"
    )
    assert fold_original > navigation, f"the pinned za row is gone from Navigation\n{screen}"
    assert "· Navigation" not in lines[fold_original], f"the original za row was changed\n{screen}"
    # the status line may still carry the startup warning; the help itself must not show the entry
    assert index_of(lines[:-1], r"no-such-key") < 0, f"the unmatched entry was drawn\n{screen}"
    tui.keys("?").wait_gone(TITLE)
    tui.quit()
