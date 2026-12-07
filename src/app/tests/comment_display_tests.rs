//! Bot PR comments folded to a stub or hidden by author (`comment_authors`):
//! what the diff draws, `za` / `zR` / `zM`, `:set hiddenauthors`, the
//! status-bar count, m/M, search, `:summary`, unseen counts, export, and
//! that the annotation model keeps matching the render throughout.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use super::summary_all_scope_tests::{
    A, B, open_summary, pr_app, pr_info, select_target, thread, thread_idx,
};
use crate::app::{AnnotatedLine, App, DiffViewMode, InputMode, SeenTarget, SummaryScope};
use crate::forge::remote_comments::{
    AuthorDisplayMode, RemoteReviewComment, RemoteReviewState, RemoteReviewSummary,
};
use crate::forge::traits::PullRequestIssueComment;
use crate::handler::{handle_command_action, handle_key, handle_summary_action};
use crate::input::Action;

const BOT_BODY: &str = "<!-- This is an auto-generated comment by CodeRabbit -->\n\n_⚠️ Potential issue_\n\n**Reword the greeting**\n\n<details>\n<summary>🤖 Prompt for AI Agents</summary>\n\nSECRET-PROMPT-TEXT\n</details>";
const BOT_SUMMARY: &str =
    "**Actionable comments posted: 1**\n\n<details>\nSUMMARY-DETAILS\n</details>";

fn comment(id: &str, author: &str, body: &str) -> RemoteReviewComment {
    RemoteReviewComment {
        id: id.into(),
        author: Some(author.into()),
        body: body.into(),
        url: format!("https://example.com/{id}"),
        ..Default::default()
    }
}

fn summary(id: &str, author: &str, body: &str) -> RemoteReviewSummary {
    RemoteReviewSummary {
        id: id.into(),
        author: Some(author.into()),
        body: body.into(),
        state: RemoteReviewState::Commented,
        created_at: None,
        url: format!("https://example.com/{id}"),
    }
}

fn issue_comment(id: &str, author: &str, body: &str) -> PullRequestIssueComment {
    PullRequestIssueComment {
        id: Some(id.into()),
        author: Some(author.into()),
        body: body.into(),
        url: None,
        created_at: None,
    }
}

fn bot_rules() -> BTreeMap<String, AuthorDisplayMode> {
    BTreeMap::from([
        ("coderabbitai".to_string(), AuthorDisplayMode::Collapse),
        ("sonarcloud[bot]".to_string(), AuthorDisplayMode::Hide),
    ])
}

/// A PR with a human thread, a CodeRabbit thread, a human thread with a
/// SonarCloud reply, a SonarCloud-only thread, a CodeRabbit thread on a line
/// outside every hunk, CodeRabbit and SonarCloud review summaries, and a
/// human and a SonarCloud conversation comment. The built-in default rules
/// apply until a test configures `comment_authors`.
fn bot_app_with_default_rules() -> App {
    let mut app = pr_app();
    let mut bot = thread("T-bot", A, Some(3), "");
    bot.comments = vec![comment("T-bot-root", "coderabbitai[bot]", BOT_BODY)];
    let mut mixed = thread("T-mixed", A, Some(4), "mixed root");
    mixed
        .comments
        .push(comment("T-mixed-reply", "sonarcloud[bot]", "SONAR-REPLY"));
    let mut sonar = thread("T-sonar", B, Some(1), "");
    sonar.comments = vec![comment("T-sonar-root", "sonarcloud[bot]", "SONAR-ONLY")];
    let mut outside = thread("T-outside", A, Some(40), "");
    outside.comments = vec![comment(
        "T-outside-root",
        "coderabbitai[bot]",
        &BOT_BODY.replace("SECRET-PROMPT-TEXT", "OUTSIDE-PROMPT-TEXT"),
    )];
    app.forge_review_threads = vec![
        thread("T-human", A, Some(2), "human thread"),
        bot,
        mixed,
        sonar,
        outside,
    ];
    app.forge_review_summaries = vec![
        summary("R-bot", "coderabbitai[bot]", BOT_SUMMARY),
        summary("R-sonar", "sonarcloud[bot]", "SONAR-SUMMARY"),
    ];
    app.pr_info = Some(pr_info(vec![
        issue_comment("IC_1", "dave", "conversation"),
        issue_comment("IC_2", "sonarcloud[bot]", "SONAR-ISSUE"),
    ]));
    app.rebuild_annotations();
    // A first frame sizes the viewport, which the PR header rows wrap to.
    screen(&mut app);
    app
}

fn bot_app() -> App {
    let mut app = bot_app_with_default_rules();
    app.apply_comment_authors_config(bot_rules());
    app
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let modifiers = if c.is_ascii_uppercase() {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        };
        handle_key(app, KeyEvent::new(KeyCode::Char(c), modifiers));
    }
}

fn run_command(app: &mut App, command: &str) {
    app.enter_command_mode();
    app.command_buffer.push_str(command);
    handle_command_action(app, Action::SubmitInput);
}

/// The whole frame, tall enough that the diff fits.
fn screen(app: &mut App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(140, 160)).expect("terminal");
    terminal
        .draw(|frame| crate::ui::render(frame, app))
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn summary_screen(app: &mut App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 80)).expect("terminal");
    terminal
        .draw(|frame| crate::ui::summary_popup::render_summary(frame, app, frame.area()))
        .expect("draw summary");
    let buffer = terminal.backend().buffer().clone();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn message(app: &App) -> Option<&str> {
    app.message.as_ref().map(|m| m.content.as_str())
}

fn thread_rows(app: &App, id: &str) -> Vec<usize> {
    let idx = thread_idx(app, id);
    app.line_annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| {
            matches!(annotation, AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == idx)
        })
        .map(|(row, _)| row)
        .collect()
}

fn cursor_on_thread(app: &mut App, id: &str) {
    app.diff_state.cursor_line = *thread_rows(app, id)
        .first()
        .unwrap_or_else(|| panic!("thread {id} has no rows"));
}

fn diff_row(app: &App, path: &str, new_lineno: u32) -> usize {
    app.line_annotations
        .iter()
        .position(|annotation| match annotation {
            AnnotatedLine::DiffLine {
                file_idx,
                new_lineno: line,
                ..
            }
            | AnnotatedLine::SideBySideLine {
                file_idx,
                new_lineno: line,
                ..
            } => {
                *line == Some(new_lineno)
                    && app.diff_files[*file_idx].display_path() == std::path::Path::new(path)
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("no row for {path}:{new_lineno}"))
}

fn assert_rows_match_render(app: &App, context: &str) {
    assert_eq!(
        app.total_lines(),
        app.line_annotations.len(),
        "row count drifted: {context}"
    );
}

#[test]
fn should_fold_coderabbit_comments_with_no_config() {
    let mut app = bot_app_with_default_rules();

    let screen = screen(&mut app);

    assert!(screen.contains("Reword the greeting"), "{screen}");
    assert!(
        screen.contains("… 10 more lines (za to unfold)"),
        "{screen}"
    );
    assert!(!screen.contains("SECRET-PROMPT-TEXT"), "{screen}");
    // The severity label line above the title is skipped.
    assert!(!screen.contains("Potential issue"), "{screen}");
    // Not configured to hide: SonarCloud draws in full.
    assert!(screen.contains("SONAR-REPLY"), "{screen}");
}

#[test]
fn should_unfold_and_fold_the_comment_at_the_cursor_with_za() {
    let mut app = bot_app();
    cursor_on_thread(&mut app, "T-bot");
    let header = app.diff_state.cursor_line;
    // Move to the stub's marker row first: za works from any row.
    app.diff_state.cursor_line = header + 2;

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    let unfolded = screen(&mut app);
    assert!(unfolded.contains("SECRET-PROMPT-TEXT"), "{unfolded}");
    assert_eq!(
        app.diff_state.cursor_line, header,
        "the cursor lands on the comment's header"
    );
    assert_rows_match_render(&app, "unfolded");

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Folded comment"));
    assert!(!screen(&mut app).contains("SECRET-PROMPT-TEXT"));
    assert_eq!(app.diff_state.cursor_line, header);
}

#[test]
fn should_unfold_everything_with_zr_and_fold_it_back_with_zm() {
    let mut app = bot_app();

    press(&mut app, "zR");

    assert_eq!(message(&app), Some("Unfolded 3 comments"));
    let unfolded = screen(&mut app);
    assert!(unfolded.contains("SECRET-PROMPT-TEXT"), "{unfolded}");
    assert!(unfolded.contains("SUMMARY-DETAILS"), "{unfolded}");
    assert_rows_match_render(&app, "after zR");

    press(&mut app, "zM");

    assert_eq!(message(&app), Some("Folded all comments"));
    let folded = screen(&mut app);
    assert!(!folded.contains("SECRET-PROMPT-TEXT"), "{folded}");
    assert!(!folded.contains("SUMMARY-DETAILS"), "{folded}");
}

#[test]
fn should_warn_when_za_is_on_a_human_comment() {
    let mut app = bot_app();
    cursor_on_thread(&mut app, "T-human");

    press(&mut app, "za");

    assert_eq!(
        message(&app),
        Some("Only comments by collapsed authors fold (comment_authors)")
    );
}

#[test]
fn should_fold_the_bot_comment_from_its_thread_footer() {
    let mut app = bot_app();
    let idx = thread_idx(&app, "T-bot");
    app.forge_review_threads[idx]
        .comments
        .push(comment("T-bot-reply", "bob", "a human reply"));
    app.rebuild_annotations();
    // The closing rule belongs to bob's reply.
    app.diff_state.cursor_line = *thread_rows(&app, "T-bot").last().expect("footer");

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    assert!(screen(&mut app).contains("SECRET-PROMPT-TEXT"));
}

#[test]
fn should_copy_the_full_body_of_a_folded_comment() {
    let mut app = bot_app();
    cursor_on_thread(&mut app, "T-bot");
    app.diff_state.cursor_line += 1; // the stub line

    assert_eq!(
        app.remote_comment_content_at_cursor().as_deref(),
        Some(BOT_BODY)
    );
}

#[test]
fn should_copy_the_first_drawn_comment_from_the_anchor_line_when_the_root_is_hidden() {
    let mut app = bot_app();
    let idx = thread_idx(&app, "T-sonar");
    app.forge_review_threads[idx]
        .comments
        .push(comment("T-sonar-reply", "bob", "bob replies"));
    app.rebuild_annotations();
    app.diff_state.cursor_line = diff_row(&app, B, 1);

    assert_eq!(
        app.remote_comment_content_at_cursor().as_deref(),
        Some("bob replies")
    );
    let screen = screen(&mut app);
    assert!(screen.contains("[github @bob new] L1"), "{screen}");
    assert!(!screen.contains("SONAR-ONLY"), "{screen}");
}

#[test]
fn should_draw_a_mixed_thread_without_its_hidden_reply() {
    let mut app = bot_app();

    let screen = screen(&mut app);

    assert!(screen.contains("mixed root"), "{screen}");
    assert!(!screen.contains("SONAR-REPLY"), "{screen}");
    assert!(!screen.contains("@sonarcloud"), "{screen}");
}

#[test]
fn should_give_a_hidden_thread_no_rows_and_skip_it_with_m() {
    let mut app = bot_app();
    assert!(thread_rows(&app, "T-sonar").is_empty());

    let mut stops = Vec::new();
    app.diff_state.cursor_line = 0;
    for _ in 0..8 {
        app.next_comment();
        if let Some(AnnotatedLine::RemoteThreadLine { thread_idx, .. }) =
            app.line_annotations.get(app.diff_state.cursor_line)
        {
            stops.push(app.forge_review_threads[*thread_idx].id.clone());
        }
    }

    assert!(stops.contains(&"T-bot".to_string()), "{stops:?}");
    assert!(!stops.contains(&"T-sonar".to_string()), "{stops:?}");
}

#[test]
fn should_draw_no_rows_for_a_hidden_summary_or_conversation_comment() {
    let mut app = bot_app();

    assert!(!app.line_annotations.iter().any(|annotation| matches!(
        annotation,
        AnnotatedLine::RemoteReviewSummaryLine { summary_idx: 1 }
    )));
    assert!(
        !app.line_annotations
            .iter()
            .any(|annotation| matches!(annotation, AnnotatedLine::IssueComment { comment_idx: 1 }))
    );
    let screen = screen(&mut app);
    assert!(!screen.contains("SONAR-SUMMARY"), "{screen}");
    assert!(!screen.contains("SONAR-ISSUE"), "{screen}");
    assert!(screen.contains("conversation"), "{screen}");
}

#[test]
fn should_drop_section_headers_when_everything_in_them_is_hidden() {
    let mut app = pr_app();
    app.forge_review_summaries = vec![summary("R-sonar", "sonarcloud[bot]", "SONAR-SUMMARY")];
    app.pr_info = Some(pr_info(vec![issue_comment(
        "IC_2",
        "sonarcloud[bot]",
        "SONAR-ISSUE",
    )]));
    app.rebuild_annotations();
    assert!(screen(&mut app).contains("PR #7 Comments"));

    app.apply_comment_authors_config(bot_rules());

    let screen = screen(&mut app);
    assert!(!screen.contains("PR #7 Comments"), "{screen}");
    assert!(!screen.contains("Review Comments"), "{screen}");
    assert!(
        !app.line_annotations
            .iter()
            .any(|annotation| matches!(annotation, AnnotatedLine::IssueCommentsHeader))
    );
    assert_rows_match_render(&app, "everything hidden");
}

#[test]
fn should_count_hidden_comments_in_the_status_bar_and_show_them_on_demand() {
    let mut app = bot_app();

    assert!(screen(&mut app).contains(" 4 comments hidden (sonarcloud) "));

    run_command(&mut app, "set hiddenauthors");

    assert_eq!(message(&app), Some("Showing comments by hidden authors"));
    let shown = screen(&mut app);
    assert!(!shown.contains("comments hidden"), "{shown}");
    for text in ["SONAR-REPLY", "SONAR-ONLY", "SONAR-SUMMARY", "SONAR-ISSUE"] {
        assert!(shown.contains(text), "{text} not drawn:\n{shown}");
    }
    assert_rows_match_render(&app, "shown");

    run_command(&mut app, "set nohiddenauthors");

    let hidden = screen(&mut app);
    assert!(!hidden.contains("SONAR-REPLY"), "{hidden}");
    assert!(
        hidden.contains(" 4 comments hidden (sonarcloud) "),
        "{hidden}"
    );

    run_command(&mut app, "set hiddenauthors!");
    assert!(app.remote_display.show_hidden());
    run_command(&mut app, "comments showhidden");
    assert!(app.remote_display.show_hidden());
}

#[test]
fn should_not_count_hidden_comments_that_comments_visibility_hides_anyway() {
    let mut app = bot_app();
    let idx = thread_idx(&app, "T-sonar");
    app.forge_review_threads[idx].is_resolved = true;
    app.rebuild_annotations();

    assert_eq!(
        app.hidden_remote_comment_summary(),
        Some((3, vec!["sonarcloud".to_string()]))
    );
}

#[test]
fn should_warn_about_hidden_authors_without_hide_rules_or_outside_a_pr() {
    let mut app = bot_app_with_default_rules();

    run_command(&mut app, "set hiddenauthors");

    assert_eq!(message(&app), Some("No hidden authors in comment_authors"));
    assert!(!app.remote_display.show_hidden());
}

#[test]
fn should_never_count_hidden_authors_as_new() {
    let mut app = bot_app();
    // human thread, CodeRabbit thread, mixed root, outside thread, CodeRabbit
    // summary, dave's conversation comment
    assert_eq!(app.new_remote_comment_count(), 6);

    run_command(&mut app, "set hiddenauthors");

    assert_eq!(app.new_remote_comment_count(), 6);

    app.toggle_seen(SeenTarget::Thread(thread_idx(&app, "T-sonar")));
    assert_eq!(
        message(&app),
        Some("Your own comments and hidden authors never count as new")
    );
}

#[test]
fn should_find_folded_text_and_skip_hidden_text_in_search() {
    let mut app = bot_app();
    app.diff_state.cursor_line = 0;
    app.search_buffer = "SECRET-PROMPT".to_string();

    assert!(app.search_in_diff_from_cursor());

    let bot_rows = thread_rows(&app, "T-bot");
    assert!(
        bot_rows.contains(&app.diff_state.cursor_line),
        "landed on {:?}, bot rows {bot_rows:?}",
        app.line_annotations[app.diff_state.cursor_line]
    );

    app.search_buffer = "SONAR-REPLY".to_string();
    app.search_in_diff_from_cursor();
    assert!(app.search_matches.is_empty());
}

#[test]
fn should_land_a_search_on_the_matching_reply_not_the_thread_root() {
    let mut app = bot_app();
    let idx = thread_idx(&app, "T-human");
    app.forge_review_threads[idx].comments.push(comment(
        "T-human-bot",
        "coderabbitai[bot]",
        BOT_BODY,
    ));
    app.rebuild_annotations();
    app.diff_state.cursor_line = 0;
    app.search_buffer = "SECRET-PROMPT".to_string();

    app.search_in_diff_from_cursor();

    assert_eq!(
        app.line_annotations[app.diff_state.cursor_line],
        AnnotatedLine::RemoteThreadLine {
            thread_idx: idx,
            comment_idx: 1
        }
    );
}

#[test]
fn should_list_hidden_entries_in_the_summary_and_explain_the_jump() {
    let mut app = bot_app();
    open_summary(&mut app, SummaryScope::All);

    let summary = summary_screen(&mut app);

    assert!(summary.contains("· hidden"), "{summary}");
    assert!(summary.contains("SONAR-ONLY"), "{summary}");
    assert!(summary.contains("↳ @sonarcloud[bot] · hidden"), "{summary}");

    select_target(&mut app, "T-sonar");
    handle_summary_action(&mut app, Action::SubmitInput);

    assert_eq!(app.input_mode, InputMode::Summary);
    assert_eq!(
        message(&app),
        Some("Comments by hidden authors are not drawn; :set hiddenauthors shows them")
    );
}

#[test]
fn should_keep_rows_and_render_in_step_in_both_views() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let mut app = bot_app();
        app.diff_view_mode = mode;
        app.rebuild_annotations();
        assert_rows_match_render(&app, &format!("{mode:?} folded"));
        app.unfold_all_comments();
        assert_rows_match_render(&app, &format!("{mode:?} unfolded"));
        app.fold_all_comments();
        app.set_show_hidden_authors(true);
        assert_rows_match_render(&app, &format!("{mode:?} shown"));
        app.set_show_hidden_authors(false);
        assert_rows_match_render(&app, &format!("{mode:?} hidden"));
        assert!(!thread_rows(&app, "T-outside").is_empty(), "{mode:?}");
    }
}

#[test]
fn should_keep_the_cursor_on_its_diff_line_when_rows_above_change() {
    let mut app = bot_app();
    let target = diff_row(&app, B, 2);
    app.diff_state.cursor_line = target;

    press(&mut app, "zR");
    assert_eq!(app.diff_state.cursor_line, diff_row(&app, B, 2), "zR");
    assert_ne!(app.diff_state.cursor_line, target, "rows were added above");

    press(&mut app, "zM");
    assert_eq!(app.diff_state.cursor_line, diff_row(&app, B, 2), "zM");

    run_command(&mut app, "set hiddenauthors");
    assert_eq!(app.diff_state.cursor_line, diff_row(&app, B, 2), "shown");

    run_command(&mut app, "set nohiddenauthors");
    assert_eq!(app.diff_state.cursor_line, diff_row(&app, B, 2), "hidden");
}

#[test]
fn should_land_on_the_thread_when_the_reply_under_the_cursor_is_hidden() {
    let mut app = bot_app();
    run_command(&mut app, "set hiddenauthors");
    let mixed = thread_idx(&app, "T-mixed");
    app.diff_state.cursor_line = app
        .line_annotations
        .iter()
        .position(|annotation| {
            *annotation
                == AnnotatedLine::RemoteThreadLine {
                    thread_idx: mixed,
                    comment_idx: 1,
                }
        })
        .expect("reply row");

    run_command(&mut app, "set nohiddenauthors");

    assert!(
        thread_rows(&app, "T-mixed").contains(&app.diff_state.cursor_line),
        "{:?}",
        app.line_annotations[app.diff_state.cursor_line]
    );
}

#[test]
fn should_show_coderabbit_in_full_after_an_empty_comment_authors_table() {
    let mut app = bot_app();
    let folded_rows = app.line_annotations.len();

    app.apply_comment_authors_config(BTreeMap::new());

    assert!(app.line_annotations.len() > folded_rows);
    let screen = screen(&mut app);
    assert!(screen.contains("SECRET-PROMPT-TEXT"), "{screen}");
    assert!(screen.contains("SONAR-REPLY"), "{screen}");
}

#[test]
fn should_export_the_full_bodies_of_folded_and_hidden_comments() {
    let mut app = bot_app();
    app.output_to_stdout = true;

    crate::handler::dispatch_action(&mut app, Action::ExportToClipboard);

    let exported = app.pending_stdout_output.as_deref().expect("export");
    assert!(exported.contains("SECRET-PROMPT-TEXT"), "{exported}");
    assert!(exported.contains("SONAR-ONLY"), "{exported}");
    assert!(exported.contains("SONAR-REPLY"), "{exported}");
}

/// Render at `width` x `height`, which sizes the viewport the scroll and
/// cursor maths use.
fn draw_at(app: &mut App, width: u16, height: u16) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal
        .draw(|frame| crate::ui::render(frame, app))
        .expect("draw");
}

fn screen_row(app: &App, row: usize) -> usize {
    row - app.diff_state.scroll_offset
}

fn row_of(app: &App, annotation: &AnnotatedLine) -> usize {
    app.line_annotations
        .iter()
        .position(|a| a == annotation)
        .unwrap_or_else(|| panic!("no row for {annotation:?}"))
}

#[test]
fn should_keep_the_cursor_on_its_body_row_when_a_hidden_reply_after_it_comes_and_goes() {
    let mut app = bot_app();
    let mixed = thread_idx(&app, "T-mixed");
    app.forge_review_threads[mixed].comments[0].body = "L1\nL2\nL3\nL4\nL5".into();
    app.rebuild_annotations();
    let root = AnnotatedLine::RemoteThreadLine {
        thread_idx: mixed,
        comment_idx: 0,
    };
    // header, L1..L5: the cursor on L4
    let l4 = row_of(&app, &root) + 4;
    app.diff_state.cursor_line = l4;

    run_command(&mut app, "set hiddenauthors");

    // The closing rule moved to the reply; the root's body row stays put.
    assert_eq!(app.diff_state.cursor_line, row_of(&app, &root) + 4);

    run_command(&mut app, "set nohiddenauthors");

    assert_eq!(app.diff_state.cursor_line, row_of(&app, &root) + 4);
}

#[test]
fn should_keep_the_cursor_on_the_thread_closing_rule_when_it_moves_to_another_comment() {
    let mut app = bot_app();
    // The root owns the closing rule while the reply is hidden.
    app.diff_state.cursor_line = *thread_rows(&app, "T-mixed").last().expect("footer");

    run_command(&mut app, "set hiddenauthors");

    assert_eq!(
        Some(&app.diff_state.cursor_line),
        thread_rows(&app, "T-mixed").last(),
        "now the reply's closing rule"
    );

    run_command(&mut app, "set nohiddenauthors");

    assert_eq!(
        Some(&app.diff_state.cursor_line),
        thread_rows(&app, "T-mixed").last()
    );
}

#[test]
fn should_not_snap_back_a_view_scrolled_past_the_end_when_folding() {
    let mut app = bot_app();
    let mut last = thread("T-last", B, Some(2), "");
    last.comments = vec![comment("T-last-root", "coderabbitai[bot]", BOT_BODY)];
    app.forge_review_threads.push(last);
    app.rebuild_annotations();
    draw_at(&mut app, 140, 20);
    cursor_on_thread(&mut app, "T-last");
    let header = app.diff_state.cursor_line;
    app.cursor_to_top();
    let row = screen_row(&app, header);

    press(&mut app, "za");
    assert_eq!(message(&app), Some("Unfolded comment"));
    assert_eq!(app.diff_state.cursor_line, header);
    assert_eq!(screen_row(&app, header), row, "after unfolding");

    press(&mut app, "za");
    assert_eq!(message(&app), Some("Folded comment"));
    assert_eq!(app.diff_state.cursor_line, header);
    assert_eq!(screen_row(&app, header), row, "after folding");
}

#[test]
fn should_keep_the_comment_header_on_its_screen_row_when_za_is_pressed_inside_the_box() {
    let mut app = bot_app();
    draw_at(&mut app, 140, 20);
    cursor_on_thread(&mut app, "T-bot");
    let header = app.diff_state.cursor_line;
    app.diff_state.scroll_offset = header - 5;
    app.diff_state.cursor_line = header + 2; // the marker row

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    assert_eq!(app.diff_state.cursor_line, header);
    assert_eq!(screen_row(&app, header), 5);
}

#[test]
fn should_fold_the_bot_comment_from_the_diff_line_its_thread_hangs_off() {
    let mut app = bot_app();
    app.diff_state.cursor_line = diff_row(&app, A, 3);

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    assert!(screen(&mut app).contains("SECRET-PROMPT-TEXT"));
    assert_eq!(
        app.line_annotations[app.diff_state.cursor_line],
        AnnotatedLine::RemoteThreadLine {
            thread_idx: thread_idx(&app, "T-bot"),
            comment_idx: 0
        }
    );
}

#[test]
fn should_unfold_and_fold_with_zo_and_zc_and_all_with_zr_and_zm() {
    let mut app = bot_app();
    cursor_on_thread(&mut app, "T-bot");

    press(&mut app, "zc");
    assert_eq!(message(&app), Some("Comment is already folded"));
    press(&mut app, "zo");
    assert_eq!(message(&app), Some("Unfolded comment"));
    press(&mut app, "zo");
    assert_eq!(message(&app), Some("Comment is already unfolded"));
    assert!(screen(&mut app).contains("SECRET-PROMPT-TEXT"));
    press(&mut app, "zc");
    assert_eq!(message(&app), Some("Folded comment"));
    assert!(!screen(&mut app).contains("SECRET-PROMPT-TEXT"));

    press(&mut app, "zr");
    assert_eq!(message(&app), Some("Unfolded 3 comments"));
    press(&mut app, "zm");
    assert_eq!(message(&app), Some("Folded all comments"));
    assert!(!screen(&mut app).contains("SECRET-PROMPT-TEXT"));
}

#[test]
fn should_count_only_shown_comments_in_the_zr_message() {
    let mut app = bot_app();
    let outside = thread_idx(&app, "T-outside");
    app.forge_review_threads[outside].is_resolved = true;
    app.rebuild_annotations();
    assert!(thread_rows(&app, "T-outside").is_empty());

    press(&mut app, "zR");

    assert_eq!(message(&app), Some("Unfolded 2 comments"));

    // Only the resolved one is left folded: it unfolds, but nothing shows.
    press(&mut app, "zM");
    app.forge_review_threads
        .retain(|thread| thread.id == "T-outside");
    app.forge_review_summaries.clear();
    app.rebuild_annotations();

    press(&mut app, "zR");

    assert_eq!(message(&app), Some("No folded comments shown"));
}

#[test]
fn should_not_count_hidden_comments_on_collapsed_or_undrawn_files() {
    let mut app = bot_app();
    assert_eq!(
        app.hidden_remote_comment_summary(),
        Some((4, vec!["sonarcloud".to_string()]))
    );
    let b = app
        .diff_files
        .iter()
        .position(|file| file.display_path() == std::path::Path::new(B))
        .expect("file B");

    // T-sonar is on B: reviewed, B collapses and the thread draws nothing.
    app.toggle_reviewed_for_file_idx(b, false);
    assert!(app.should_collapse_file(b));
    assert!(thread_rows(&app, "T-sonar").is_empty());

    assert_eq!(
        app.hidden_remote_comment_summary(),
        Some((3, vec!["sonarcloud".to_string()]))
    );

    // Single-file view on A draws neither B nor its threads.
    app.toggle_reviewed_for_file_idx(b, false);
    assert!(!app.should_collapse_file(b));
    app.diff_state.current_file_idx = 0;
    app.is_single_file_view = true;
    app.rebuild_annotations();

    assert_eq!(
        app.hidden_remote_comment_summary(),
        Some((3, vec!["sonarcloud".to_string()]))
    );
}

#[test]
fn should_list_hidden_comments_muted_in_the_navigator_and_skip_them_with_m() {
    use crate::app::{CommentNavigatorKey, CommentNavigatorKind};

    let mut app = bot_app();
    let sonar = thread_idx(&app, "T-sonar");

    let items = app.build_comment_navigator_items();

    let hidden: Vec<&CommentNavigatorKey> = items
        .iter()
        .filter(|item| matches!(item.kind, CommentNavigatorKind::Remote { hidden: true, .. }))
        .map(|item| &item.key)
        .collect();
    assert_eq!(
        hidden,
        vec![
            &CommentNavigatorKey::RemoteReview { summary_idx: 1 },
            &CommentNavigatorKey::IssueComment { comment_idx: 1 },
            &CommentNavigatorKey::Remote { thread_idx: sonar },
        ]
    );
    let first_hidden = items.len() - hidden.len();
    assert!(
        items[first_hidden..]
            .iter()
            .all(|item| matches!(item.kind, CommentNavigatorKind::Remote { hidden: true, .. })),
        "hidden items come after every drawn one"
    );

    // Enter on one explains rather than moving.
    let cursor = app.diff_state.cursor_line;
    app.comment_navigator_state.select(items.len() - 1);
    assert!(!app.jump_to_selected_comment());
    assert_eq!(app.diff_state.cursor_line, cursor);
    assert_eq!(
        message(&app),
        Some("Comments by hidden authors are not drawn; :set hiddenauthors shows them")
    );

    // m from the last drawn comment wraps to the first, never to a hidden one.
    app.diff_state.cursor_line = app.line_annotations.len() - 1;
    app.next_comment();
    assert_eq!(app.comment_navigator_state.selected(), 0);
    assert_eq!(
        message(&app),
        Some(format!("Comment 1/{first_hidden}").as_str())
    );

    let navigator = {
        let mut terminal = Terminal::new(TestBackend::new(140, 160)).expect("terminal");
        terminal
            .draw(|frame| crate::ui::render(frame, &mut app))
            .expect("draw");
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(navigator.contains("src/b.rs:1 · hidden"), "{navigator}");
    assert!(navigator.contains("conversation · hidden"), "{navigator}");

    // Shown, they are ordinary drawn items again.
    run_command(&mut app, "set hiddenauthors");
    assert!(
        app.build_comment_navigator_items()
            .iter()
            .all(|item| !matches!(item.kind, CommentNavigatorKind::Remote { hidden: true, .. }))
    );
}

/// A PR with a CodeRabbit walkthrough posted as a conversation comment.
fn walkthrough_app() -> App {
    let mut app = bot_app();
    let walkthrough = "<!-- walkthrough_start -->\n## Walkthrough\n\nThe change reworks the greeting.\n\nWALKTHROUGH-DETAILS\n- a\n- b";
    app.pr_info
        .as_mut()
        .expect("pr info")
        .issue_comments
        .push(issue_comment("IC_3", "coderabbitai[bot]", walkthrough));
    app.rebuild_annotations();
    app
}

#[test]
fn should_fold_and_unfold_a_coderabbit_conversation_comment() {
    let mut app = walkthrough_app();
    let walkthrough = AnnotatedLine::IssueComment { comment_idx: 2 };
    let folded = screen(&mut app);
    assert!(folded.contains("Walkthrough"), "{folded}");
    assert!(!folded.contains("WALKTHROUGH-DETAILS"), "{folded}");
    assert!(folded.contains("… 7 more lines (za to unfold)"), "{folded}");
    assert_rows_match_render(&app, "walkthrough folded");
    app.diff_state.cursor_line = row_of(&app, &walkthrough) + 2;

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    assert!(screen(&mut app).contains("WALKTHROUGH-DETAILS"));
    assert_eq!(app.diff_state.cursor_line, row_of(&app, &walkthrough));
    assert_rows_match_render(&app, "walkthrough unfolded");

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Folded comment"));
    assert!(!screen(&mut app).contains("WALKTHROUGH-DETAILS"));

    // zR counts it with the two threads and the summary.
    press(&mut app, "zR");
    assert_eq!(message(&app), Some("Unfolded 4 comments"));
    assert!(screen(&mut app).contains("WALKTHROUGH-DETAILS"));
}

#[test]
fn should_stop_on_a_folded_conversation_comment_with_m() {
    let mut app = walkthrough_app();
    app.diff_state.cursor_line = 0;

    let mut stops = Vec::new();
    for _ in 0..4 {
        app.next_comment();
        stops.push(app.line_annotations[app.diff_state.cursor_line].clone());
    }

    assert!(
        stops.contains(&AnnotatedLine::IssueComment { comment_idx: 2 }),
        "{stops:?}"
    );
    assert!(
        stops.contains(&AnnotatedLine::IssueComment { comment_idx: 0 }),
        "{stops:?}"
    );
}

fn seen_mark(app: &App, key: &str) -> Option<String> {
    app.session.seen_remote_comments.get(key).cloned()
}

#[test]
fn should_refuse_to_toggle_seen_on_a_hidden_navigator_entry_and_keep_its_mark() {
    use crate::app::{CommentNavigatorKey, CommentNavigatorKind};
    use crate::forge::remote_comments::body_fingerprint;

    let mut app = bot_app();
    let fingerprint = body_fingerprint("SONAR-ISSUE");
    app.session
        .seen_remote_comments
        .insert("IC_2".into(), fingerprint.clone());
    app.dirty = false;
    let items = app.build_comment_navigator_items();
    let hidden = items
        .iter()
        .position(|item| {
            item.key == CommentNavigatorKey::IssueComment { comment_idx: 1 }
                && matches!(item.kind, CommentNavigatorKind::Remote { hidden: true, .. })
        })
        .expect("hidden conversation entry");
    app.comment_navigator_state.select(hidden);

    app.toggle_seen_of_selected_navigator_item();

    assert_eq!(
        message(&app),
        Some("Comments by hidden authors are not drawn; :set hiddenauthors shows them")
    );
    assert_eq!(seen_mark(&app, "IC_2"), Some(fingerprint));
    assert!(!app.dirty);
}

#[test]
fn should_keep_the_marks_of_comments_that_can_never_be_new_when_toggled() {
    use crate::forge::remote_comments::body_fingerprint;

    let mut app = bot_app();
    // Shown, a hidden author's comment is drawn and `s` reaches it.
    run_command(&mut app, "set hiddenauthors");
    app.pr_viewer_login = Some("dave".into());
    let sonar = body_fingerprint("SONAR-ISSUE");
    let own = body_fingerprint("conversation");
    app.session
        .seen_remote_comments
        .insert("IC_2".into(), sonar.clone());
    app.session
        .seen_remote_comments
        .insert("IC_1".into(), own.clone());
    app.dirty = false;

    for target in [SeenTarget::IssueComment(1), SeenTarget::IssueComment(0)] {
        app.toggle_seen(target);

        assert_eq!(
            message(&app),
            Some("Your own comments and hidden authors never count as new")
        );
    }
    assert_eq!(seen_mark(&app, "IC_2"), Some(sonar));
    assert_eq!(seen_mark(&app, "IC_1"), Some(own));
    assert!(!app.dirty);

    // Dropping the hide rule does not bring the comment back as new.
    app.apply_comment_authors_config(BTreeMap::new());
    let info = app.pr_info.as_ref().expect("pr info");
    assert!(!app.issue_comment_is_new(&info.issue_comments[1]));
}

#[test]
fn should_warn_when_marking_a_conversation_comment_without_an_id_seen() {
    let mut app = bot_app();
    app.pr_info
        .as_mut()
        .expect("pr info")
        .issue_comments
        .push(PullRequestIssueComment {
            id: None,
            author: Some("erin".into()),
            body: "no id".into(),
            url: None,
            created_at: None,
        });
    app.rebuild_annotations();
    app.message = None;
    app.dirty = false;

    app.toggle_seen(SeenTarget::IssueComment(2));

    assert_eq!(
        message(&app),
        Some("This comment has no id, so it cannot be marked seen")
    );
    assert!(!app.dirty);
}

#[test]
fn should_not_match_file_level_threads_on_rows_without_a_number_on_their_side() {
    use crate::forge::remote_comments::RemoteCommentSide;
    use crate::model::{DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin};

    let mut app = pr_app();
    let line = |origin, old_lineno: Option<u32>, new_lineno: Option<u32>| DiffLine {
        origin,
        content: "x".into(),
        old_lineno,
        new_lineno,
        raw_content: None,
        highlighted_spans: None,
        stage: None,
    };
    let hunks = vec![DiffHunk {
        header: "@@ -1,3 +1,3 @@".into(),
        lines: vec![
            line(LineOrigin::Context, Some(1), Some(1)),
            line(LineOrigin::Deletion, Some(2), None),
            line(LineOrigin::Addition, None, Some(2)),
            line(LineOrigin::Context, Some(3), Some(3)),
        ],
        old_start: 1,
        old_count: 3,
        new_start: 1,
        new_count: 3,
    }];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    app.diff_files.push(DiffFile {
        old_path: Some("src/m.rs".into()),
        new_path: Some("src/m.rs".into()),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    });
    let mut right = thread("T-right", "src/m.rs", None, "");
    right.comments = vec![comment("T-right-root", "coderabbitai[bot]", BOT_BODY)];
    let mut left = thread("T-left", "src/m.rs", None, "");
    left.side = RemoteCommentSide::Left;
    left.comments = vec![comment("T-left-root", "coderabbitai[bot]", BOT_BODY)];
    app.forge_review_threads = vec![right, left];
    app.apply_comment_authors_config(bot_rules());
    app.rebuild_annotations();
    screen(&mut app);
    assert!(!thread_rows(&app, "T-right").is_empty());

    let row_of_line = |app: &App, old: Option<u32>, new: Option<u32>| {
        app.line_annotations
            .iter()
            .position(|annotation| {
                matches!(annotation, AnnotatedLine::DiffLine { old_lineno, new_lineno, .. }
                    if *old_lineno == old && *new_lineno == new)
            })
            .expect("diff row")
    };
    for row in [
        row_of_line(&app, Some(2), None),
        row_of_line(&app, None, Some(2)),
    ] {
        app.diff_state.cursor_line = row;

        assert_eq!(app.remote_comment_content_at_cursor(), None);
        press(&mut app, "za");

        assert_eq!(message(&app), Some("No remote comment at cursor"));
        assert_eq!(app.diff_state.cursor_line, row);
    }
}

#[test]
fn should_fold_a_bot_thread_from_a_diff_line_that_also_anchors_a_human_thread() {
    let mut app = bot_app();
    let human = thread("T-h2", A, Some(1), "human on line 1");
    let mut bot = thread("T-b2", A, Some(1), "");
    bot.comments = vec![comment(
        "T-b2-root",
        "coderabbitai[bot]",
        &BOT_BODY.replace("SECRET-PROMPT-TEXT", "B2-PROMPT"),
    )];
    app.forge_review_threads.push(human);
    app.forge_review_threads.push(bot);
    app.rebuild_annotations();
    assert!(!screen(&mut app).contains("B2-PROMPT"));
    app.diff_state.cursor_line = diff_row(&app, A, 1);

    // Y still copies the line's first thread.
    assert_eq!(
        app.remote_comment_content_at_cursor().as_deref(),
        Some("human on line 1")
    );

    press(&mut app, "za");

    assert_eq!(message(&app), Some("Unfolded comment"));
    assert!(screen(&mut app).contains("B2-PROMPT"));
    assert_eq!(
        app.line_annotations[app.diff_state.cursor_line],
        AnnotatedLine::RemoteThreadLine {
            thread_idx: thread_idx(&app, "T-b2"),
            comment_idx: 0
        }
    );
}

#[test]
fn reanchor_should_keep_a_spacing_cursor_in_its_file_when_a_file_above_folds() {
    use crate::app::comment_display::reanchor;
    let line = |file_idx: usize| AnnotatedLine::DiffLine {
        file_idx,
        hunk_idx: 0,
        line_idx: 0,
        old_lineno: None,
        new_lineno: Some(1),
    };
    let old = vec![
        AnnotatedLine::FileHeader { file_idx: 0 },
        line(0),
        AnnotatedLine::Spacing,
        AnnotatedLine::FileHeader { file_idx: 1 },
        line(1),
        AnnotatedLine::Spacing, // cursor: file 1's closing row
        AnnotatedLine::FileHeader { file_idx: 2 },
        line(2),
        AnnotatedLine::Spacing,
    ];
    // File 0 folds to its header, which has no Spacing.
    let new = vec![
        AnnotatedLine::FileHeader { file_idx: 0 },
        AnnotatedLine::FileHeader { file_idx: 1 },
        line(1),
        AnnotatedLine::Spacing,
        AnnotatedLine::FileHeader { file_idx: 2 },
        line(2),
        AnnotatedLine::Spacing,
    ];

    assert_eq!(reanchor(&old, 5, &new), Some(3));
}
