//! Hunk marks (`R`): a file reads reviewed once every hunk is marked, and `[` / `]`
//! step only through the hunks still to review.

use crate::app::*;
use crate::model::{DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin};
use crate::vcs::traits::{VcsBackend, VcsInfo, VcsType};
use std::path::PathBuf;

struct StubVcs(VcsInfo);
impl VcsBackend for StubVcs {
    fn info(&self) -> &VcsInfo {
        &self.0
    }
    fn get_working_tree_diff(
        &self,
        _hl: &crate::syntax::SyntaxHighlighter,
    ) -> crate::error::Result<Vec<DiffFile>> {
        Ok(Vec::new())
    }
    fn fetch_context_lines(
        &self,
        _path: &std::path::Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
        _start: u32,
        _end: u32,
    ) -> crate::error::Result<Vec<DiffLine>> {
        Ok(Vec::new())
    }
    fn file_line_count(
        &self,
        _path: &std::path::Path,
        _status: FileStatus,
        _ref_commit: Option<&str>,
    ) -> crate::error::Result<u32> {
        Ok(0)
    }
}

fn line(origin: LineOrigin, content: String) -> DiffLine {
    DiffLine {
        origin,
        content,
        raw_content: None,
        old_lineno: None,
        new_lineno: None,
        highlighted_spans: None,
        stage: None,
    }
}

/// A hunk with one context line, `added` additions and `removed` deletions.
/// `tag` keeps the content, and so the hunk's review key, unique.
fn hunk(tag: &str, added: usize, removed: usize) -> DiffHunk {
    let mut lines = vec![line(LineOrigin::Context, format!("{tag} context"))];
    lines.extend((0..removed).map(|i| line(LineOrigin::Deletion, format!("{tag} old {i}"))));
    lines.extend((0..added).map(|i| line(LineOrigin::Addition, format!("{tag} new {i}"))));
    DiffHunk {
        header: format!("@@ {tag} @@"),
        lines,
        old_start: 1,
        old_count: 0,
        new_start: 1,
        new_count: 0,
    }
}

fn file(path: &str, hunks: Vec<DiffHunk>) -> DiffFile {
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: None,
        new_path: Some(PathBuf::from(path)),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}
fn app_with(files: Vec<DiffFile>) -> App {
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("/tmp"),
        head_commit: "head".into(),
        branch_name: Some("main".into()),
        vcs_type: VcsType::Git,
    };
    let session = ReviewSession::new(
        vcs_info.root_path.clone(),
        vcs_info.head_commit.clone(),
        vcs_info.branch_name.clone(),
        SessionDiffSource::WorkingTree,
    );
    App::build(
        Box::new(StubVcs(vcs_info.clone())),
        vcs_info,
        crate::theme::Theme::dark(),
        None,
        false,
        files,
        session,
        DiffSource::WorkingTree,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app")
}

fn index_of(app: &App, path: &str) -> usize {
    app.diff_files
        .iter()
        .position(|file| file.display_path() == &PathBuf::from(path))
        .expect("file in the diff")
}

fn mark_file(app: &mut App, path: &str) {
    let idx = index_of(app, path);
    app.toggle_reviewed_for_file_idx(idx, false);
}

/// Mark one hunk reviewed under the key `R` stores.
fn mark_hunk(app: &mut App, path: &str, hunk_idx: usize) {
    let idx = index_of(app, path);
    let key = app.diff_files[idx]
        .hunk_review_key(hunk_idx)
        .expect("hunk exists");
    app.session
        .get_file_mut(&PathBuf::from(path))
        .expect("file in the session")
        .toggle_hunk_reviewed(key);
}

fn header_of(app: &App, path: &str, hunk_idx: usize) -> usize {
    app.hunk_header_line(index_of(app, path), hunk_idx)
        .expect("hunk header on screen")
}

fn message(app: &App) -> Option<&str> {
    app.message.as_ref().map(|message| message.content.as_str())
}

/// `a.rs`: three hunks. `b.rs` and `c.rs`: one hunk each.
fn three_files() -> App {
    app_with(vec![
        file(
            "a.rs",
            vec![hunk("a0", 1, 0), hunk("a1", 1, 0), hunk("a2", 1, 0)],
        ),
        file("b.rs", vec![hunk("b0", 1, 0)]),
        file("c.rs", vec![hunk("c0", 1, 0)]),
    ])
}

#[test]
fn should_read_a_file_reviewed_once_every_hunk_is_marked() {
    let mut app = app_with(vec![
        file("a.rs", vec![hunk("a0", 1, 0), hunk("a1", 1, 0)]),
        file("b.rs", vec![hunk("b0", 1, 0)]),
    ]);

    mark_hunk(&mut app, "a.rs", 0);
    assert!(!app.is_file_idx_reviewed(0));
    assert_eq!(app.review_progress(), (0, 2));

    mark_hunk(&mut app, "a.rs", 1);
    assert!(app.is_file_idx_reviewed(0));
    assert_eq!(app.review_progress(), (1, 2));
    assert_eq!(app.reviewed_count(), 1);
    // The session's scope answer (sessions list, exit summary) counts `r` alone
    assert!(!app.session.is_file_scope_reviewed(&PathBuf::from("a.rs")));
}

#[test]
fn should_not_read_a_file_reviewed_through_marks_of_other_hunks() {
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0)])]);
    let review = app
        .session
        .get_file_mut(&PathBuf::from("a.rs"))
        .expect("file in the session");
    // Marks kept from another view: as many as the file has hunks, none of them its own
    review.reviewed_hunks.insert("stale-one".into());
    review.reviewed_hunks.insert("stale-two".into());

    assert!(!app.is_file_idx_reviewed(0));
}

#[test]
fn should_not_read_a_file_without_hunks_reviewed() {
    let mut app = app_with(vec![file("a.rs", Vec::new())]);
    app.session
        .get_file_mut(&PathBuf::from("a.rs"))
        .expect("file in the session")
        .reviewed_hunks
        .insert("stale".into());

    assert!(!app.is_file_idx_reviewed(0));
}

#[test]
fn should_reopen_a_file_reviewed_through_its_hunks_and_drop_their_marks() {
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0), hunk("a1", 1, 0)])]);
    mark_hunk(&mut app, "a.rs", 0);
    mark_hunk(&mut app, "a.rs", 1);

    app.toggle_reviewed_for_file_idx(0, true);

    assert!(!app.is_file_idx_reviewed(0));
    let review = &app.session.files[&PathBuf::from("a.rs")];
    assert!(review.reviewed_hunks.is_empty());
    assert!(review.reviewed_diffs.is_empty());
}

#[test]
fn should_keep_partial_hunk_marks_when_reopening_a_file_marked_with_r() {
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0), hunk("a1", 1, 0)])]);
    mark_hunk(&mut app, "a.rs", 0);

    app.toggle_reviewed_for_file_idx(0, true);
    assert!(app.is_file_idx_reviewed(0));
    app.toggle_reviewed_for_file_idx(0, true);

    assert!(!app.is_file_idx_reviewed(0));
    assert!(app.is_hunk_reviewed(0, 0));
}

#[test]
fn should_reopen_a_file_marked_both_ways_in_one_press() {
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0)])]);
    mark_file(&mut app, "a.rs");
    mark_hunk(&mut app, "a.rs", 0);

    app.toggle_reviewed_for_file_idx(0, true);

    assert!(!app.is_file_idx_reviewed(0));
    assert!(!app.is_hunk_reviewed(0, 0));
}

#[test]
fn should_park_on_the_file_header_when_r_on_the_last_hunk_reviews_the_file() {
    let mut app = app_with(vec![
        file("a.rs", vec![hunk("a0", 1, 0), hunk("a1", 1, 0)]),
        file("b.rs", vec![hunk("b0", 1, 0)]),
    ]);
    mark_hunk(&mut app, "a.rs", 0);
    app.rebuild_annotations();
    app.diff_state.cursor_line = header_of(&app, "a.rs", 1);

    app.toggle_hunk_reviewed();

    assert!(app.is_file_idx_reviewed(0));
    // The file collapses to its header, so its hunks are gone from the screen
    assert!(app.should_collapse_file(0));
    assert_eq!(
        app.diff_state.cursor_line,
        app.calculate_file_scroll_offset(0)
    );
    assert_eq!(
        message(&app),
        Some("Hunk marked reviewed \u{00b7} file reviewed")
    );
}

#[test]
fn should_move_to_the_next_queued_file_when_r_reviews_a_hidden_file() {
    let mut app = app_with(vec![
        file("a.rs", vec![hunk("a0", 1, 0)]),
        file("b.rs", vec![hunk("b0", 1, 0)]),
    ]);
    app.set_show_reviewed(false);
    app.diff_state.cursor_line = header_of(&app, "a.rs", 0);

    app.toggle_hunk_reviewed();

    assert!(!app.file_idx_passes_filter(0));
    assert_eq!(app.diff_state.current_file_idx, 1);
}

#[test]
fn should_skip_marked_hunks_with_the_bracket_keys() {
    let mut app = three_files();
    mark_hunk(&mut app, "a.rs", 1);
    app.rebuild_annotations();
    app.diff_state.cursor_line = header_of(&app, "a.rs", 0);

    app.next_unreviewed_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 2));
    app.next_unreviewed_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "b.rs", 0));
    app.prev_unreviewed_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 2));
    app.prev_unreviewed_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 0));
}

#[test]
fn should_still_stop_on_marked_hunks_with_plain_hunk_navigation() {
    let mut app = three_files();
    mark_hunk(&mut app, "a.rs", 1);
    app.rebuild_annotations();
    app.diff_state.cursor_line = header_of(&app, "a.rs", 0);

    app.next_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 1));
    app.prev_hunk();
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 0));
}

#[test]
fn should_stay_put_with_a_message_when_no_unreviewed_hunk_is_below() {
    let mut app = three_files();
    mark_hunk(&mut app, "c.rs", 0);
    app.rebuild_annotations();
    let last_open = header_of(&app, "b.rs", 0);
    app.diff_state.cursor_line = last_open;

    app.next_unreviewed_hunk();

    assert_eq!(app.diff_state.cursor_line, last_open);
    assert_eq!(message(&app), Some("No unreviewed hunks below"));
}

#[test]
fn should_go_to_the_top_with_a_message_when_no_unreviewed_hunk_is_above() {
    let mut app = three_files();
    mark_hunk(&mut app, "a.rs", 0);
    app.rebuild_annotations();
    app.diff_state.cursor_line = header_of(&app, "a.rs", 1);

    app.prev_unreviewed_hunk();

    assert_eq!(app.diff_state.cursor_line, 0);
    assert_eq!(message(&app), Some("No unreviewed hunks above"));
}

#[test]
fn should_cross_reviewed_files_in_single_file_view() {
    let mut app = three_files();
    mark_file(&mut app, "b.rs");
    app.is_single_file_view = true;
    app.jump_to_file(0);
    app.diff_state.cursor_line = header_of(&app, "a.rs", 2);

    app.next_unreviewed_hunk();
    assert_eq!(app.diff_state.current_file_idx, index_of(&app, "c.rs"));
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "c.rs", 0));

    app.prev_unreviewed_hunk();
    assert_eq!(app.diff_state.current_file_idx, index_of(&app, "a.rs"));
    assert_eq!(app.diff_state.cursor_line, header_of(&app, "a.rs", 2));
}

#[test]
fn should_skip_the_hunks_of_a_reviewed_file_shown_on_its_own() {
    let mut app = three_files();
    mark_file(&mut app, "a.rs");
    app.is_single_file_view = true;
    app.jump_to_file(0);
    app.diff_state.cursor_line = 0;

    // Single-file view draws a reviewed file's hunks, but none is left to review
    app.next_unreviewed_hunk();

    assert_eq!(app.diff_state.current_file_idx, index_of(&app, "b.rs"));
}

#[test]
fn should_leave_the_view_alone_when_r_marks_a_hunk_of_a_file_already_reviewed() {
    let mut app = three_files();
    mark_file(&mut app, "a.rs");
    app.is_single_file_view = true;
    app.jump_to_file(0);
    let header = header_of(&app, "a.rs", 1);
    app.diff_state.cursor_line = header;

    app.toggle_hunk_reviewed();

    // The file was reviewed before, so this mark changes nothing about it
    assert_eq!(app.diff_state.cursor_line, header);
    assert_eq!(message(&app), Some("Hunk marked reviewed"));
}

#[test]
fn should_keep_a_reviewed_file_opened_with_space_open_when_r_marks_one_of_its_hunks() {
    let mut app = three_files();
    mark_file(&mut app, "a.rs");
    app.diff_state.cursor_line = app.calculate_file_scroll_offset(0);
    app.toggle_file_collapse();
    assert!(
        !app.should_collapse_file(0),
        "precondition: Space opened a.rs"
    );
    let header = header_of(&app, "a.rs", 1);
    app.diff_state.cursor_line = header;

    app.toggle_hunk_reviewed();

    assert!(!app.should_collapse_file(0));
    assert_eq!(app.diff_state.cursor_line, header);
}

#[test]
fn should_say_when_the_unreviewed_hunks_left_below_are_in_collapsed_files() {
    let mut app = three_files();
    app.collapse_generated = true;
    app.generated_files.insert(PathBuf::from("c.rs"));
    app.rebuild_annotations();
    assert!(
        app.should_collapse_file(2),
        "precondition: c.rs is collapsed"
    );
    let last_shown = header_of(&app, "b.rs", 0);
    app.diff_state.cursor_line = last_shown;

    app.next_unreviewed_hunk();

    assert_eq!(app.diff_state.cursor_line, last_shown);
    assert_eq!(
        message(&app),
        Some("Unreviewed hunks below are in collapsed files")
    );
}

#[test]
fn should_not_reuse_cached_hunk_keys_once_the_diff_changes() {
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0)])]);
    mark_hunk(&mut app, "a.rs", 0);
    assert!(app.is_file_idx_reviewed(0));

    // The same path, reloaded with different content
    app.diff_files[0] = file("a.rs", vec![hunk("a0 edited", 1, 0)]);

    assert!(!app.is_file_idx_reviewed(0));
}

#[test]
fn should_read_agent_marked_hunks_like_reviewer_marked_ones_until_the_file_is_reopened() {
    // given a file whose every hunk an agent marked
    let mut app = app_with(vec![file("a.rs", vec![hunk("a0", 1, 0), hunk("a1", 1, 0)])]);
    let keys = app.diff_files[0].hunk_review_keys();
    let path = PathBuf::from("a.rs");
    app.session
        .mark_hunks_by_agent(&path, keys.clone(), "Claude", "Imports");

    // then the file reads reviewed, with progress counted as for `R`
    assert!(app.is_file_idx_reviewed(0));
    assert_eq!(app.review_progress(), (1, 1));

    // when the reviewer reopens the file with `r`
    app.toggle_reviewed_for_file_idx(0, false);

    // then the agent marks go with the hunk marks
    assert!(!app.is_file_idx_reviewed(0));
    assert!(app.session.agent_hunk_marks().is_empty());
    assert!(!app.session.is_hunk_reviewed(&path, &keys[0]));
}
