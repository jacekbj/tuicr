//! The summary's All scope: every comment of a review, local and remote, in
//! diff order, and the Enter jump that reveals what filters, reviewed marks
//! or `:comments` keep out of the diff.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use crate::app::{
    AnnotatedLine, App, DiffSource, DiffViewMode, FileTreePrompt, InputMode, PullRequestDiffSource,
    SummaryCommentTarget, SummaryScope,
};
use crate::forge::remote_comments::{
    PrCommentsVisibility, RemoteCommentSide, RemoteReviewComment, RemoteReviewState,
    RemoteReviewSummary, RemoteReviewThread,
};
use crate::forge::traits::{
    ForgeRepository, PrSessionKey, PullRequestDetails, PullRequestInfo, PullRequestIssueComment,
};
use crate::handler::{handle_key, handle_summary_action};
use crate::input::Action;
use crate::model::comment::CommentLifecycleState;
use crate::model::{
    Comment, CommentType, DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin, LineSide,
    ReviewSession, SessionDiffSource,
};
use crate::theme::Theme;
use crate::vcs::traits::VcsType;
use crate::vcs::{PrNoopVcs, VcsInfo};

pub(super) const A: &str = "src/a.rs";
pub(super) const B: &str = "src/b.rs";

pub(super) fn added_file(path: &str, lines: u32) -> DiffFile {
    let hunk_lines = (1..=lines)
        .map(|lineno| DiffLine {
            origin: LineOrigin::Addition,
            content: format!("{path} line {lineno}"),
            old_lineno: None,
            new_lineno: Some(lineno),
            raw_content: None,
            highlighted_spans: None,
            stage: None,
        })
        .collect();
    let hunks = vec![DiffHunk {
        header: format!("@@ -0,0 +1,{lines} @@"),
        lines: hunk_lines,
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: lines,
    }];
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: None,
        new_path: Some(path.into()),
        status: FileStatus::Added,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

pub(super) fn thread(id: &str, path: &str, line: Option<u32>, body: &str) -> RemoteReviewThread {
    RemoteReviewThread {
        id: id.into(),
        path: path.into(),
        line,
        side: RemoteCommentSide::Right,
        is_resolved: false,
        is_outdated: false,
        comments: vec![RemoteReviewComment {
            id: format!("{id}-root"),
            author: Some("bob".into()),
            body: body.into(),
            url: format!("https://example.com/{id}"),
            ..Default::default()
        }],
    }
}

fn note(content: &str) -> Comment {
    Comment::new(
        content.into(),
        CommentType::from_id("note"),
        Some(LineSide::New),
    )
}

pub(super) fn pr_info(issue_comments: Vec<PullRequestIssueComment>) -> PullRequestInfo {
    PullRequestInfo {
        details: PullRequestDetails {
            repository: ForgeRepository::github("github.com", "owner", "repo"),
            number: 7,
            title: "Overview".into(),
            url: "https://github.com/owner/repo/pull/7".into(),
            state: "OPEN".into(),
            is_draft: false,
            author: Some("alice".into()),
            head_ref_name: "feature".into(),
            base_ref_name: "main".into(),
            head_sha: "abc1234567890".into(),
            base_sha: "def0987654321".into(),
            body: String::new(),
            updated_at: None,
            closed: false,
            merged_at: None,
            diff_start_sha: None,
        },
        review_decision: None,
        mergeable: None,
        merge_state: None,
        requested_reviewers: Vec::new(),
        latest_reviews: Vec::new(),
        checks: Vec::new(),
        issue_comments,
    }
}

/// A PR review of two added files (`src/a.rs` with 4 lines, `src/b.rs` with
/// 2) and no comments yet.
pub(super) fn pr_app() -> App {
    let pr = PullRequestDiffSource {
        key: PrSessionKey::new(
            ForgeRepository::github("github.com", "owner", "repo"),
            7,
            "abc1234567890",
        ),
        base_sha: "def0987654321".into(),
        title: "Overview".into(),
        url: "https://github.com/owner/repo/pull/7".into(),
        head_ref_name: "feature".into(),
        base_ref_name: "main".into(),
        state: "OPEN".into(),
        closed: false,
        merged: false,
    };
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("forge:github.com/owner/repo"),
        head_commit: pr.key.head_sha.clone(),
        branch_name: Some(pr.head_ref_name.clone()),
        vcs_type: VcsType::File,
    };
    let mut session = ReviewSession::new(
        vcs_info.root_path.clone(),
        pr.key.head_sha.clone(),
        Some(pr.head_ref_name.clone()),
        SessionDiffSource::PullRequest,
    );
    session.pr_session_key = Some(pr.key.clone());
    let mut app = App::build(
        Box::new(PrNoopVcs::new(vcs_info.clone())),
        vcs_info,
        Theme::dark(),
        None,
        false,
        vec![added_file(A, 4), added_file(B, 2)],
        session,
        DiffSource::PullRequest(Box::new(pr)),
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build pr app");
    app.pr_info = Some(pr_info(Vec::new()));
    app.rebuild_annotations();
    app
}

/// Every kind of entry, in an order unlike the diff's, so the test proves
/// the summary sorts them.
pub(super) fn pr_app_with_every_comment() -> App {
    let mut app = pr_app();
    let mut resolved = thread("T-resolved", B, Some(1), "resolved thread");
    resolved.is_resolved = true;
    let mut outdated = thread("T-outdated", A, Some(3), "outdated thread");
    outdated.is_outdated = true;
    app.forge_review_threads = vec![
        resolved,
        thread("T-open", A, Some(2), "open thread"),
        outdated,
        thread("T-general", "", None, "general thread"),
        thread(
            "T-elsewhere",
            "src/not_in_diff.rs",
            Some(1),
            "elsewhere thread",
        ),
    ];
    app.forge_review_summaries = vec![RemoteReviewSummary {
        id: "R-1".into(),
        author: Some("erin".into()),
        body: "review body".into(),
        state: RemoteReviewState::Approved,
        created_at: None,
        url: "https://example.com/review".into(),
    }];
    app.pr_info = Some(pr_info(vec![PullRequestIssueComment {
        id: None,
        author: Some("dave".into()),
        body: "conversation".into(),
        url: Some("https://example.com/issuecomment-1".into()),
        created_at: None,
    }]));

    app.session
        .review_comments
        .push(note("local review comment"));
    let mut submitted = note("submitted line comment");
    submitted.lifecycle_state = CommentLifecycleState::Submitted;
    let a = app.session.files.get_mut(&PathBuf::from(A)).expect("a.rs");
    a.line_comments.insert(2, vec![note("draft on line 2")]);
    a.line_comments.insert(4, vec![submitted]);
    app.rebuild_annotations();
    app
}

pub(super) fn draw_summary(app: &mut App) {
    let mut terminal = Terminal::new(TestBackend::new(100, 60)).expect("terminal");
    terminal
        .draw(|frame| crate::ui::summary_popup::render_summary(frame, app, frame.area()))
        .expect("draw summary");
}

pub(super) fn open_summary(app: &mut App, scope: SummaryScope) {
    app.summary_state.scope = scope;
    app.enter_summary_mode();
    draw_summary(app);
}

/// A short label per summary entry, from its target (or `-` without one).
pub(super) fn target_labels(app: &App) -> Vec<String> {
    app.summary_state
        .targets
        .iter()
        .map(|target| match target {
            None => "-".to_string(),
            Some(SummaryCommentTarget::Review { .. }) => "review".to_string(),
            Some(SummaryCommentTarget::File { .. }) => "file".to_string(),
            Some(SummaryCommentTarget::Line { path, line, .. }) => {
                format!("local {}:{line}", path.display())
            }
            Some(SummaryCommentTarget::RemoteThread { thread_id }) => thread_id.clone(),
            Some(SummaryCommentTarget::RemoteSummary { summary_id }) => summary_id.clone(),
            Some(SummaryCommentTarget::IssueComment { index, .. }) => format!("issue {index}"),
        })
        .collect()
}

pub(super) fn select_target(app: &mut App, wanted: &str) {
    let idx = target_labels(app)
        .iter()
        .position(|label| label == wanted)
        .unwrap_or_else(|| panic!("no summary entry {wanted}: {:?}", target_labels(app)));
    app.summary_state.selected_comment = idx;
}

fn cursor_annotation(app: &App) -> &AnnotatedLine {
    &app.line_annotations[app.diff_state.cursor_line]
}

pub(super) fn thread_idx(app: &App, id: &str) -> usize {
    app.forge_review_threads
        .iter()
        .position(|thread| thread.id == id)
        .expect("thread")
}

fn thread_has_rows(app: &App, id: &str) -> bool {
    let idx = thread_idx(app, id);
    app.line_annotations.iter().any(
        |annotation| matches!(annotation, AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == idx),
    )
}

#[test]
fn should_list_every_comment_in_diff_order_in_the_all_scope() {
    let mut app = pr_app_with_every_comment();

    open_summary(&mut app, SummaryScope::All);

    assert_eq!(
        target_labels(&app),
        vec![
            "R-1",
            "review",
            "T-general",
            "issue 0",
            // src/a.rs: the draft before the thread on the same line 2
            "local src/a.rs:2",
            "T-open",
            "T-outdated",
            "local src/a.rs:4",
            "T-resolved",
            // a thread on a file the diff lacks is listed, but cannot be jumped to
            "-",
        ]
    );
}

#[test]
fn should_list_only_unsubmitted_local_drafts_in_the_pending_scope() {
    let mut app = pr_app_with_every_comment();

    open_summary(&mut app, SummaryScope::Pending);

    assert_eq!(target_labels(&app), vec!["review", "local src/a.rs:2"]);
    assert!(app.summary_state.comment_ids.iter().all(Option::is_some));
}

#[test]
fn should_refuse_to_delete_remote_and_submitted_entries() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::All);
    let comments = app.session.comment_count();

    for read_only in ["T-open", "R-1", "issue 0", "local src/a.rs:4"] {
        select_target(&mut app, read_only);
        handle_summary_action(&mut app, Action::DeleteComment);
        assert_eq!(
            app.session.comment_count(),
            comments,
            "{read_only} was deleted"
        );
        assert!(
            app.message
                .as_ref()
                .is_some_and(|message| message.content.contains("read-only")),
            "no read-only warning for {read_only}"
        );
    }

    select_target(&mut app, "local src/a.rs:2");
    handle_summary_action(&mut app, Action::DeleteComment);
    assert_eq!(app.session.comment_count(), comments - 1);
}

#[test]
fn should_switch_scope_with_a_and_start_the_selection_over() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::Pending);
    app.summary_state.selected_comment = 1;

    let redraw = handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
    );

    assert!(
        redraw,
        "the new list must be drawn before queued keys read it"
    );
    assert_eq!(app.summary_state.scope, SummaryScope::All);
    assert_eq!(app.summary_state.selected_comment, 0);
    draw_summary(&mut app);
    assert_eq!(target_labels(&app).len(), 10);

    // the scope outlives closing the summary
    app.exit_summary_mode();
    app.enter_summary_mode();
    assert_eq!(app.summary_state.scope, SummaryScope::All);
}

#[test]
fn should_draw_a_resolved_thread_for_the_jump_without_changing_comments_visibility() {
    let mut app = pr_app_with_every_comment();
    assert!(!thread_has_rows(&app, "T-resolved"));
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "T-resolved");

    handle_summary_action(&mut app, Action::SubmitInput);

    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        app.session.remote_comments_visibility,
        PrCommentsVisibility::Unresolved
    );
    let resolved = thread_idx(&app, "T-resolved");
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == resolved
    ));
    // drawn muted, like any resolved thread
    assert_eq!(
        app.remote_thread_render_decision(&app.forge_review_threads[resolved]),
        Some(true)
    );
    assert!(
        !thread_has_rows(&app, "T-outdated"),
        "only the target is drawn"
    );

    // restating `:comments` drops the reveal
    assert!(!app.set_remote_comments_visibility(PrCommentsVisibility::Unresolved));
    assert!(app.revealed_remote_thread.is_none());
    assert!(!thread_has_rows(&app, "T-resolved"));
}

#[test]
fn should_keep_row_counts_in_step_with_the_rows_of_a_revealed_thread() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        for target in ["T-resolved", "T-outdated", "T-general"] {
            let mut app = pr_app_with_every_comment();
            app.diff_view_mode = mode;
            app.set_remote_comments_visibility(PrCommentsVisibility::Hide);
            app.toggle_reviewed_for_file_idx(1, false);
            app.set_show_reviewed(false);
            open_summary(&mut app, SummaryScope::All);
            select_target(&mut app, target);

            handle_summary_action(&mut app, Action::SubmitInput);

            assert_eq!(app.input_mode, InputMode::Normal, "{target} in {mode:?}");
            assert_eq!(
                app.total_lines(),
                app.line_annotations.len(),
                "height parity after jumping to {target} in {mode:?}"
            );
        }
    }
}

#[test]
fn should_draw_an_outdated_thread_for_the_jump_at_full_weight() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "T-outdated");

    handle_summary_action(&mut app, Action::SubmitInput);

    let outdated = thread_idx(&app, "T-outdated");
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == outdated
    ));
    assert_eq!(
        app.remote_thread_render_decision(&app.forge_review_threads[outdated]),
        Some(false)
    );
}

#[test]
fn should_draw_a_thread_for_the_jump_even_under_comments_hide() {
    let mut app = pr_app_with_every_comment();
    app.set_remote_comments_visibility(PrCommentsVisibility::Hide);
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "T-general");

    handle_summary_action(&mut app, Action::SubmitInput);

    let general = thread_idx(&app, "T-general");
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == general
    ));
    assert!(app.show_review_comments_header());
    assert!(!thread_has_rows(&app, "T-open"));
}

#[test]
fn should_jump_to_review_summaries_and_conversation_comments() {
    let mut app = pr_app_with_every_comment();
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "R-1");
    handle_summary_action(&mut app, Action::SubmitInput);
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::RemoteReviewSummaryLine { summary_idx: 0 }
    ));

    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "issue 0");
    handle_summary_action(&mut app, Action::SubmitInput);
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::IssueComment { comment_idx: 0 }
    ));
}

#[test]
fn should_reveal_a_file_hidden_by_noreviewed_for_the_jump() {
    let mut app = pr_app_with_every_comment();
    app.toggle_reviewed_for_file_idx(1, false); // src/b.rs, which holds the resolved thread
    app.set_show_reviewed(false);
    assert!(!app.file_idx_passes_filter(1));
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "T-resolved");

    handle_summary_action(&mut app, Action::SubmitInput);

    let resolved = thread_idx(&app, "T-resolved");
    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::RemoteThreadLine { thread_idx, .. } if *thread_idx == resolved
    ));
    assert!(app.file_idx_passes_filter(1));
    assert!(!app.show_reviewed());
    assert!(app.session.is_file_scope_reviewed(&PathBuf::from(B)));

    // the next jump replaces the reveal, and the file is hidden again
    open_summary(&mut app, SummaryScope::All);
    select_target(&mut app, "T-open");
    handle_summary_action(&mut app, Action::SubmitInput);
    assert!(!app.file_idx_passes_filter(1));
}

#[test]
fn should_reveal_a_file_hidden_by_an_exclude_pattern_for_the_jump() {
    let mut app = pr_app_with_every_comment();
    app.begin_file_tree_prompt(FileTreePrompt::Exclude);
    for ch in "a\\.rs".chars() {
        app.file_tree_prompt_insert_char(ch);
    }
    app.commit_file_tree_prompt();
    assert!(!app.file_idx_passes_filter(0));
    open_summary(&mut app, SummaryScope::Pending);
    select_target(&mut app, "local src/a.rs:2");

    handle_summary_action(&mut app, Action::SubmitInput);

    assert!(matches!(
        cursor_annotation(&app),
        AnnotatedLine::LineComment { line: 2, .. }
    ));
    assert!(app.file_filter_active(), "the jump cleared the pattern");
}

#[test]
fn should_keep_the_view_when_a_thread_cannot_be_drawn() {
    let mut app = pr_app_with_every_comment();
    app.revealed_remote_thread = Some("T-resolved".into());
    app.rebuild_annotations();
    let cursor = app.diff_state.cursor_line;
    app.enter_summary_mode();

    let jumped = app.jump_to_summary_comment(SummaryCommentTarget::RemoteThread {
        thread_id: "T-elsewhere".into(),
    });

    assert!(!jumped);
    assert_eq!(app.input_mode, InputMode::Summary);
    assert_eq!(app.diff_state.cursor_line, cursor);
    assert_eq!(app.revealed_remote_thread.as_deref(), Some("T-resolved"));

    assert!(
        !app.jump_to_summary_comment(SummaryCommentTarget::RemoteThread {
            thread_id: "gone".into(),
        })
    );
    assert_eq!(app.revealed_remote_thread.as_deref(), Some("T-resolved"));
}
