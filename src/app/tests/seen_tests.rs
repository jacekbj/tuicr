//! Seen and new remote PR comments: what counts as new, the `s` toggle,
//! `:seen all`, the summary's New scope, and how marks persist.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use super::summary_all_scope_tests::{
    A, draw_summary, open_summary, pr_app, pr_app_with_every_comment, select_target, target_labels,
    thread, thread_idx,
};
use crate::app::{AnnotatedLine, App, FocusedPanel, InputMode, SeenTarget, SummaryScope};
use crate::forge::remote_comments::{RemoteReviewComment, body_fingerprint};
use crate::handler::handle_key;
use crate::model::{ReviewSession, SessionDiffSource};

/// Thread comments (5), the review summary and the conversation comment.
const EVERY_REMOTE_COMMENT: usize = 7;

fn key(app: &mut App, c: char) {
    handle_key(app, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

fn cursor_on_thread(app: &mut App, id: &str) {
    let idx = thread_idx(app, id);
    app.diff_state.cursor_line = app
        .line_annotations
        .iter()
        .position(|annotation| {
            matches!(annotation, AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == idx)
        })
        .unwrap_or_else(|| panic!("thread {id} has no rows"));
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

fn reply(id: &str, author: &str, body: &str) -> RemoteReviewComment {
    RemoteReviewComment {
        id: id.into(),
        author: Some(author.into()),
        body: body.into(),
        ..Default::default()
    }
}

#[test]
fn should_count_every_remote_comment_as_new_on_first_open() {
    let app = pr_app_with_every_comment();

    assert_eq!(app.new_remote_comment_count(), EVERY_REMOTE_COMMENT);
}

#[test]
fn should_never_count_the_viewers_own_comments_as_new() {
    let mut app = pr_app_with_every_comment();
    // Every fixture thread is bob's; the login compares case-insensitively.
    app.pr_viewer_login = Some("Bob".into());

    assert_eq!(app.new_remote_comment_count(), 2);
}

#[test]
fn should_say_so_when_marking_the_viewers_own_thread_new() {
    let mut app = pr_app_with_every_comment();
    app.pr_viewer_login = Some("bob".into());

    app.toggle_seen(SeenTarget::Thread(thread_idx(&app, "T-open")));

    assert_eq!(
        app.message.as_ref().map(|m| m.content.as_str()),
        Some("Your own comments and hidden authors never count as new")
    );
}

#[test]
fn should_toggle_the_thread_at_the_cursor_with_s() {
    let mut app = pr_app_with_every_comment();
    cursor_on_thread(&mut app, "T-open");

    key(&mut app, 's');

    let open = &app.forge_review_threads[thread_idx(&app, "T-open")];
    assert!(!app.remote_thread_is_new(open));
    assert_eq!(app.new_remote_comment_count(), EVERY_REMOTE_COMMENT - 1);
    assert!(app.dirty, "a seen mark is a change to save");
    assert_eq!(
        app.session.seen_remote_comments.get("T-open-root"),
        Some(&body_fingerprint("open thread"))
    );

    // Pressing it again flags the thread as new again.
    key(&mut app, 's');
    assert_eq!(app.new_remote_comment_count(), EVERY_REMOTE_COMMENT);
}

#[test]
fn should_warn_when_the_cursor_is_not_on_a_remote_comment() {
    let mut app = pr_app_with_every_comment();
    app.diff_state.cursor_line = app
        .line_annotations
        .iter()
        .position(|annotation| matches!(annotation, AnnotatedLine::DiffLine { .. }))
        .expect("a diff line");

    key(&mut app, 's');

    assert!(app.session.seen_remote_comments.is_empty());
    assert!(
        app.message
            .as_ref()
            .is_some_and(|m| m.content.contains("remote comment"))
    );
}

#[test]
fn should_flag_a_seen_comment_again_when_its_body_is_edited() {
    let mut app = pr_app_with_every_comment();
    app.toggle_seen(SeenTarget::Summary(0));
    assert!(!app.remote_summary_is_new(&app.forge_review_summaries[0]));

    app.forge_review_summaries[0].body = "review body, edited".into();

    assert!(app.remote_summary_is_new(&app.forge_review_summaries[0]));
}

#[test]
fn should_flag_a_seen_thread_again_when_a_reply_arrives() {
    let mut app = pr_app_with_every_comment();
    let idx = thread_idx(&app, "T-open");
    app.toggle_seen(SeenTarget::Thread(idx));

    app.forge_review_threads[idx]
        .comments
        .push(reply("T-open-reply", "carol", "a reply"));

    let open = &app.forge_review_threads[idx];
    assert!(app.remote_thread_is_new(open));
    assert!(!app.remote_comment_is_new(&open.comments[0]));
    assert!(app.remote_comment_is_new(&open.comments[1]));
}

#[test]
fn should_key_a_conversation_comment_without_an_id_by_its_url() {
    let mut app = pr_app_with_every_comment();

    app.toggle_seen(SeenTarget::IssueComment(0));

    assert!(
        app.session
            .seen_remote_comments
            .contains_key("https://example.com/issuecomment-1")
    );
    let comment = &app.pr_info.as_ref().unwrap().issue_comments[0];
    assert!(!app.issue_comment_is_new(comment));
}

#[test]
fn should_mark_every_remote_comment_seen_with_seen_all() {
    let mut app = pr_app_with_every_comment();

    app.mark_all_remote_seen();

    assert_eq!(app.new_remote_comment_count(), 0);
    assert_eq!(
        app.message.as_ref().map(|m| m.content.as_str()),
        Some("Marked 7 comments seen")
    );
    app.mark_all_remote_seen();
    assert_eq!(
        app.message.as_ref().map(|m| m.content.as_str()),
        Some("No new comments")
    );
}

#[test]
fn should_tag_new_comments_in_the_diff_and_drop_the_tag_once_seen() {
    let mut app = pr_app_with_every_comment();

    let before = screen(&mut app);
    assert!(before.contains("[github @bob new]"), "{before}");
    assert!(before.contains(" 7 new "), "status bar count:\n{before}");

    app.mark_all_remote_seen();
    app.message = None;
    let after = screen(&mut app);
    assert!(after.contains("[github @bob]"), "{after}");
    assert!(!after.contains(" new]"), "{after}");
    assert!(!after.contains(" 7 new "), "{after}");
}

#[test]
fn should_tag_new_replies_on_their_own_header() {
    let mut app = pr_app_with_every_comment();
    let idx = thread_idx(&app, "T-open");
    app.toggle_seen(SeenTarget::Thread(idx));
    app.forge_review_threads[idx]
        .comments
        .push(reply("T-open-reply", "carol", "a reply"));
    app.rebuild_annotations();

    let text = screen(&mut app);

    assert!(text.contains("↳ @carol new"), "{text}");
    assert!(
        text.contains("[github @bob]"),
        "seen root stays untagged:\n{text}"
    );
}

#[test]
fn should_say_how_many_threads_are_new_on_a_collapsed_reviewed_file() {
    let mut app = pr_app_with_every_comment();
    let a_idx = app
        .diff_files
        .iter()
        .position(|file| file.display_path() == &PathBuf::from(A))
        .expect("a.rs");
    app.toggle_reviewed_for_file_idx(a_idx, false);

    // a.rs: a draft, a submitted comment and the open thread; the outdated
    // thread is hidden by the default `:comments unresolved`.
    assert_eq!(app.collapsed_file_new_thread_count(a_idx), 1);
    let text = screen(&mut app);
    assert!(text.contains("· 3 comments (1 new)"), "{text}");
}

#[test]
fn should_list_only_new_remote_comments_in_the_new_scope() {
    let mut app = pr_app_with_every_comment();
    app.toggle_seen(SeenTarget::Thread(thread_idx(&app, "T-open")));

    open_summary(&mut app, SummaryScope::New);

    assert_eq!(
        target_labels(&app),
        vec![
            "R-1",
            "T-general",
            "issue 0",
            "T-outdated",
            "T-resolved",
            "-"
        ],
        "remote entries only, seen ones left out, in All's order"
    );
}

#[test]
fn should_drop_an_entry_from_the_new_scope_once_marked_seen() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::New);
    select_target(&mut app, "T-general");

    let redraw = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    );

    assert!(redraw, "the shorter list must be drawn before queued keys");
    draw_summary(&mut app);
    assert!(!target_labels(&app).contains(&"T-general".to_string()));
}

#[test]
fn should_refuse_to_mark_a_local_comment_seen_in_the_summary() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "review");

    key(&mut app, 's');

    assert!(app.session.seen_remote_comments.is_empty());
}

#[test]
fn should_cycle_the_summary_through_pending_all_and_new_in_pr_mode() {
    let mut app = pr_app();
    app.enter_summary_mode();
    assert_eq!(app.summary_state.scope, SummaryScope::Pending);

    for expected in [SummaryScope::All, SummaryScope::New, SummaryScope::Pending] {
        key(&mut app, 'a');
        assert_eq!(app.summary_state.scope, expected);
    }
}

#[test]
fn should_toggle_the_selected_navigator_thread_with_s() {
    let mut app = pr_app_with_every_comment();
    let items = app.build_comment_navigator_items();
    let selected = items
        .iter()
        .position(|item| {
            matches!(
                item.kind,
                crate::app::CommentNavigatorKind::Remote { new: true, .. }
            )
        })
        .expect("a new remote item");
    app.comment_navigator_state.select(selected);
    app.focused_panel = FocusedPanel::Comments;
    app.input_mode = InputMode::Normal;

    key(&mut app, 's');

    let items = app.build_comment_navigator_items();
    assert!(matches!(
        items[selected].kind,
        crate::app::CommentNavigatorKind::Remote { new: false, .. }
    ));
}

#[test]
fn should_carry_seen_marks_to_a_new_head() {
    let mut previous = pr_app().session.clone();
    previous
        .seen_remote_comments
        .insert("PRRC_1".into(), body_fingerprint("body"));
    let next = ReviewSession::new(
        previous.repo_path.clone(),
        "fedcba9876543210".to_string(),
        previous.branch_name.clone(),
        SessionDiffSource::PullRequest,
    );

    let carried = App::reviewed_state_carried_forward(&previous, next, &[], &[]);

    assert_eq!(carried.seen_remote_comments, previous.seen_remote_comments);
}

#[test]
fn should_merge_seen_marks_made_by_another_tuicr() {
    let mut base = pr_app().session.clone();
    base.seen_remote_comments.insert("kept".into(), "f1".into());
    base.seen_remote_comments
        .insert("unmarked-there".into(), "f2".into());
    let mut current = base.clone();
    current
        .seen_remote_comments
        .insert("mine".into(), "f3".into());
    let mut latest = base.clone();
    latest.seen_remote_comments.remove("unmarked-there");
    latest
        .seen_remote_comments
        .insert("theirs".into(), "f4".into());

    let changed = App::merge_external_session_changes(&mut current, &base, &latest);

    assert_eq!(changed, 2);
    let ids: Vec<_> = current.seen_remote_comments.keys().cloned().collect();
    assert_eq!(ids, vec!["kept", "mine", "theirs"]);
}

#[test]
fn should_keep_a_session_that_has_only_seen_marks() {
    let mut session = pr_app().session.clone();
    assert!(!session.has_reviewed_state());

    session
        .seen_remote_comments
        .insert("PRRC_1".into(), body_fingerprint("body"));

    assert!(session.has_reviewed_state());
}

#[test]
fn should_read_sessions_saved_before_seen_marks_existed() {
    let session = pr_app().session.clone();
    let json = serde_json::to_string(&session).expect("serialize");
    assert!(
        !json.contains("seen_remote_comments"),
        "an empty map is left out of the file"
    );

    let restored: ReviewSession = serde_json::from_str(&json).expect("deserialize");

    assert!(restored.seen_remote_comments.is_empty());
}

#[test]
fn should_not_tag_comments_in_a_thread_built_without_ids() {
    let mut app = pr_app();
    let mut anonymous = thread("T-x", A, Some(1), "body");
    anonymous.comments[0].id.clear();
    app.forge_review_threads = vec![anonymous];

    assert_eq!(app.new_remote_comment_count(), 0);
}
