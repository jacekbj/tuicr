//! Seen and new local comments: a comment someone else wrote into the
//! session (an agent through `tuicr review add`) is new until the reviewer
//! marks it seen. Covers what counts as new, `s`, `u` / `U`, `:seen all`,
//! the `new` tags and the summary's New scope.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use super::summary_all_scope_tests::{A, B, draw_summary, open_summary, pr_app, target_labels};
use crate::app::{AnnotatedLine, App, FocusedPanel, SummaryScope};
use crate::handler::handle_key;
use crate::model::comment::CommentLifecycleState;
use crate::model::{Comment, CommentType, LineSide, thread};

const AGENT: &str = "Claude";

fn note(content: &str, author: &str) -> Comment {
    Comment::new(
        content.into(),
        CommentType::from_id("note"),
        Some(LineSide::New),
    )
    .with_author(author)
}

fn add_line_comment(app: &mut App, path: &str, line: u32, comment: Comment) -> String {
    let id = comment.id.clone();
    app.session
        .files
        .get_mut(&PathBuf::from(path))
        .expect("file in session")
        .add_line_comment(line, comment);
    app.rebuild_annotations();
    id
}

/// Agent comments on a.rs lines 1 and 3 and b.rs line 1, and the reviewer's
/// own comment on a.rs line 2. Returns the agent comments' ids in that order.
fn app_with_agent_comments() -> (App, [String; 3]) {
    let mut app = pr_app();
    let username = app.username.clone();
    let first = add_line_comment(&mut app, A, 1, note("agent on a1", AGENT));
    add_line_comment(&mut app, A, 2, note("mine on a2", &username));
    let second = add_line_comment(&mut app, A, 3, note("agent on a3", AGENT));
    let third = add_line_comment(&mut app, B, 1, note("agent on b1", AGENT));
    (app, [first, second, third])
}

fn key(app: &mut App, c: char) {
    handle_key(app, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

/// The id of the local comment under the cursor.
fn comment_at_cursor(app: &App) -> Option<String> {
    let location = app.find_comment_at_cursor()?;
    app.session.comment_at(&location).map(|c| c.id.clone())
}

fn cursor_on_comment(app: &mut App, id: &str) {
    for idx in 0..app.line_annotations.len() {
        app.diff_state.cursor_line = idx;
        if comment_at_cursor(app).as_deref() == Some(id) {
            return;
        }
    }
    panic!("comment {id} has no rows");
}

fn cursor_on_first_diff_line(app: &mut App) {
    app.diff_state.cursor_line = app
        .line_annotations
        .iter()
        .position(|annotation| matches!(annotation, AnnotatedLine::DiffLine { .. }))
        .expect("a diff line");
}

fn message(app: &App) -> String {
    app.message
        .as_ref()
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn screen(app: &mut App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(140, 60)).expect("terminal");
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

#[test]
fn should_count_only_comments_by_another_author_as_new() {
    let (app, _) = app_with_agent_comments();

    assert_eq!(app.new_local_comment_count(), 3);
    assert_eq!(app.new_comment_count(), 3);
}

#[test]
fn should_not_count_an_agent_comment_already_submitted_as_new() {
    let mut app = pr_app();
    let mut submitted = note("agent, submitted", AGENT);
    submitted.lifecycle_state = CommentLifecycleState::Submitted;
    add_line_comment(&mut app, A, 1, submitted);

    assert_eq!(app.new_comment_count(), 0);
}

#[test]
fn should_mark_the_agent_comment_at_the_cursor_seen_and_new_again_with_s() {
    let (mut app, [first, ..]) = app_with_agent_comments();
    cursor_on_comment(&mut app, &first);

    key(&mut app, 's');

    assert_eq!(app.new_comment_count(), 2);
    assert_eq!(message(&app), "Marked seen");
    assert!(app.dirty, "a seen mark is a change to save");
    assert!(app.session.seen_remote_comments.contains_key(&first));

    key(&mut app, 's');

    assert_eq!(app.new_comment_count(), 3);
    assert_eq!(message(&app), "Marked new");
    assert!(app.session.seen_remote_comments.is_empty());
}

#[test]
fn should_leave_the_reviewers_own_comment_unmarked() {
    let mut app = pr_app();
    let username = app.username.clone();
    let mine = add_line_comment(&mut app, A, 1, note("mine", &username));
    cursor_on_comment(&mut app, &mine);

    key(&mut app, 's');

    assert!(app.session.seen_remote_comments.is_empty());
    assert_eq!(message(&app), "Your own comments never count as new");
}

#[test]
fn should_flag_only_the_reply_when_an_agent_answers_a_seen_thread() {
    let mut app = pr_app();
    let username = app.username.clone();
    let ask = add_line_comment(&mut app, A, 1, note("why this?", &username));
    let answer =
        thread::add_reply_to_session(&mut app.session, &ask, "because", CommentType::None, AGENT)
            .expect("first answer");
    app.rebuild_annotations();
    assert_eq!(app.new_comment_count(), 1, "the answer, not the question");

    // `s` on the question marks the whole thread.
    cursor_on_comment(&mut app, &ask);
    key(&mut app, 's');
    assert_eq!(app.new_comment_count(), 0);

    let follow_up = thread::add_reply_to_session(
        &mut app.session,
        &ask,
        "one more thing",
        CommentType::None,
        AGENT,
    )
    .expect("second answer");
    app.rebuild_annotations();

    assert_eq!(app.new_comment_count(), 1);
    let comments = &app.session.files[&PathBuf::from(A)].line_comments[&1];
    let is_new = |id: &str| {
        let comment = comments.iter().find(|c| c.id == id).expect("comment");
        app.local_comment_is_new(comment)
    };
    assert!(!is_new(&answer.id));
    assert!(is_new(&follow_up.id));
}

#[test]
fn should_flag_a_seen_agent_comment_again_when_its_text_changes() {
    let (mut app, [first, ..]) = app_with_agent_comments();
    cursor_on_comment(&mut app, &first);
    key(&mut app, 's');
    assert_eq!(app.new_comment_count(), 2);

    app.session
        .files
        .get_mut(&PathBuf::from(A))
        .expect("a.rs")
        .line_comments
        .get_mut(&1)
        .expect("line 1")[0]
        .content = "agent on a1, reworded".into();

    assert_eq!(app.new_comment_count(), 3);
}

#[test]
fn should_stop_only_on_new_comments_with_u_and_wrap_around() {
    let (mut app, [first, second, third]) = app_with_agent_comments();
    cursor_on_first_diff_line(&mut app);

    key(&mut app, 'u');
    assert_eq!(comment_at_cursor(&app).as_deref(), Some(first.as_str()));
    assert_eq!(message(&app), "New comment 1/3");

    key(&mut app, 'u');
    assert_eq!(
        comment_at_cursor(&app).as_deref(),
        Some(second.as_str()),
        "the reviewer's own comment on line 2 is skipped"
    );

    key(&mut app, 'u');
    assert_eq!(comment_at_cursor(&app).as_deref(), Some(third.as_str()));

    key(&mut app, 'u');
    assert_eq!(comment_at_cursor(&app).as_deref(), Some(first.as_str()));
}

#[test]
fn should_go_back_through_new_comments_with_capital_u() {
    let (mut app, [first, second, third]) = app_with_agent_comments();
    cursor_on_comment(&mut app, &second);

    key(&mut app, 'U');
    assert_eq!(comment_at_cursor(&app).as_deref(), Some(first.as_str()));

    key(&mut app, 'U');
    assert_eq!(comment_at_cursor(&app).as_deref(), Some(third.as_str()));
    assert_eq!(message(&app), "New comment 3/3");
}

#[test]
fn should_skip_a_comment_marked_seen_when_jumping_with_u() {
    let (mut app, [first, second, third]) = app_with_agent_comments();
    cursor_on_comment(&mut app, &second);
    key(&mut app, 's');
    cursor_on_comment(&mut app, &first);

    key(&mut app, 'u');

    assert_eq!(comment_at_cursor(&app).as_deref(), Some(third.as_str()));
    assert_eq!(message(&app), "New comment 2/2");
}

#[test]
fn should_say_so_when_u_finds_no_new_comment() {
    let mut app = pr_app();
    let username = app.username.clone();
    add_line_comment(&mut app, A, 1, note("mine", &username));
    cursor_on_first_diff_line(&mut app);
    let cursor = app.diff_state.cursor_line;

    key(&mut app, 'u');

    assert_eq!(message(&app), "No new comments");
    assert_eq!(app.diff_state.cursor_line, cursor);
}

#[test]
fn should_mark_every_agent_comment_seen_with_seen_all() {
    let (mut app, _) = app_with_agent_comments();

    app.mark_all_remote_seen();

    assert_eq!(app.new_comment_count(), 0);
    assert_eq!(message(&app), "Marked 3 comments seen");
    assert_eq!(
        app.session.seen_remote_comments.len(),
        3,
        "the reviewer's own comment gets no mark"
    );
}

#[test]
fn should_tag_a_new_agent_comment_in_its_box_and_at_the_start_of_its_navigator_row() {
    let (mut app, [first, ..]) = app_with_agent_comments();

    let text = screen(&mut app);
    assert!(text.contains("[NOTE @Claude new] L1"), "{text}");
    assert!(text.contains("N new ● src/a.rs:1"), "{text}");
    assert!(text.contains(" 3 new "), "status bar count: {text}");

    cursor_on_comment(&mut app, &first);
    key(&mut app, 's');

    let text = screen(&mut app);
    assert!(text.contains("[NOTE @Claude] L1"), "{text}");
    assert!(text.contains("N ● src/a.rs:1"), "{text}");
    assert!(text.contains(" 2 new "), "status bar count: {text}");
}

#[test]
fn should_keep_the_box_width_when_tagging_a_comment_new() {
    let (mut app, [first, ..]) = app_with_agent_comments();
    let top_border = |text: &str| {
        text.lines()
            .find(|line| line.contains("@Claude") && line.contains("L1 "))
            .map(|line| line.trim_end().chars().count())
            .expect("the box of the comment on a.rs line 1")
    };
    let tagged = top_border(&screen(&mut app));

    cursor_on_comment(&mut app, &first);
    key(&mut app, 's');

    assert_eq!(top_border(&screen(&mut app)), tagged);
}

#[test]
fn should_toggle_the_selected_navigator_agent_comment_with_s() {
    let (mut app, _) = app_with_agent_comments();
    let items = app.build_comment_navigator_items();
    let selected = items
        .iter()
        .position(|item| item.kind.is_new())
        .expect("a new item");
    app.comment_navigator_state.select(selected);
    app.focused_panel = FocusedPanel::Comments;

    key(&mut app, 's');

    assert!(!app.build_comment_navigator_items()[selected].kind.is_new());
    assert_eq!(app.new_comment_count(), 2);
}

#[test]
fn should_list_new_agent_comments_in_the_new_scope_and_drop_one_marked_seen() {
    let (mut app, _) = app_with_agent_comments();

    open_summary(&mut app, SummaryScope::New);
    assert_eq!(
        target_labels(&app),
        vec![
            format!("local {A}:1"),
            format!("local {A}:3"),
            format!("local {B}:1")
        ],
        "the reviewer's own comment on line 2 is left out"
    );

    key(&mut app, 's');
    draw_summary(&mut app);

    assert_eq!(
        target_labels(&app),
        vec![format!("local {A}:3"), format!("local {B}:1")]
    );
}

#[test]
fn should_say_how_many_agent_comments_are_new_on_a_collapsed_reviewed_file() {
    let (mut app, _) = app_with_agent_comments();
    let a_idx = app
        .diff_files
        .iter()
        .position(|file| file.display_path() == &PathBuf::from(A))
        .expect("a.rs");

    app.toggle_reviewed_for_file_idx(a_idx, false);

    assert_eq!(app.collapsed_file_new_thread_count(a_idx), 2);
}
