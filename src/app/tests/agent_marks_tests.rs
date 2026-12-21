//! Hunks an agent marked reviewed, in the TUI: the label after the hunk
//! header, the file hint, the rule that a comment reopens a marked hunk, the
//! message when marks arrive, and the `:marks` popup.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use crate::app::*;
use crate::handler::handle_key;
use crate::input::Action;
use crate::model::{Comment, CommentType, DiffFile, DiffHunk, DiffLine, LineOrigin, LineSide};
use crate::ui::agent_marks_popup::row_text;
use crate::vcs::traits::{VcsBackend, VcsInfo, VcsType};

const LIB: &str = "src/lib.rs";
const MAIN: &str = "src/main.rs";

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

fn line(origin: LineOrigin, content: String, old: Option<u32>, new: Option<u32>) -> DiffLine {
    DiffLine {
        origin,
        content,
        raw_content: None,
        old_lineno: old,
        new_lineno: new,
        highlighted_spans: None,
        stage: None,
    }
}

/// A hunk starting at line `start` with one added line: old side
/// `start..start+2`, new side `start..start+3`. `tag` keeps its key unique.
fn added_hunk(tag: &str, start: u32) -> DiffHunk {
    DiffHunk {
        header: format!("@@ -{start},2 +{start},3 @@ {tag}"),
        lines: vec![
            line(
                LineOrigin::Context,
                format!("{tag} before"),
                Some(start),
                Some(start),
            ),
            line(
                LineOrigin::Addition,
                format!("{tag} added"),
                None,
                Some(start + 1),
            ),
            line(
                LineOrigin::Context,
                format!("{tag} after"),
                Some(start + 1),
                Some(start + 2),
            ),
        ],
        old_start: start,
        old_count: 2,
        new_start: start,
        new_count: 3,
    }
}

/// A hunk that only deletes two lines: nothing on the new side.
fn removed_hunk(tag: &str, old_start: u32) -> DiffHunk {
    DiffHunk {
        header: format!("@@ -{old_start},2 +{},0 @@ {tag}", old_start - 1),
        lines: vec![
            line(
                LineOrigin::Deletion,
                format!("{tag} gone one"),
                Some(old_start),
                None,
            ),
            line(
                LineOrigin::Deletion,
                format!("{tag} gone two"),
                Some(old_start + 1),
                None,
            ),
        ],
        old_start,
        old_count: 2,
        new_start: old_start - 1,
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

/// `src/lib.rs`: a hunk at line 5 and a pure removal at 30. `src/main.rs`:
/// added hunks at 10, 40 and 70.
fn diff() -> Vec<DiffFile> {
    vec![
        file(LIB, vec![added_hunk("lib-a", 5), removed_hunk("lib-b", 30)]),
        file(
            MAIN,
            vec![
                added_hunk("main-a", 10),
                added_hunk("main-b", 40),
                added_hunk("main-c", 70),
            ],
        ),
    ]
}

fn app_with_session(session: ReviewSession) -> App {
    let vcs_info = VcsInfo {
        root_path: PathBuf::from("/tmp"),
        head_commit: "head".into(),
        branch_name: Some("main".into()),
        vcs_type: VcsType::Git,
    };
    App::build(
        Box::new(StubVcs(vcs_info.clone())),
        vcs_info,
        crate::theme::Theme::dark(),
        None,
        false,
        diff(),
        session,
        DiffSource::WorkingTree,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app")
}

fn new_session() -> ReviewSession {
    ReviewSession::new(
        PathBuf::from("/tmp"),
        "head".into(),
        Some("main".into()),
        SessionDiffSource::WorkingTree,
    )
}

fn app() -> App {
    app_with_session(new_session())
}

fn file_idx(app: &App, path: &str) -> usize {
    app.diff_files
        .iter()
        .position(|file| file.display_path() == &PathBuf::from(path))
        .expect("file in the diff")
}

fn key_of(app: &App, path: &str, hunk: usize) -> String {
    app.diff_files[file_idx(app, path)]
        .hunk_review_key(hunk)
        .expect("hunk")
}

fn mark(app: &mut App, path: &str, hunk: usize, by: &str, reason: &str) {
    let key = key_of(app, path, hunk);
    app.session
        .mark_hunks_by_agent(&PathBuf::from(path), [key], by, reason)
        .expect("file in the session");
    app.rebuild_annotations();
}

fn user_mark(app: &mut App, path: &str, hunk: usize) {
    let key = key_of(app, path, hunk);
    app.session
        .get_file_mut(&PathBuf::from(path))
        .expect("file")
        .toggle_hunk_reviewed(key);
    app.rebuild_annotations();
}

fn is_marked(app: &App, path: &str, hunk: usize) -> bool {
    app.session
        .agent_hunk_mark(&PathBuf::from(path), &key_of(app, path, hunk))
        .is_some()
}

fn is_reviewed(app: &App, path: &str, hunk: usize) -> bool {
    app.session
        .is_hunk_reviewed(&PathBuf::from(path), &key_of(app, path, hunk))
}

fn comment(side: LineSide, author: &str) -> Comment {
    Comment::new("a remark".into(), CommentType::from_id("note"), Some(side)).with_author(author)
}

fn add_comment(app: &mut App, path: &str, line: u32, comment: Comment) {
    app.session
        .files
        .get_mut(&PathBuf::from(path))
        .expect("file in the session")
        .add_line_comment(line, comment);
}

fn message(app: &App) -> String {
    app.message
        .as_ref()
        .map(|m| m.content.clone())
        .unwrap_or_default()
}

fn screen(app: &mut App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(160, 50)).expect("terminal");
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

fn screen_line_with<'a>(screen: &'a str, needle: &str) -> Option<&'a str> {
    screen.lines().find(|row| row.contains(needle))
}

fn press(app: &mut App, code: KeyCode) {
    handle_key(app, KeyEvent::new(code, KeyModifiers::NONE));
}

fn key(app: &mut App, c: char) {
    press(app, KeyCode::Char(c));
}

fn rows(app: &App) -> Vec<String> {
    app.agent_marks.rows.iter().map(row_text).collect()
}

fn select_row(app: &mut App, text: &str) {
    let idx = rows(app)
        .iter()
        .position(|row| row == text)
        .unwrap_or_else(|| panic!("no row {text:?} in {:?}", rows(app)));
    app.agent_marks.select(idx);
}

// ---- label -------------------------------------------------------------

#[test]
fn should_label_an_agent_marked_hunk_header_in_both_views() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let mut app = app();
        app.diff_view_mode = mode;
        mark(&mut app, MAIN, 0, "Claude", "Imports");
        user_mark(&mut app, MAIN, 1);

        let shown = screen(&mut app);

        let marked = screen_line_with(&shown, "main-a").expect("marked header drawn");
        assert!(marked.contains("\u{2713} @@"), "{mode:?}: {marked}");
        assert!(
            marked.contains("\u{00b7} Claude: Imports"),
            "{mode:?}: {marked}"
        );
        let own = screen_line_with(&shown, "main-b").expect("own mark header drawn");
        assert!(!own.contains("Claude"), "{mode:?}: {own}");
        let open = screen_line_with(&shown, "main-c").expect("open header drawn");
        assert!(!open.contains("Claude"), "{mode:?}: {open}");
    }
}

#[test]
fn should_keep_the_label_when_the_marked_hunk_is_revealed() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    let idx = file_idx(&app, MAIN);
    app.reveal_reviewed_hunk(idx, 0);
    app.rebuild_annotations();
    assert!(!app.should_collapse_hunk(idx, 0));

    let shown = screen(&mut app);

    assert!(shown.contains("main-a added"), "the body is drawn");
    assert!(
        screen_line_with(&shown, "\u{00b7} Claude: Imports").is_some(),
        "{shown}"
    );
}

#[test]
fn should_cut_a_long_label_to_one_row() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", &"x".repeat(100));

    let label = app
        .agent_hunk_label(file_idx(&app, MAIN), 0)
        .expect("label");

    assert!(label.chars().count() <= 65, "{label}");
    assert!(label.ends_with('\u{2026}'));
    assert!(label.starts_with(" \u{00b7} Claude: xxx"));
}

#[test]
fn should_hint_the_agent_on_a_collapsed_file_that_reads_reviewed_through_its_marks() {
    let mut app = app();
    mark(&mut app, LIB, 0, "Claude", "Imports");
    assert!(
        app.collapsed_file_agent_hint(file_idx(&app, LIB)).is_none(),
        "one hunk of two is still open"
    );
    mark(&mut app, LIB, 1, "Claude", "Imports");

    let idx = file_idx(&app, LIB);
    assert_eq!(
        app.collapsed_file_agent_hint(idx).as_deref(),
        Some("agent: Imports")
    );
    let shown = screen(&mut app);
    let header = screen_line_with(&shown, "\u{2550}\u{2550}\u{2550} \u{2713} src/lib.rs")
        .expect("file header");
    assert!(header.contains("\u{00b7} agent: Imports"), "{header}");
}

#[test]
fn should_hint_the_number_of_hunks_when_the_reasons_differ() {
    let mut app = app();
    mark(&mut app, LIB, 0, "Claude", "Imports");
    mark(&mut app, LIB, 1, "Claude", "Formatting");

    assert_eq!(
        app.collapsed_file_agent_hint(file_idx(&app, LIB))
            .as_deref(),
        Some("agent: 2 hunks")
    );
}

#[test]
fn should_not_hint_when_the_reviewer_marked_the_file_or_every_mark_is_theirs() {
    let mut app = app();
    mark(&mut app, LIB, 0, "Claude", "Imports");
    user_mark(&mut app, LIB, 1);
    let idx = file_idx(&app, LIB);
    // every hunk marked, one by the agent: the hint shows
    assert!(app.collapsed_file_agent_hint(idx).is_some());

    // the reviewer reviews the whole file with `r`: it is theirs now
    app.toggle_reviewed_for_file_idx(idx, false);
    assert!(app.collapsed_file_agent_hint(idx).is_none());

    let mut own_only = self::app();
    user_mark(&mut own_only, LIB, 0);
    user_mark(&mut own_only, LIB, 1);
    assert!(
        own_only
            .collapsed_file_agent_hint(file_idx(&own_only, LIB))
            .is_none()
    );
}

// ---- a comment reopens a marked hunk -----------------------------------

#[test]
fn should_reopen_a_marked_hunk_with_a_new_side_comment_but_leave_user_marks() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    mark(&mut app, MAIN, 1, "Claude", "Imports");
    user_mark(&mut app, MAIN, 2);
    add_comment(&mut app, MAIN, 11, comment(LineSide::New, "user"));
    add_comment(&mut app, MAIN, 71, comment(LineSide::New, "user"));

    let reopened = app.reopen_commented_agent_hunks();

    assert_eq!(reopened, 1);
    assert!(!is_marked(&app, MAIN, 0) && !is_reviewed(&app, MAIN, 0));
    assert!(is_marked(&app, MAIN, 1), "no comment on it");
    assert!(
        is_reviewed(&app, MAIN, 2) && !is_marked(&app, MAIN, 2),
        "the reviewer's own mark stands"
    );
    assert!(app.dirty);
}

#[test]
fn should_match_an_old_side_comment_against_the_old_range() {
    let mut app = app();
    mark(&mut app, LIB, 1, "Claude", "Removals");
    // old lines 30..32; line 29 is outside, and on the new side the hunk is empty
    add_comment(&mut app, LIB, 31, comment(LineSide::New, "user"));
    assert_eq!(app.reopen_commented_agent_hunks(), 0);

    add_comment(&mut app, LIB, 31, comment(LineSide::Old, "user"));
    assert_eq!(app.reopen_commented_agent_hunks(), 1);
    assert!(!is_reviewed(&app, LIB, 1));
}

#[test]
fn should_not_reopen_for_a_dismissed_comment_or_one_outside_the_hunk() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    let mut dismissed = comment(LineSide::New, "Claude");
    dismissed.dismissed = true;
    add_comment(&mut app, MAIN, 11, dismissed);
    add_comment(&mut app, MAIN, 13, comment(LineSide::New, "user"));
    add_comment(&mut app, MAIN, 9, comment(LineSide::New, "user"));

    assert_eq!(app.reopen_commented_agent_hunks(), 0);
    assert!(is_marked(&app, MAIN, 0));
}

#[test]
fn should_reopen_when_a_range_comment_reaches_into_the_hunk() {
    let mut app = app();
    mark(&mut app, MAIN, 1, "Claude", "Imports");
    let mut ranged = comment(LineSide::New, "user");
    ranged.line_range = Some(crate::model::LineRange::new(38, 40));
    add_comment(&mut app, MAIN, 40, ranged);

    assert_eq!(app.reopen_commented_agent_hunks(), 1);
}

#[test]
fn should_reopen_commented_hunks_when_the_diff_is_loaded_with_a_session() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    add_comment(&mut app, MAIN, 12, comment(LineSide::New, "user"));
    let session = app.session.clone();

    let loaded = app_with_session(session);

    assert!(!is_marked(&loaded, MAIN, 0) && !is_reviewed(&loaded, MAIN, 0));
    assert!(loaded.dirty, "the reopened state is saved");
    assert_eq!(
        message(&loaded),
        "Reopened 1 agent-marked hunk that has a comment"
    );
}

#[test]
fn should_reopen_after_an_external_merge_brings_the_mark_or_the_comment() {
    let mut app = app();
    add_comment(&mut app, MAIN, 11, comment(LineSide::New, "user"));
    let base = app.session.clone();
    let mut latest = base.clone();
    for (path, hunk) in [(MAIN, 0), (MAIN, 1)] {
        let key = key_of(&app, path, hunk);
        latest.mark_hunks_by_agent(&PathBuf::from(path), [key], "Claude", "Imports");
    }
    let before = app.agent_marks_snapshot();

    App::merge_external_session_changes(&mut app.session, &base, &latest);
    app.rebuild_after_external_merge(&before);

    assert!(!is_marked(&app, MAIN, 0), "the comment wins");
    assert!(is_marked(&app, MAIN, 1));
    assert_eq!(
        message(&app),
        "Claude marked 1 hunk reviewed \u{00b7} :marks lists them"
    );
}

#[test]
fn should_reopen_a_marked_hunk_when_the_reviewer_saves_a_comment_on_it() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    let idx = file_idx(&app, MAIN);
    app.reveal_reviewed_hunk(idx, 0);
    app.rebuild_annotations();
    app.diff_state.cursor_line = app
        .line_annotations
        .iter()
        .position(|annotation| {
            matches!(
                annotation,
                AnnotatedLine::DiffLine {
                    file_idx, hunk_idx: 0, ..
                } if *file_idx == idx
            )
        })
        .expect("a line of the revealed hunk");
    app.diff_state.current_file_idx = idx;
    app.enter_comment_mode(false, Some((11, LineSide::New)));
    app.comment_buffer = "this import is wrong".to_string();

    app.save_comment();

    assert!(!is_marked(&app, MAIN, 0) && !is_reviewed(&app, MAIN, 0));
    assert!(!message(&app).starts_with("Reopened"), "{}", message(&app));
}

// ---- marks arriving ------------------------------------------------------

fn arrive(app: &mut App, marks: &[(&str, usize, &str, &str)]) {
    let base = app.session.clone();
    let mut latest = base.clone();
    for (path, hunk, by, reason) in marks {
        let key = key_of(app, path, *hunk);
        latest.mark_hunks_by_agent(&PathBuf::from(*path), [key], by, reason);
    }
    let before = app.agent_marks_snapshot();
    App::merge_external_session_changes(&mut app.session, &base, &latest);
    app.rebuild_after_external_merge(&before);
}

#[test]
fn should_say_who_marked_how_many_hunks_when_marks_arrive() {
    let mut app = app();

    arrive(
        &mut app,
        &[
            (MAIN, 0, "Claude", "Imports"),
            (LIB, 0, "Claude", "Formatting"),
        ],
    );

    assert_eq!(
        message(&app),
        "Claude marked 2 hunks reviewed \u{00b7} :marks lists them"
    );
}

#[test]
fn should_say_agents_when_several_agents_marked_hunks() {
    let mut app = app();

    arrive(
        &mut app,
        &[
            (MAIN, 0, "Claude", "Imports"),
            (MAIN, 1, "Reviewer-bot", "Imports"),
        ],
    );

    assert_eq!(
        message(&app),
        "Agents marked 2 hunks reviewed \u{00b7} :marks lists them"
    );
}

#[test]
fn should_not_announce_marks_that_were_already_there() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    app.message = None;

    arrive(&mut app, &[(MAIN, 0, "Claude", "Imports")]);

    assert_eq!(message(&app), "");
}

#[test]
fn should_keep_the_cursor_valid_when_marks_collapse_the_hunks_around_it() {
    let mut app = app();
    let main = file_idx(&app, MAIN);
    // the cursor sits on a line of the last hunk, with two hunks above it
    let last_line = app
        .line_annotations
        .iter()
        .rposition(|annotation| {
            matches!(
                annotation,
                AnnotatedLine::DiffLine { file_idx, hunk_idx: 2, .. } if *file_idx == main
            )
        })
        .expect("a line of the last hunk");
    app.diff_state.cursor_line = last_line;
    app.diff_state.scroll_offset = last_line.saturating_sub(2);
    let rows_before = app.line_annotations.len();

    arrive(
        &mut app,
        &[
            (MAIN, 0, "Claude", "Imports"),
            (MAIN, 1, "Claude", "Imports"),
            (MAIN, 2, "Claude", "Imports"),
        ],
    );

    assert!(app.line_annotations.len() < rows_before, "hunks collapsed");
    assert!(app.diff_state.cursor_line < app.line_annotations.len());
    assert!(app.diff_state.scroll_offset <= app.diff_state.cursor_line);
    assert!(app.diff_state.cursor_line <= app.max_cursor_line());
    // the cursor stayed with the content it was on: its file's rows
    assert_eq!(app.diff_state.current_file_idx, main);
}

#[test]
fn should_keep_the_cursor_on_its_row_when_the_marked_hunk_is_below_it() {
    let mut app = app();
    let main = file_idx(&app, MAIN);
    let header = app.hunk_header_line(main, 0).expect("header");
    app.diff_state.cursor_line = header;

    arrive(&mut app, &[(MAIN, 2, "Claude", "Imports")]);

    assert_eq!(
        app.hunk_header_line(main, 0),
        Some(app.diff_state.cursor_line)
    );
}

// ---- `:marks` popup --------------------------------------------------------

#[test]
fn should_name_the_command_and_have_no_default_key() {
    assert_eq!(Action::from_command("marks"), Some(Action::AgentMarks));
    assert_eq!(Action::from_name("agent-marks"), Some(Action::AgentMarks));
    assert_eq!(
        Action::from_name("unmark-agent-marks"),
        Some(Action::UnmarkAgentMarks)
    );
}

fn app_with_batches() -> App {
    let mut app = app();
    mark(&mut app, LIB, 1, "Claude", "Imports");
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    mark(&mut app, MAIN, 2, "Claude", "Imports");
    mark(&mut app, MAIN, 1, "Claude", "Formatting");
    // a mark for a hunk the diff on screen does not contain, same batch
    app.session
        .add_file(PathBuf::from("src/elsewhere.rs"), FileStatus::Modified, 1);
    app.session.mark_hunks_by_agent(
        &PathBuf::from("src/elsewhere.rs"),
        ["elsewhere".to_string()],
        "Claude",
        "Imports",
    );
    app
}

#[test]
fn should_list_batches_with_counts_and_the_hunks_in_diff_order() {
    let mut app = app_with_batches();

    app.enter_agent_marks_mode();

    assert_eq!(app.input_mode, InputMode::AgentMarks);
    assert_eq!(
        rows(&app),
        vec![
            "Claude \u{00b7} Imports   4 hunks \u{00b7} 3 files",
            // a pure removal shows its old-side start
            "  src/lib.rs:30",
            "  src/main.rs:10",
            "  src/main.rs:70",
            "  1 more not in this view",
            "Claude \u{00b7} Formatting   1 hunk \u{00b7} 1 file",
            "  src/main.rs:40",
        ]
    );
}

#[test]
fn should_order_batches_by_first_appearance_in_the_diff() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    mark(&mut app, LIB, 0, "Claude", "Formatting");

    app.enter_agent_marks_mode();

    // src/lib.rs comes first in the diff, so its batch does
    assert!(rows(&app)[0].starts_with("Claude \u{00b7} Formatting"));
}

#[test]
fn should_draw_the_popup_with_its_title_and_an_empty_state() {
    let mut app = app();
    app.enter_agent_marks_mode();
    let shown = screen(&mut app);
    assert!(shown.contains("Agent marks: 0 hunks"), "{shown}");
    assert!(shown.contains("No hunks marked by an agent"));

    mark(&mut app, MAIN, 0, "Claude", "Imports");
    app.enter_agent_marks_mode();
    let shown = screen(&mut app);
    assert!(shown.contains("Agent marks: 1 hunk "), "{shown}");
    assert!(shown.contains("Claude \u{00b7} Imports   1 hunk \u{00b7} 1 file"));
    assert!(shown.contains("src/main.rs:10"));
}

#[test]
fn should_scroll_a_list_longer_than_the_popup() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    let mut files = Vec::new();
    for i in 0..60 {
        files.push(file(
            &format!("src/gen{i:02}.rs"),
            vec![added_hunk(&format!("gen{i}"), 1)],
        ));
    }
    let mut session = new_session();
    for file in &files {
        session.add_diff_file(file);
    }
    app.session = session;
    app.diff_files.extend(files);
    for idx in 0..60 {
        let path = format!("src/gen{idx:02}.rs");
        let file = app
            .diff_files
            .iter()
            .find(|file| file.display_path() == &PathBuf::from(&path))
            .expect("file");
        let key = file.hunk_review_key(0).expect("hunk");
        app.session
            .mark_hunks_by_agent(&PathBuf::from(&path), [key], "Claude", "Imports");
    }
    app.rebuild_annotations();
    app.enter_agent_marks_mode();
    let last = rows(&app).len() - 1;

    for _ in 0..last {
        key(&mut app, 'j');
    }
    let shown = screen(&mut app);

    assert_eq!(app.agent_marks.selected(), last);
    assert!(shown.contains("src/gen59.rs:1"), "{shown}");
    assert!(!shown.contains("src/gen00.rs:1"));
}

#[test]
fn should_move_with_j_k_and_arrows_and_close_with_esc_or_q() {
    let mut app = app_with_batches();
    app.enter_agent_marks_mode();

    key(&mut app, 'j');
    key(&mut app, 'j');
    assert_eq!(app.agent_marks.selected(), 2);
    press(&mut app, KeyCode::Up);
    key(&mut app, 'k');
    assert_eq!(app.agent_marks.selected(), 0);
    key(&mut app, 'k');
    assert_eq!(app.agent_marks.selected(), 0, "clamps at the top");

    press(&mut app, KeyCode::Esc);
    assert_eq!(app.input_mode, InputMode::Normal);
    app.enter_agent_marks_mode();
    key(&mut app, 'q');
    assert_eq!(app.input_mode, InputMode::Normal);
    assert!(!app.should_quit);
}

#[test]
fn should_unmark_a_whole_batch_with_x_including_marks_outside_the_view() {
    let mut app = app_with_batches();
    app.enter_agent_marks_mode();
    app.agent_marks.select(0);

    key(&mut app, 'x');

    assert_eq!(message(&app), "Unmarked 4 hunks (Claude: Imports)");
    assert_eq!(app.input_mode, InputMode::AgentMarks, "stays open");
    assert_eq!(
        rows(&app),
        vec![
            "Claude \u{00b7} Formatting   1 hunk \u{00b7} 1 file",
            "  src/main.rs:40",
        ]
    );
    assert_eq!(app.agent_marks.selected(), 0, "on the batch that moved up");
    assert!(!is_reviewed(&app, MAIN, 0) && !is_reviewed(&app, LIB, 1));
    assert!(is_marked(&app, MAIN, 1));
    assert!(app.dirty);
    assert_eq!(app.session.agent_marked_hunk_count(), 1);
}

#[test]
fn should_unmark_one_hunk_with_x_and_keep_the_reviewers_marks() {
    let mut app = app_with_batches();
    user_mark(&mut app, LIB, 0);
    app.enter_agent_marks_mode();
    select_row(&mut app, "  src/main.rs:10");

    key(&mut app, 'x');

    assert_eq!(message(&app), "Unmarked src/main.rs:10 (Claude: Imports)");
    assert!(!is_reviewed(&app, MAIN, 0));
    assert!(is_marked(&app, MAIN, 2), "the rest of the batch stays");
    assert!(
        is_reviewed(&app, LIB, 0),
        "a reviewer's own mark is not touched"
    );
    assert_eq!(
        rows(&app)[..4].to_vec(),
        vec![
            "Claude \u{00b7} Imports   3 hunks \u{00b7} 3 files",
            "  src/lib.rs:30",
            "  src/main.rs:70",
            "  1 more not in this view",
        ]
    );
    assert_eq!(
        app.agent_marks.selected(),
        2,
        "on the row that took its place"
    );
}

#[test]
fn should_not_unmark_from_the_not_in_view_row() {
    let mut app = app_with_batches();
    app.enter_agent_marks_mode();
    select_row(&mut app, "  1 more not in this view");

    key(&mut app, 'x');

    assert_eq!(app.session.agent_marked_hunk_count(), 5);
}

#[test]
fn should_jump_to_a_marked_hunk_and_reveal_it() {
    let mut app = app_with_batches();
    // main.rs has an open hunk, so it is not folded away as a whole file
    app.session.unmark_agent_hunks(Some("Formatting"));
    app.rebuild_annotations();
    let main = file_idx(&app, MAIN);
    assert!(app.should_collapse_hunk(main, 2));
    app.enter_agent_marks_mode();
    select_row(&mut app, "  src/main.rs:70");

    press(&mut app, KeyCode::Enter);

    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(app.focused_panel, FocusedPanel::Diff);
    assert!(!app.should_collapse_hunk(main, 2), "revealed");
    assert!(is_marked(&app, MAIN, 2), "the mark itself is unchanged");
    let header = app.hunk_header_line(main, 2).expect("header");
    assert_eq!(app.diff_state.cursor_line, header);
    assert_eq!(app.diff_state.current_file_idx, main);
    assert!(
        app.should_collapse_hunk(main, 0),
        "the other marked hunks stay folded"
    );
}

#[test]
fn should_jump_from_a_batch_header_to_its_first_listed_hunk() {
    let mut app = app_with_batches();
    app.enter_agent_marks_mode();
    app.agent_marks.select(0);

    press(&mut app, KeyCode::Enter);

    let lib = file_idx(&app, LIB);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(
        app.hunk_header_line(lib, 1),
        Some(app.diff_state.cursor_line)
    );
}

#[test]
fn should_warn_instead_of_jumping_when_a_batch_has_nothing_in_view() {
    let mut app = app_with_batches();
    // only the out-of-view mark is left in its batch
    app.session.unmark_agent_hunks(Some("Formatting"));
    for (path, hunk) in [(LIB, 1), (MAIN, 0), (MAIN, 2)] {
        let key = key_of(&app, path, hunk);
        app.session.unmark_agent_hunk(&PathBuf::from(path), &key);
    }
    app.rebuild_annotations();
    app.enter_agent_marks_mode();
    assert_eq!(
        rows(&app),
        vec![
            "Claude \u{00b7} Imports   1 hunk \u{00b7} 1 file",
            "  1 more not in this view"
        ]
    );

    press(&mut app, KeyCode::Enter);

    assert_eq!(app.input_mode, InputMode::AgentMarks);
    assert_eq!(message(&app), "None of that batch's hunks are in this view");
}

#[test]
fn should_pick_up_marks_that_arrive_while_the_popup_is_open() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    app.enter_agent_marks_mode();
    assert_eq!(rows(&app).len(), 2);

    arrive(&mut app, &[(MAIN, 1, "Claude", "Imports")]);

    assert_eq!(rows(&app).len(), 3);
    assert_eq!(app.input_mode, InputMode::AgentMarks);
}

#[test]
fn should_let_r_unmark_an_agent_marked_hunk() {
    let mut app = app();
    mark(&mut app, MAIN, 0, "Claude", "Imports");
    let idx = file_idx(&app, MAIN);
    app.diff_state.cursor_line = app.hunk_header_line(idx, 0).expect("header");

    app.toggle_hunk_reviewed();

    assert!(!is_reviewed(&app, MAIN, 0));
    assert!(!is_marked(&app, MAIN, 0));
}
