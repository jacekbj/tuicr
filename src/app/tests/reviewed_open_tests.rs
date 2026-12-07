//! Opening a reviewed file from the tree without un-reviewing it: tree
//! `Enter`, a click on a tree file row and the file picker reveal the file,
//! the reveal folds back once the cursor's file changes, `R` hunks of an
//! opened reviewed file show their code, and tree `Space` folds a file while
//! focus stays in the tree.

use crate::app::*;
use crate::handler::{dispatch_action, handle_diff_action, handle_file_picker_action};
use crate::input::Action;
use crate::model::{DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin};
use crate::vcs::traits::{VcsBackend, VcsInfo, VcsType};
use std::collections::BTreeSet;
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

/// One context line and two additions; `tag` keeps the review key unique.
fn hunk(tag: &str) -> DiffHunk {
    DiffHunk {
        header: format!("@@ {tag} @@"),
        lines: vec![
            line(LineOrigin::Context, format!("{tag} context")),
            line(LineOrigin::Addition, format!("{tag} new 0")),
            line(LineOrigin::Addition, format!("{tag} new 1")),
        ],
        old_start: 1,
        old_count: 0,
        new_start: 1,
        new_count: 0,
    }
}

fn file(path: &str, hunks: usize) -> DiffFile {
    let hunks: Vec<DiffHunk> = (0..hunks).map(|i| hunk(&format!("{path}{i}"))).collect();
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
    let mut app = App::build(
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
    .expect("build app");
    app.diff_state.viewport_height = 40;
    app
}

/// `a.rs` is tall (six hunks) so rows above the later files can fold away;
/// `b.rs`, `c.rs` and `d.rs` have two hunks each.
fn four_files() -> App {
    app_with(vec![
        file("a.rs", 6),
        file("b.rs", 2),
        file("c.rs", 2),
        file("d.rs", 2),
    ])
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

/// Mark every hunk of `path` with `R`, so it reads reviewed.
fn mark_all_hunks(app: &mut App, path: &str) {
    let idx = index_of(app, path);
    for hunk_idx in 0..app.diff_files[idx].hunks.len() {
        mark_hunk(app, path, hunk_idx);
    }
}

fn mark_hunk(app: &mut App, path: &str, hunk_idx: usize) {
    let idx = index_of(app, path);
    let key = app.diff_files[idx]
        .hunk_review_key(hunk_idx)
        .expect("hunk exists");
    app.session
        .get_file_mut(&PathBuf::from(path))
        .expect("file in the session")
        .toggle_hunk_reviewed(key);
    app.rebuild_annotations();
}

fn message(app: &App) -> Option<&str> {
    app.message.as_ref().map(|message| message.content.as_str())
}

fn at_cursor(app: &App) -> AnnotatedLine {
    app.line_annotations[app.diff_state.cursor_line].clone()
}

fn screen_row(app: &App) -> usize {
    app.diff_state.cursor_line - app.diff_state.scroll_offset
}

fn row_of(app: &App, annotation: &AnnotatedLine) -> usize {
    app.line_annotations
        .iter()
        .position(|a| a == annotation)
        .unwrap_or_else(|| panic!("{annotation:?} drawn"))
}

fn header(file_idx: usize, hunk_idx: usize) -> AnnotatedLine {
    AnnotatedLine::HunkHeader { file_idx, hunk_idx }
}

fn select_in_tree(app: &mut App, path: &str) {
    let tree_idx = app
        .file_idx_to_tree_idx(index_of(app, path))
        .expect("file has a tree row");
    app.focused_panel = FocusedPanel::FileList;
    app.file_list_state.select(tree_idx);
}

/// Tree `Enter` on `path`, through the real dispatch (so the fold-back hook
/// runs after it).
fn enter_in_tree(app: &mut App, path: &str) {
    select_in_tree(app, path);
    dispatch_action(app, Action::SelectFile);
}

fn space_in_tree(app: &mut App, path: &str) {
    select_in_tree(app, path);
    dispatch_action(app, Action::ToggleExpand);
}

fn body_rows(app: &App, file_idx: usize, hunk_idx: usize) -> usize {
    app.line_annotations
        .iter()
        .filter(|a| {
            matches!(a, AnnotatedLine::DiffLine { file_idx: f, hunk_idx: h, .. }
                if *f == file_idx && *h == hunk_idx)
        })
        .count()
}

/// Every reviewed mark, to prove a path never wrote one.
fn marks(app: &App) -> Vec<(PathBuf, BTreeSet<u64>, BTreeSet<String>)> {
    let mut out: Vec<_> = app
        .session
        .files
        .iter()
        .map(|(path, review)| {
            (
                path.clone(),
                review.reviewed_diffs.clone(),
                review.reviewed_hunks.clone(),
            )
        })
        .collect();
    out.sort();
    out
}

// ---- landing (jump to a collapsed file) ----

#[test]
fn jump_should_land_on_a_collapsed_file_header_not_the_next_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_file(&mut app, "c.rs");
    let b = index_of(&app, "b.rs");

    app.jump_to_file(b);

    assert_eq!(at_cursor(&app), AnnotatedLine::FileHeader { file_idx: b });
    app.update_current_file_from_cursor();
    assert_eq!(app.diff_state.current_file_idx, b);
}

#[test]
fn jump_should_land_on_the_first_body_row_of_an_open_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");

    app.jump_to_file(c);

    assert_eq!(at_cursor(&app), header(c, 0));
}

#[test]
fn single_file_jump_from_a_reviewed_file_should_not_skip_a_row() {
    let mut app = four_files();
    mark_file(&mut app, "a.rs");
    let (a, b) = (index_of(&app, "a.rs"), index_of(&app, "b.rs"));
    app.diff_state.current_file_idx = a;
    app.is_single_file_view = true;
    app.rebuild_annotations();
    assert!(matches!(
        app.line_annotations.first(),
        Some(AnnotatedLine::ReviewedBanner { .. })
    ));

    app.jump_to_file(b);

    assert_eq!(at_cursor(&app), header(b, 0));
}

// ---- tree Enter, click, picker ----

#[test]
fn tree_enter_should_open_a_reviewed_file_on_its_first_hunk() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    let before = marks(&app);
    assert!(app.should_collapse_file(b));

    enter_in_tree(&mut app, "b.rs");

    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert!(!app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), header(b, 0));
    assert_eq!(app.diff_state.current_file_idx, b);
    assert_eq!(app.focused_panel, FocusedPanel::Diff);
    assert_eq!(
        message(&app),
        Some("Reviewed file opened \u{00b7} marks kept")
    );
    assert_eq!(marks(&app), before);
    assert!(app.collapse_override.is_empty());
    assert!(app.is_file_idx_reviewed(b));
}

#[test]
fn tree_enter_should_open_a_space_collapsed_file_without_the_reviewed_message() {
    let mut app = four_files();
    let c = index_of(&app, "c.rs");
    app.diff_state.current_file_idx = c;
    assert!(app.toggle_file_collapse());
    assert!(app.should_collapse_file(c));
    app.message = None;

    enter_in_tree(&mut app, "c.rs");

    assert!(!app.should_collapse_file(c));
    assert_eq!(at_cursor(&app), header(c, 0));
    assert_eq!(message(&app), None);
    // The `Space` override is kept: the file folds again when left.
    assert!(app.collapse_override.contains_key(&PathBuf::from("c.rs")));
}

#[test]
fn tree_enter_should_replace_an_earlier_reveal() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_file(&mut app, "c.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "b.rs");

    enter_in_tree(&mut app, "c.rs");

    assert!(app.should_collapse_file(b));
    assert!(!app.should_collapse_file(c));
    assert_eq!(at_cursor(&app), header(c, 0));
}

#[test]
fn picker_enter_should_open_a_reviewed_file_like_tree_enter() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    let before = marks(&app);
    app.enter_file_picker_mode();
    handle_file_picker_action(&mut app, Action::CursorUp(99));
    while app.file_picker.selected_file_idx() != Some(b) {
        handle_file_picker_action(&mut app, Action::CursorDown(1));
    }

    handle_file_picker_action(&mut app, Action::SubmitInput);

    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert_eq!(at_cursor(&app), header(b, 0));
    assert_eq!(app.focused_panel, FocusedPanel::Diff);
    assert_eq!(
        message(&app),
        Some("Reviewed file opened \u{00b7} marks kept")
    );
    assert_eq!(marks(&app), before);
}

fn mouse(app: &mut App, kind: crossterm::event::MouseEventKind, column: u16, row: u16) {
    crate::handler::handle_mouse_event(
        app,
        crossterm::event::MouseEvent {
            kind,
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::NONE,
        },
    );
}

fn draw(app: &mut App) -> ratatui::buffer::Buffer {
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal
        .draw(|frame| crate::ui::render(frame, app))
        .expect("draw frame");
    terminal.backend().buffer().clone()
}

#[test]
fn click_on_a_reviewed_file_row_should_open_it() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    let before = marks(&app);
    app.show_file_list = true;
    draw(&mut app);
    let inner = app.file_list_inner_area.expect("tree drawn");
    let tree_idx = app.file_idx_to_tree_idx(b).expect("tree row");
    let row = (inner.y..inner.y + inner.height)
        .find(|y| app.file_list_idx_at_screen_row(*y) == Some(tree_idx))
        .expect("b.rs row on screen");

    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        inner.x + 2,
        row,
    );
    mouse(
        &mut app,
        MouseEventKind::Up(MouseButton::Left),
        inner.x + 2,
        row,
    );

    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert_eq!(at_cursor(&app), header(b, 0));
    assert_eq!(app.focused_panel, FocusedPanel::Diff);
    assert_eq!(
        message(&app),
        Some("Reviewed file opened \u{00b7} marks kept")
    );
    assert_eq!(marks(&app), before);
}

// ---- fold back ----

#[test]
fn moving_to_the_next_file_with_j_should_fold_the_revealed_file_back() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "b.rs");
    while app.diff_state.current_file_idx == b {
        handle_diff_action(&mut app, Action::CursorDown(1));
    }
    let reached = at_cursor(&app);
    let row = screen_row(&app);

    app.fold_back_revealed_file();

    assert_eq!(app.revealed_reviewed_file, None);
    assert!(app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), reached);
    assert_eq!(screen_row(&app), row);
    assert_eq!(app.diff_state.current_file_idx, c);
}

#[test]
fn next_file_through_the_dispatch_should_fold_the_revealed_file_back() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "b.rs");

    dispatch_action(&mut app, Action::NextFile);

    assert_eq!(app.revealed_reviewed_file, None);
    assert!(app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), header(c, 0));
}

#[test]
fn folding_a_revealed_file_above_the_cursor_should_keep_the_cursor_row() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");
    enter_in_tree(&mut app, "b.rs");
    app.next_file();
    // Scroll so the cursor sits well down the screen, with b above it.
    app.diff_state.scroll_offset = app.diff_state.cursor_line - 20;
    let cursor = app.diff_state.cursor_line;
    let rows = app.line_annotations.len();
    assert_eq!(at_cursor(&app), header(c, 0));

    app.fold_back_revealed_file();

    let folded = rows - app.line_annotations.len();
    assert!(folded > 0);
    assert_eq!(at_cursor(&app), header(c, 0));
    assert_eq!(screen_row(&app), 20);
    assert_eq!(app.diff_state.cursor_line, cursor - folded);
}

#[test]
fn folding_with_the_cursor_on_spacing_below_should_stay_in_that_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");
    enter_in_tree(&mut app, "b.rs");
    // c's closing `Spacing`: the row before d's header.
    let d_header = row_of(&app, &AnnotatedLine::FileHeader { file_idx: c + 1 });
    app.diff_state.cursor_line = d_header - 1;
    app.diff_state.current_file_idx = c;
    assert_eq!(at_cursor(&app), AnnotatedLine::Spacing);

    app.fold_back_revealed_file();

    assert_eq!(at_cursor(&app), AnnotatedLine::Spacing);
    let before = &app.line_annotations[app.diff_state.cursor_line - 1];
    assert_eq!(annotation_file_idx(before), Some(c));
    assert_eq!(app.diff_state.current_file_idx, c);
}

#[test]
fn wheel_scroll_onto_a_spacing_row_should_fold_back_in_that_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");
    app.diff_state.viewport_height = 10;
    enter_in_tree(&mut app, "b.rs");
    // The wheel drags the cursor along without skipping decoration rows.
    for _ in 0..100 {
        if app.diff_state.current_file_idx == c && at_cursor(&app) == AnnotatedLine::Spacing {
            break;
        }
        app.scroll_view_down(1);
        assert!(app.diff_state.current_file_idx <= c, "passed c");
    }
    assert_eq!(
        at_cursor(&app),
        AnnotatedLine::Spacing,
        "wheel reached c's Spacing"
    );

    app.fold_back_revealed_file();

    assert_eq!(app.revealed_reviewed_file, None);
    assert_eq!(at_cursor(&app), AnnotatedLine::Spacing);
    let before = &app.line_annotations[app.diff_state.cursor_line - 1];
    assert_eq!(annotation_file_idx(before), Some(c));
    assert_eq!(app.diff_state.current_file_idx, c);
}

#[test]
fn moving_up_into_another_file_should_fold_back_without_moving_the_cursor() {
    let mut app = four_files();
    mark_file(&mut app, "d.rs");
    let (c, d) = (index_of(&app, "c.rs"), index_of(&app, "d.rs"));
    enter_in_tree(&mut app, "d.rs");
    while app.diff_state.current_file_idx == d {
        handle_diff_action(&mut app, Action::CursorUp(1));
    }
    let cursor = app.diff_state.cursor_line;
    let reached = at_cursor(&app);

    app.fold_back_revealed_file();

    assert!(app.should_collapse_file(d));
    assert_eq!(app.diff_state.cursor_line, cursor);
    assert_eq!(at_cursor(&app), reached);
    assert_eq!(app.diff_state.current_file_idx, c);
}

#[test]
fn moving_inside_the_revealed_file_and_browsing_the_tree_should_not_fold() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    enter_in_tree(&mut app, "b.rs");

    dispatch_action(&mut app, Action::CursorDown(2));
    dispatch_action(&mut app, Action::CursorUp(1));
    assert_eq!(app.diff_state.current_file_idx, b);
    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));

    app.focused_panel = FocusedPanel::FileList;
    dispatch_action(&mut app, Action::CursorDown(1));
    dispatch_action(&mut app, Action::CursorDown(1));

    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert!(!app.should_collapse_file(b));
}

fn note(text: &str) -> crate::model::Comment {
    crate::model::Comment::new(
        text.to_string(),
        crate::model::CommentType::from_id("note"),
        None,
    )
}

#[test]
fn summary_reveal_should_fold_back_on_leaving_the_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    let path = PathBuf::from("b.rs");
    let comment = note("check this");
    let comment_id = comment.id.clone();
    app.session
        .get_file_mut(&path)
        .expect("file in the session")
        .file_comments
        .push(comment);
    app.rebuild_annotations();
    assert!(app.jump_to_summary_comment(SummaryCommentTarget::File { path, comment_id }));
    assert!(!app.should_collapse_file(b));

    dispatch_action(&mut app, Action::NextFile);

    assert_eq!(app.revealed_reviewed_file, None);
    assert!(app.should_collapse_file(b));
}

#[test]
fn entering_the_overview_should_keep_the_reveal() {
    let mut app = four_files();
    app.session.review_comments.push(note("overall"));
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    enter_in_tree(&mut app, "b.rs");

    app.diff_state.cursor_line = 0;
    app.update_current_file_from_cursor();
    assert!(app.is_cursor_in_overview());
    app.fold_back_revealed_file();

    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert!(!app.should_collapse_file(b));
}

#[test]
fn marks_should_be_unchanged_after_open_and_fold_back() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_all_hunks(&mut app, "c.rs");
    mark_hunk(&mut app, "d.rs", 0);
    let before = marks(&app);
    let progress = app.review_progress();
    let counted = app.reviewed_count();

    enter_in_tree(&mut app, "c.rs");
    assert_eq!(app.review_progress(), progress);
    dispatch_action(&mut app, Action::NextFile);
    enter_in_tree(&mut app, "b.rs");
    dispatch_action(&mut app, Action::NextFile);

    assert_eq!(app.revealed_reviewed_file, None);
    assert_eq!(marks(&app), before);
    assert_eq!(app.review_progress(), progress);
    assert_eq!(app.reviewed_count(), counted);
}

/// Lay out a diff pane whose screen rows map one to one onto annotations
/// from the current scroll offset, so presses land on known rows.
fn lay_out_diff(app: &mut App) {
    use ratatui::layout::Rect;
    app.diff_area = Some(Rect::new(30, 0, 80, 40));
    app.diff_inner_area = Some(Rect::new(31, 1, 78, 38));
    let scroll = app.diff_state.scroll_offset;
    let n = app.line_annotations.len();
    app.diff_row_to_annotation = (0..38).map(|r| (scroll + r).min(n - 1)).collect();
}

fn screen_y_of(app: &App, annotation_idx: usize) -> u16 {
    1 + (annotation_idx - app.diff_state.scroll_offset) as u16
}

#[test]
fn a_mouse_selection_into_another_file_should_keep_its_anchor_row() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "b.rs");
    lay_out_diff(&mut app);
    let anchor = row_of(&app, &header(c, 0)) + 1;
    let anchored = app.line_annotations[anchor].clone();
    let dragged = app.line_annotations[anchor + 1].clone();

    let (press_y, drag_y) = (screen_y_of(&app, anchor), screen_y_of(&app, anchor + 1));
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        60,
        press_y,
    );
    mouse(
        &mut app,
        MouseEventKind::Drag(MouseButton::Left),
        60,
        drag_y,
    );
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 60, drag_y);

    // The selection holds row indices, so nothing folded under it.
    assert_eq!(app.input_mode, InputMode::VisualSelect);
    assert_eq!(app.diff_state.current_file_idx, c);
    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    let selection = app.visual_selection.expect("selection");
    assert_eq!(
        app.line_annotations[selection.anchor.annotation_idx],
        anchored
    );

    // Leaving visual mode lets the fold happen.
    let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    let action = crate::handler::map_normal_path_key(&app, key);
    dispatch_action(&mut app, action);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert!(app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), dragged);
}

#[test]
fn a_plain_click_in_another_file_should_fold_back() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "b.rs");
    lay_out_diff(&mut app);
    let target = row_of(&app, &header(c, 0)) + 1;
    let clicked = app.line_annotations[target].clone();
    let y = screen_y_of(&app, target);

    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 60, y);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 60, y);

    assert!(app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), clicked);
    assert_eq!(app.diff_state.current_file_idx, c);
}

#[test]
fn tree_r_on_another_file_should_keep_the_reveal_and_the_cursor_row() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    enter_in_tree(&mut app, "b.rs");
    // a.rs folds to one row, so only a small screen row survives it.
    app.diff_state.scroll_offset = app.diff_state.cursor_line - 1;
    let row = screen_row(&app);

    // Mark a.rs (above the cursor) reviewed from the tree.
    select_in_tree(&mut app, "a.rs");
    dispatch_action(&mut app, Action::ToggleReviewed);

    assert!(app.is_file_idx_reviewed(index_of(&app, "a.rs")));
    assert_eq!(app.revealed_reviewed_file, Some(PathBuf::from("b.rs")));
    assert_eq!(at_cursor(&app), header(b, 0));
    assert_eq!(screen_row(&app), row);
}

// ---- dimmed full `R` hunks ----

#[test]
fn r_hunks_should_show_their_code_in_a_revealed_all_r_file() {
    let mut app = four_files();
    mark_all_hunks(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    assert!(app.is_file_idx_reviewed(b));
    assert!(app.should_collapse_file(b));

    enter_in_tree(&mut app, "b.rs");

    assert!(app.is_reviewed_file_opened(b));
    for hunk_idx in 0..2 {
        assert!(app.is_hunk_reviewed(b, hunk_idx));
        assert!(!app.should_collapse_hunk(b, hunk_idx));
        assert_eq!(body_rows(&app, b, hunk_idx), 3);
    }
}

#[test]
fn r_hunks_should_show_in_a_space_expanded_reviewed_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_hunk(&mut app, "b.rs", 0);
    let b = index_of(&app, "b.rs");
    app.diff_state.current_file_idx = b;

    assert!(app.toggle_file_collapse());

    assert!(app.is_reviewed_file_opened(b));
    assert!(!app.should_collapse_hunk(b, 0));
    assert_eq!(body_rows(&app, b, 0), 3);
    assert_eq!(app.total_lines(), app.line_annotations.len());
}

#[test]
fn r_hunks_should_show_in_single_file_view_of_a_reviewed_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_hunk(&mut app, "b.rs", 1);
    let b = index_of(&app, "b.rs");
    app.diff_state.current_file_idx = b;
    app.is_single_file_view = true;
    app.rebuild_annotations();

    assert!(app.is_reviewed_file_opened(b));
    assert!(!app.should_collapse_hunk(b, 1));
    assert_eq!(body_rows(&app, b, 1), 3);
    assert_eq!(app.total_lines(), app.line_annotations.len());
}

#[test]
fn r_hunks_should_still_fold_in_a_file_that_is_not_reviewed() {
    let mut app = four_files();
    mark_hunk(&mut app, "b.rs", 0);
    let b = index_of(&app, "b.rs");
    assert!(!app.is_file_idx_reviewed(b));

    assert!(app.should_collapse_hunk(b, 0));
    assert_eq!(body_rows(&app, b, 0), 0);
    assert_eq!(body_rows(&app, b, 1), 3);

    app.diff_state.current_file_idx = b;
    app.is_single_file_view = true;
    app.rebuild_annotations();
    assert!(app.should_collapse_hunk(b, 0));
    assert_eq!(body_rows(&app, b, 0), 0);
}

#[test]
fn brackets_should_still_skip_r_hunks_of_an_opened_reviewed_file() {
    let mut app = four_files();
    mark_all_hunks(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");
    let progress = app.review_progress();
    enter_in_tree(&mut app, "b.rs");
    assert_eq!(app.review_progress(), progress);

    dispatch_action(&mut app, Action::NextUnreviewedHunk);

    assert_eq!(at_cursor(&app), header(c, 0));
}

#[test]
fn unmarking_one_hunk_of_an_opened_all_r_file_should_keep_its_header_row() {
    let mut app = four_files();
    mark_all_hunks(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    enter_in_tree(&mut app, "b.rs");
    app.diff_state.cursor_line = row_of(&app, &header(b, 1));
    app.diff_state.scroll_offset = app.diff_state.cursor_line - 15;

    app.toggle_hunk_reviewed();

    // The file no longer reads reviewed, so its other `R` hunk folds.
    assert!(!app.is_file_idx_reviewed(b));
    assert!(app.should_collapse_hunk(b, 0));
    assert_eq!(body_rows(&app, b, 0), 0);
    assert_eq!(at_cursor(&app), header(b, 1));
    assert_eq!(screen_row(&app), 15);
    assert_eq!(message(&app), Some("Hunk marked unreviewed"));
}

// ---- tree Space ----

#[test]
fn tree_space_on_a_file_should_expand_it_and_keep_focus_in_the_tree() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    let b = index_of(&app, "b.rs");
    let path = PathBuf::from("b.rs");
    let before = marks(&app);

    space_in_tree(&mut app, "b.rs");
    let tree_idx = app.file_list_state.selected();

    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert_eq!(app.file_idx_to_tree_idx(b), Some(tree_idx));
    assert!(!app.collapse_override[&path].collapsed);
    assert!(!app.should_collapse_file(b));
    assert_eq!(at_cursor(&app), AnnotatedLine::FileHeader { file_idx: b });
    assert_eq!(app.diff_state.current_file_idx, b);
    assert_eq!(message(&app), Some("File expanded"));

    dispatch_action(&mut app, Action::ToggleExpand);

    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert_eq!(app.file_list_state.selected(), tree_idx);
    assert!(app.should_collapse_file(b));
    assert_eq!(message(&app), Some("File collapsed"));
    assert_eq!(marks(&app), before);
}

#[test]
fn tree_space_should_fold_back_another_revealed_file() {
    let mut app = four_files();
    mark_file(&mut app, "b.rs");
    mark_file(&mut app, "c.rs");
    let (b, c) = (index_of(&app, "b.rs"), index_of(&app, "c.rs"));
    enter_in_tree(&mut app, "c.rs");

    space_in_tree(&mut app, "b.rs");

    assert!(app.should_collapse_file(c));
    assert!(!app.should_collapse_file(b));
    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert!(matches!(
        app.get_selected_tree_item(),
        Some(FileTreeItem::File { file_idx, .. }) if file_idx == b
    ));
}

/// Mark `path` reviewed, hide reviewed files and reveal `path` again with a
/// summary jump, the only way to reach a hidden reviewed file.
fn reveal_hidden_reviewed_file(app: &mut App, path: &str) -> usize {
    mark_file(app, path);
    let path_buf = PathBuf::from(path);
    let comment = note("check this");
    let comment_id = comment.id.clone();
    app.session
        .get_file_mut(&path_buf)
        .expect("file in the session")
        .file_comments
        .push(comment);
    app.set_show_reviewed(false);
    assert!(app.jump_to_summary_comment(SummaryCommentTarget::File {
        path: path_buf,
        comment_id,
    }));
    let idx = index_of(app, path);
    assert!(app.file_idx_to_tree_idx(idx).is_some());
    idx
}

#[test]
fn tree_space_on_the_revealed_file_under_noreviewed_should_move_on_to_the_next_file() {
    let mut app = four_files();
    let b = reveal_hidden_reviewed_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");

    // Space on b collapses it, which drops its rows and its tree row.
    space_in_tree(&mut app, "b.rs");

    assert!(app.file_idx_to_tree_idx(b).is_none());
    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert!(app.diff_state.cursor_line < app.line_annotations.len());
    // The diff, the current file and the tree all agree on c.
    assert_eq!(app.diff_state.current_file_idx, c);
    assert!(matches!(
        at_cursor(&app),
        AnnotatedLine::FileHeader { file_idx } | AnnotatedLine::HunkHeader { file_idx, .. }
            if file_idx == c
    ));
    assert!(matches!(
        app.get_selected_tree_item(),
        Some(FileTreeItem::File { file_idx, .. }) if file_idx == c
    ));
    assert_eq!(message(&app), Some("File collapsed"));
}

#[test]
fn diff_space_after_tree_space_on_a_hidden_file_should_toggle_the_file_under_the_cursor() {
    let mut app = four_files();
    reveal_hidden_reviewed_file(&mut app, "b.rs");
    let c = index_of(&app, "c.rs");
    space_in_tree(&mut app, "b.rs");

    app.focused_panel = FocusedPanel::Diff;
    dispatch_action(&mut app, Action::ToggleExpand);

    assert_eq!(message(&app), Some("File collapsed"));
    assert!(app.should_collapse_file(c));
    assert!(app.collapse_override[&PathBuf::from("c.rs")].collapsed);
    // b stays hidden: no second Space reached it.
    assert!(app.collapse_override[&PathBuf::from("b.rs")].collapsed);
}

#[test]
fn tree_space_on_the_revealed_last_file_under_noreviewed_should_keep_the_cursor_in_range() {
    let mut app = four_files();
    let d = reveal_hidden_reviewed_file(&mut app, "d.rs");

    space_in_tree(&mut app, "d.rs");

    assert!(app.file_idx_to_tree_idx(d).is_none());
    assert!(app.diff_state.cursor_line <= app.max_cursor_line());
    assert!(app.diff_state.cursor_line < app.line_annotations.len());
    assert_ne!(app.diff_state.current_file_idx, d);
    // Wraps to the first visible file, as marking the last file does.
    let a = index_of(&app, "a.rs");
    assert_eq!(app.diff_state.current_file_idx, a);
    assert!(matches!(
        app.get_selected_tree_item(),
        Some(FileTreeItem::File { file_idx, .. }) if file_idx == a
    ));
}

#[test]
fn tree_space_in_single_file_view_should_do_nothing_but_say_why() {
    let mut app = four_files();
    app.is_single_file_view = true;
    app.rebuild_annotations();

    space_in_tree(&mut app, "b.rs");

    assert!(app.collapse_override.is_empty());
    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert_eq!(message(&app), Some("Single-file view shows the whole file"));
}

#[test]
fn tree_space_on_a_directory_should_still_toggle_it() {
    let mut app = app_with(vec![file("src/x.rs", 1), file("top.rs", 1)]);
    let dir_row = app
        .build_visible_items()
        .iter()
        .position(|item| matches!(item, FileTreeItem::Directory { .. }))
        .expect("directory row");
    let expanded = |app: &App| match &app.build_visible_items()[dir_row] {
        FileTreeItem::Directory { expanded, .. } => *expanded,
        other => panic!("{other:?}"),
    };
    let was = expanded(&app);
    app.focused_panel = FocusedPanel::FileList;
    app.file_list_state.select(dir_row);

    dispatch_action(&mut app, Action::ToggleExpand);

    assert_eq!(expanded(&app), !was);
    assert_eq!(app.focused_panel, FocusedPanel::FileList);
    assert!(app.collapse_override.is_empty());
}
