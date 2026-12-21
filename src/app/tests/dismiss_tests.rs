//! Dismissing an agent's thread: `x` takes the thread out of the diff, the
//! counts and the submit, `:summary` (All) lists it so `x` can restore it,
//! and the flag survives a reply landing from outside.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::summary_all_scope_tests::{A, B, open_summary, pr_app};
use crate::app::{App, SummaryScope};
use crate::handler::handle_key;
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

fn key(app: &mut App, c: char) {
    handle_key(app, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

fn cursor_on_comment(app: &mut App, id: &str) {
    for idx in 0..app.line_annotations.len() {
        app.diff_state.cursor_line = idx;
        let on_it = app
            .find_comment_at_cursor()
            .and_then(|location| app.session.comment_at(&location).map(|c| c.id == id))
            .unwrap_or(false);
        if on_it {
            return;
        }
    }
    panic!("comment {id} has no rows");
}

fn message(app: &App) -> String {
    app.message
        .as_ref()
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn row_count_of_comments(app: &mut App) -> usize {
    let mut rows = 0;
    for idx in 0..app.line_annotations.len() {
        app.diff_state.cursor_line = idx;
        if app.find_comment_at_cursor().is_some() {
            rows += 1;
        }
    }
    rows
}

/// An agent finding on a.rs line 1 with the reviewer's reply, and another
/// agent finding on b.rs line 1. Returns the first finding's id.
fn app_with_two_findings() -> (App, String) {
    let mut app = pr_app();
    let username = app.username.clone();
    let first = add_line_comment(&mut app, A, 1, note("finding one", AGENT));
    thread::add_reply_to_session(
        &mut app.session,
        &first,
        "not a problem here",
        CommentType::None,
        &username,
    )
    .expect("reply");
    add_line_comment(&mut app, B, 1, note("finding two", AGENT));
    (app, first)
}

#[test]
fn should_dismiss_the_whole_thread_with_x_and_hide_it() {
    let (mut app, first) = app_with_two_findings();
    let before = row_count_of_comments(&mut app);
    assert_eq!(app.new_comment_count(), 2);
    cursor_on_comment(&mut app, &first);

    key(&mut app, 'x');

    assert!(app.dirty);
    assert_eq!(app.dismissed_thread_count(), 1);
    let comments = &app.session.files[&PathBuf::from(A)].line_comments[&1];
    assert!(comments.iter().all(|c| c.dismissed), "reply flagged too");
    assert!(
        row_count_of_comments(&mut app) < before,
        "the thread left the diff"
    );
    assert_eq!(app.new_comment_count(), 1, "only the other finding is new");
}

#[test]
fn should_refuse_to_dismiss_the_reviewers_own_comment() {
    let mut app = pr_app();
    let username = app.username.clone();
    let mine = add_line_comment(&mut app, A, 1, note("mine", &username));
    cursor_on_comment(&mut app, &mine);

    key(&mut app, 'x');

    assert_eq!(app.dismissed_thread_count(), 0);
    assert!(message(&app).contains("dd deletes your own comments"));
}

#[test]
fn should_keep_a_dismissed_thread_out_of_the_submit_and_the_export() {
    let (mut app, first) = app_with_two_findings();
    cursor_on_comment(&mut app, &first);
    key(&mut app, 'x');

    let comments = &app.session.files[&PathBuf::from(A)].line_comments[&1];
    assert!(!thread::is_shared(&comments[0]));
    let other = &app.session.files[&PathBuf::from(B)].line_comments[&1][0];
    assert!(thread::is_shared(other));
}

#[test]
fn should_list_a_dismissed_thread_only_in_the_all_scope_and_restore_it_with_x() {
    let (mut app, first) = app_with_two_findings();
    cursor_on_comment(&mut app, &first);
    key(&mut app, 'x');

    open_summary(&mut app, SummaryScope::Pending);
    assert_eq!(
        app.summary_state.seen_targets.len(),
        1,
        "pending lists only the live finding"
    );

    open_summary(&mut app, SummaryScope::All);
    assert_eq!(app.summary_state.seen_targets.len(), 3);
    assert!(
        app.summary_state.targets[0].is_none(),
        "a dismissed entry has nowhere to jump to"
    );
    app.summary_state.selected_comment = 0;

    key(&mut app, 'x');

    assert_eq!(app.dismissed_thread_count(), 0);
    assert_eq!(message(&app), "Restored the thread");
    assert!(
        app.session.files[&PathBuf::from(A)].line_comments[&1]
            .iter()
            .all(|c| !c.dismissed)
    );
    assert_eq!(app.new_comment_count(), 2);
}

#[test]
fn should_not_count_a_dismissed_thread_as_new_or_waiting_for_an_answer() {
    let mut app = pr_app();
    let username = app.username.clone();
    let ask = Comment::new(
        "why?".into(),
        CommentType::from_id(thread::ASK_TYPE_ID),
        Some(LineSide::New),
    )
    .with_author(&username);
    let id = add_line_comment(&mut app, A, 1, ask);
    let ask_type = CommentType::from_id(thread::ASK_TYPE_ID);
    assert_eq!(
        thread::threads_waiting_for(&app.session, &ask_type, AGENT).len(),
        1
    );

    thread::set_thread_dismissed(&mut app.session, &id, true);

    assert!(thread::threads_waiting_for(&app.session, &ask_type, AGENT).is_empty());
}

#[test]
fn should_flag_a_reply_added_to_a_dismissed_thread() {
    let (mut app, first) = app_with_two_findings();
    thread::set_thread_dismissed(&mut app.session, &first, true);

    let reply = thread::add_reply_to_session(
        &mut app.session,
        &first,
        "more detail",
        CommentType::None,
        AGENT,
    )
    .expect("reply");

    assert!(reply.dismissed);
}

#[test]
fn should_flag_a_reply_that_arrives_in_a_dismissed_thread_from_another_process() {
    let (mut app, first) = app_with_two_findings();
    thread::set_thread_dismissed(&mut app.session, &first, true);
    // An agent's reply written by `review add` before it saw the dismissal.
    let late = {
        let mut reply = note("late reply", AGENT);
        reply.reply_to = Some(first.clone());
        reply
    };
    let comments = app
        .session
        .files
        .get_mut(&PathBuf::from(A))
        .expect("a.rs")
        .line_comments
        .get_mut(&1)
        .expect("line 1");
    thread::insert_reply(comments, late);

    assert_eq!(thread::align_dismissed_replies(&mut app.session), 1);
    assert!(
        app.session.files[&PathBuf::from(A)].line_comments[&1]
            .iter()
            .all(|c| c.dismissed)
    );
}

#[test]
fn should_unflag_a_dismissed_reply_that_arrives_in_a_restored_thread() {
    let (mut app, first) = app_with_two_findings();
    let comments = app
        .session
        .files
        .get_mut(&PathBuf::from(A))
        .expect("a.rs")
        .line_comments
        .get_mut(&1)
        .expect("line 1");
    let mut late = note("late reply", AGENT);
    late.reply_to = Some(first);
    late.dismissed = true;
    thread::insert_reply(comments, late);

    assert_eq!(thread::align_dismissed_replies(&mut app.session), 1);
    assert!(
        app.session.files[&PathBuf::from(A)].line_comments[&1]
            .iter()
            .all(|c| !c.dismissed)
    );
}

#[test]
fn should_serialize_the_flag_only_when_set() {
    let mut comment = note("body", AGENT);
    let json = serde_json::to_string(&comment).expect("json");
    assert!(!json.contains("dismissed"));

    comment.dismissed = true;
    let json = serde_json::to_string(&comment).expect("json");
    assert!(json.contains("\"dismissed\":true"));
    let back: Comment = serde_json::from_str(&json).expect("back");
    assert!(back.dismissed);
}

#[test]
fn should_keep_dismissed_comments_when_clearing_a_comment_type() {
    let (mut app, first) = app_with_two_findings();
    thread::set_thread_dismissed(&mut app.session, &first, true);

    let removed = thread::clear_comment_types(&mut app.session, &[CommentType::from_id("note")]);

    assert_eq!(removed, 1, "only the live finding went");
    assert!(
        app.session.files[&PathBuf::from(A)]
            .line_comments
            .contains_key(&1)
    );
}
