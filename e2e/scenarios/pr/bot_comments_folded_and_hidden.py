#!/usr/bin/env python3
# Fork feature: bot PR comments collapse to a stub or hide by author (comment_authors). A collapsed CodeRabbit thread
# (in CodeRabbit's current format, a severity badge line above the bold title) shows its title and `… N more lines`;
# `za` unfolds it and `zM` folds it back. CodeRabbit's walkthrough, a PR conversation comment, folds the same way and
# is an `m` stop. SonarCloud, set to hide, is not drawn (its reply in a human thread goes, the human root stays), the
# status bar counts what is hidden, and `:set hiddenauthors` draws it for the session. `:summary` and the comments
# navigator list hidden entries tagged `hidden`.
# Unit tests: src/app/tests/comment_display_tests.rs.
from e2e import Scenario, because, repos, scenario

CONFIG = 'comment_authors = { coderabbitai = "collapse", "sonarcloud[bot]" = "hide" }\n'


@scenario
def main(s: Scenario) -> None:
    repos.write(s.dir / "config/tuicr/config.toml", CONFIG)
    tui = s.pr_open("bot_comments", keep=True)
    tui.wait_for("remote open thread: please reword")

    with because("the CodeRabbit thread is not folded to its title, past the severity badge line"):
        tui.wait_for(r"│  .*Reword the greeting\s*│").wait_for(r"… 11 more lines \(za to unfold\)")
    # The badge line, the explanation and the prompt stay folded away.
    tui.reject("Functional Correctness").reject("The greeting reads oddly").reject("SECRET-PROMPT-TEXT")
    with because("the CodeRabbit walkthrough is not folded to its first meaningful line"):
        tui.wait_for(r"│  .*Walkthrough\s*│").wait_for(r"… 10 more lines \(za to unfold\)")
    tui.reject("WALKTHROUGH-DETAILS")
    with because("the status bar does not count the comments of hidden authors"):
        tui.wait_for(r"3 comments hidden \(sonarcloud\)")
    tui.reject("SONAR-ISSUE")

    tui.cursor_on("Reword the greeting").keys("z", "a")
    with because("za did not unfold the comment at the cursor"):
        tui.wait_for("Functional Correctness").wait_for("The greeting reads oddly")
    tui.keys("z", "M")
    with because("zM did not fold the comment back"):
        tui.wait_gone("Functional Correctness")

    with because("the comments navigator does not list hidden comments, muted and tagged hidden"):
        tui.wait_for(r"src/greet\.rs:2 · hidden").wait_for(r"conversation · hidden")

    # From the CodeRabbit thread (stop 5 of 6), M goes back past README:2 to the walkthrough.
    tui.keys("M", "M")
    with because("m did not stop on the folded walkthrough conversation comment"):
        tui.wait_for(r"Comment 3/6")
    tui.keys("z", "a")
    with because("za did not unfold the walkthrough conversation comment"):
        tui.wait_for("WALKTHROUGH-DETAILS")
    tui.keys("z", "a").wait_gone("WALKTHROUGH-DETAILS")

    # The last file holds the human thread with a SonarCloud reply and the SonarCloud-only thread.
    tui.keys("G")
    with because("hiding the SonarCloud reply took the human root with it"):
        tui.wait_for("human root: greet needs a doc comment")
    tui.reject("SONAR-REPLY").reject("SONAR-ONLY")

    tui.cmd("set hiddenauthors")
    with because(":set hiddenauthors did not draw the hidden comments"):
        tui.wait_for("SONAR-REPLY").wait_for("SONAR-ONLY")
    tui.wait_gone("comments hidden")
    tui.cmd("set nohiddenauthors").wait_gone("SONAR-REPLY")
    tui.wait_for(r"3 comments hidden \(sonarcloud\)")

    tui.cmd("summary").wait_for("Pending Comments")
    tui.keys("a").wait_for("All Comments")
    with because(":summary does not list hidden entries tagged hidden"):
        tui.wait_for(r"PR conversation · @sonarcloud\[bot\] · hidden")
    tui.keys("Escape").wait_gone("All Comments")
    tui.quit()
