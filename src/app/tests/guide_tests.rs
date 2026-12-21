//! The review guide in the TUI: the label after a guide hunk's header, `t` /
//! `T` walking the unreviewed guide hunks in the guide's order, the `:guide`
//! popup, and the message when a guide arrives.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use crate::app::*;
use crate::handler::handle_key;
use crate::input::Action;
use crate::model::{DiffFile, DiffHunk, DiffLine, GuideHunk, GuideStop, LineOrigin, ReviewGuide};
use crate::ui::guide_popup::row_text;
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

/// A hunk starting at line `start` with one added line. `tag` keeps its key
/// unique and names it in the header.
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

/// `src/lib.rs`: hunks at lines 5 and 30. `src/main.rs`: hunks at 10, 40
/// and 70. The diff shows `src/lib.rs` first.
fn diff() -> Vec<DiffFile> {
    vec![
        file(LIB, vec![added_hunk("lib-a", 5), added_hunk("lib-b", 30)]),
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

fn app() -> App {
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
        ReviewSession::new(
            PathBuf::from("/tmp"),
            "head".into(),
            Some("main".into()),
            SessionDiffSource::WorkingTree,
        ),
        DiffSource::WorkingTree,
        InputMode::Normal,
        Vec::new(),
        None,
        None,
    )
    .expect("build app")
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

/// A stop as `(title, note, hunks)`, each hunk as `(path, index in the file)`.
type StopSpec<'a> = (&'a str, &'a str, &'a [(&'a str, usize)]);

fn guide_of(app: &App, stops: &[StopSpec]) -> ReviewGuide {
    let stops = stops
        .iter()
        .map(|(title, note, hunks)| GuideStop {
            title: title.to_string(),
            note: note.to_string(),
            hunks: hunks
                .iter()
                .map(|(path, hunk)| GuideHunk {
                    path: PathBuf::from(path),
                    key: key_of(app, path, *hunk),
                })
                .collect(),
        })
        .collect();
    ReviewGuide::new("Claude", "Read the logic first.", stops).expect("valid guide")
}

fn set_guide(app: &mut App, guide: ReviewGuide) {
    app.session.guide = Some(guide);
    app.rebuild_annotations();
}

/// Guide order `main-b, lib-a, main-a, lib-b`, against the diff's `lib-a,
/// lib-b, main-a, main-b, main-c`. `main-c` is in no stop.
fn guided_app() -> App {
    let mut app = app();
    let guide = guide_of(
        &app,
        &[
            ("Logic", "The core of it.", &[(MAIN, 1), (LIB, 0)]),
            ("Wiring", "", &[(MAIN, 0), (LIB, 1)]),
        ],
    );
    set_guide(&mut app, guide);
    app
}

fn user_mark(app: &mut App, path: &str, hunk: usize) {
    let key = key_of(app, path, hunk);
    app.session
        .get_file_mut(&PathBuf::from(path))
        .expect("file")
        .toggle_hunk_reviewed(key);
    app.rebuild_annotations();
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

fn key(app: &mut App, c: char) {
    let modifiers = if c.is_ascii_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(app, KeyEvent::new(KeyCode::Char(c), modifiers));
}

fn press(app: &mut App, code: KeyCode) {
    handle_key(app, KeyEvent::new(code, KeyModifiers::NONE));
}

/// The `(path, hunk)` whose header the cursor is on.
fn cursor_hunk(app: &App) -> Option<(&'static str, usize)> {
    match app.line_annotations.get(app.diff_state.cursor_line)? {
        AnnotatedLine::HunkHeader { file_idx, hunk_idx } => {
            let path = if *file_idx == self::file_idx(app, LIB) {
                LIB
            } else {
                MAIN
            };
            Some((path, *hunk_idx))
        }
        _ => None,
    }
}

fn put_cursor_on(app: &mut App, path: &str, hunk: usize) {
    let idx = file_idx(app, path);
    app.diff_state.cursor_line = app.hunk_header_line(idx, hunk).expect("header");
    app.diff_state.current_file_idx = idx;
}

fn rows(app: &App) -> Vec<String> {
    app.guide.rows.iter().map(row_text).collect()
}

// ---- label -------------------------------------------------------------

#[test]
fn should_label_guide_hunk_headers_in_both_views() {
    for mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
        let mut app = guided_app();
        app.diff_view_mode = mode;

        let shown = screen(&mut app);

        let logic = screen_line_with(&shown, "main-b").expect("header drawn");
        assert!(
            logic.contains("@@ main-b \u{00b7} 1/2 Logic"),
            "{mode:?}: {logic}"
        );
        let wiring = screen_line_with(&shown, "lib-b").expect("header drawn");
        assert!(wiring.contains("\u{00b7} 2/2 Wiring"), "{mode:?}: {wiring}");
        let rest = screen_line_with(&shown, "main-c").expect("header drawn");
        assert!(!rest.contains("/2 "), "{mode:?}: {rest}");
    }
}

#[test]
fn should_show_the_agent_label_before_the_guide_label() {
    let mut app = guided_app();
    let key = key_of(&app, MAIN, 0);
    app.session
        .mark_hunks_by_agent(&PathBuf::from(MAIN), [key], "Claude", "Imports");
    app.rebuild_annotations();

    let shown = screen(&mut app);

    let header = screen_line_with(&shown, "main-a").expect("header drawn");
    assert!(
        header.contains(
            "\u{2713} @@ -10,2 +10,3 @@ main-a \u{00b7} Claude: Imports \u{00b7} 2/2 Wiring"
        ),
        "{header}"
    );
}

#[test]
fn should_cut_a_long_title_in_the_label() {
    let mut app = app();
    let title = "x".repeat(ReviewGuide::MAX_TITLE_CHARS);
    let guide = guide_of(&app, &[(&title, "", &[(MAIN, 0)])]);
    set_guide(&mut app, guide);

    let label = app
        .guide_hunk_label(file_idx(&app, MAIN), 0)
        .expect("label");

    let shown_title = label.strip_prefix(" \u{00b7} 1/1 ").expect("prefix");
    assert_eq!(shown_title.chars().count(), 40, "{label}");
    assert!(shown_title.ends_with('\u{2026}'));
}

// ---- `t` / `T` -----------------------------------------------------------

#[test]
fn should_walk_the_guide_in_its_order_across_files() {
    let mut app = guided_app();
    app.diff_state.cursor_line = 0;
    assert!(cursor_hunk(&app).is_none());

    let mut visited = Vec::new();
    let mut messages = Vec::new();
    for _ in 0..4 {
        key(&mut app, 't');
        visited.push(cursor_hunk(&app).expect("on a hunk header"));
        messages.push(message(&app));
    }

    assert_eq!(visited, vec![(MAIN, 1), (LIB, 0), (MAIN, 0), (LIB, 1)]);
    assert_eq!(
        messages,
        vec![
            "Stop 1/2 \u{00b7} Logic \u{00b7} hunk 1/2",
            "Stop 1/2 \u{00b7} Logic \u{00b7} hunk 2/2",
            "Stop 2/2 \u{00b7} Wiring \u{00b7} hunk 1/2",
            "Stop 2/2 \u{00b7} Wiring \u{00b7} hunk 2/2",
        ]
    );
    let last = app.diff_state.cursor_line;
    key(&mut app, 't');
    assert_eq!(message(&app), "No unreviewed guide hunks after this one");
    assert_eq!(app.diff_state.cursor_line, last, "the cursor stays");
}

#[test]
fn should_skip_a_reviewed_hunk_and_a_hunk_of_a_reviewed_file() {
    let mut app = guided_app();
    user_mark(&mut app, MAIN, 1);
    let lib = file_idx(&app, LIB);
    app.toggle_reviewed_for_file_idx(lib, false);
    app.diff_state.cursor_line = 0;

    key(&mut app, 't');

    assert_eq!(cursor_hunk(&app), Some((MAIN, 0)));
    assert_eq!(message(&app), "Stop 2/2 \u{00b7} Wiring \u{00b7} hunk 1/2");
    key(&mut app, 't');
    assert_eq!(message(&app), "No unreviewed guide hunks after this one");
    assert_eq!(cursor_hunk(&app), Some((MAIN, 0)));
}

#[test]
fn should_start_from_the_first_guide_hunk_when_the_cursor_is_on_no_guide_hunk() {
    let mut app = guided_app();
    put_cursor_on(&mut app, MAIN, 2);

    key(&mut app, 't');

    assert_eq!(cursor_hunk(&app), Some((MAIN, 1)));
}

#[test]
fn should_walk_backwards_with_capital_t() {
    let mut app = guided_app();
    app.diff_state.cursor_line = 0;

    let mut visited = Vec::new();
    for _ in 0..4 {
        key(&mut app, 'T');
        visited.push(cursor_hunk(&app).expect("on a hunk header"));
    }

    assert_eq!(visited, vec![(LIB, 1), (MAIN, 0), (LIB, 0), (MAIN, 1)]);
    let first = app.diff_state.cursor_line;
    key(&mut app, 'T');
    assert_eq!(message(&app), "No unreviewed guide hunks before this one");
    assert_eq!(app.diff_state.cursor_line, first, "the cursor stays");
}

#[test]
fn should_say_there_is_no_guide() {
    let mut app = app();
    let before = app.diff_state.cursor_line;

    key(&mut app, 't');
    assert_eq!(message(&app), "No guide in this review");
    key(&mut app, 'T');
    assert_eq!(message(&app), "No guide in this review");
    app.message = None;
    app.enter_guide_mode();
    assert_eq!(message(&app), "No guide in this review");

    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(app.diff_state.cursor_line, before);
}

// ---- `:guide` popup --------------------------------------------------------

#[test]
fn should_name_the_command_and_its_keys() {
    assert_eq!(Action::from_command("guide"), Some(Action::Guide));
    assert_eq!(
        Action::from_name("next-guide-hunk"),
        Some(Action::NextGuideHunk)
    );
    assert_eq!(
        Action::from_name("prev-guide-hunk"),
        Some(Action::PrevGuideHunk)
    );
}

#[test]
fn should_describe_each_kind_of_row() {
    let stop = |hunks, in_view, reviewed| GuideRow::Stop {
        index: 1,
        title: "Round state machine".into(),
        note: String::new(),
        hunks,
        in_view,
        reviewed,
        target: None,
    };
    assert_eq!(
        row_text(&stop(2, 2, 2)),
        "\u{2713} 2. Round state machine   2/2 reviewed"
    );
    assert_eq!(
        row_text(&stop(3, 3, 1)),
        "  2. Round state machine   1/3 reviewed"
    );
    assert_eq!(
        row_text(&stop(5, 3, 1)),
        "  2. Round state machine   1/3 reviewed \u{00b7} 2 not in this view"
    );
    assert_eq!(
        row_text(&stop(2, 0, 0)),
        "  2. Round state machine   0/0 reviewed \u{00b7} 2 not in this view"
    );
    let rest = |hunks, reviewed| GuideRow::Rest {
        hunks,
        reviewed,
        target: None,
    };
    assert_eq!(row_text(&rest(5, 1)), "  Not in the guide   1/5 reviewed");
    assert_eq!(
        row_text(&rest(2, 2)),
        "\u{2713} Not in the guide   2/2 reviewed"
    );
}

#[test]
fn should_list_the_stops_and_the_rest_and_draw_the_popup() {
    let mut app = guided_app();
    user_mark(&mut app, MAIN, 1);

    app.enter_guide_mode();

    assert_eq!(app.input_mode, InputMode::Guide);
    assert_eq!(
        rows(&app),
        vec![
            "  1. Logic   1/2 reviewed",
            "  2. Wiring   0/2 reviewed",
            "  Not in the guide   0/1 reviewed",
        ]
    );
    let shown = screen(&mut app);
    assert!(shown.contains("Guide by Claude: 2 stops"), "{shown}");
    assert!(shown.contains("Read the logic first."), "{shown}");
    assert!(shown.contains("The core of it."), "{shown}");

    key(&mut app, 'j');
    let shown = screen(&mut app);
    assert!(shown.contains("No note"), "{shown}");
    key(&mut app, 'j');
    let shown = screen(&mut app);
    assert!(shown.contains("] walks the unreviewed ones."), "{shown}");
    key(&mut app, 'j');
    assert_eq!(app.guide.selected(), 2, "clamps at the bottom");

    press(&mut app, KeyCode::Esc);
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn should_open_on_the_stop_under_the_cursor() {
    let mut app = guided_app();
    put_cursor_on(&mut app, LIB, 1);

    app.enter_guide_mode();

    assert_eq!(app.guide.selected(), 1);
}

#[test]
fn should_open_on_the_first_unfinished_stop_when_the_cursor_is_on_no_stop() {
    let mut app = guided_app();
    user_mark(&mut app, MAIN, 1);
    user_mark(&mut app, LIB, 0);
    app.diff_state.cursor_line = 0;

    app.enter_guide_mode();

    assert_eq!(app.guide.selected(), 1);
}

#[test]
fn should_jump_to_and_reveal_the_first_hunk_of_a_finished_stop() {
    let mut app = guided_app();
    user_mark(&mut app, MAIN, 1);
    user_mark(&mut app, LIB, 0);
    let main = file_idx(&app, MAIN);
    assert!(app.should_collapse_hunk(main, 1));
    app.enter_guide_mode();
    app.guide.select(0);

    press(&mut app, KeyCode::Enter);

    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(cursor_hunk(&app), Some((MAIN, 1)));
    assert!(!app.should_collapse_hunk(main, 1), "revealed");
    assert_eq!(app.focused_panel, FocusedPanel::Diff);
    assert_eq!(message(&app), "Stop 1/2 \u{00b7} Logic \u{00b7} hunk 1/2");
}

#[test]
fn should_jump_to_the_first_unreviewed_hunk_of_a_stop() {
    let mut app = guided_app();
    user_mark(&mut app, MAIN, 1);
    app.enter_guide_mode();
    app.guide.select(0);

    press(&mut app, KeyCode::Enter);

    assert_eq!(cursor_hunk(&app), Some((LIB, 0)));
    assert_eq!(message(&app), "Stop 1/2 \u{00b7} Logic \u{00b7} hunk 2/2");
}

#[test]
fn should_warn_and_stay_open_when_a_stop_has_nothing_in_view() {
    let mut app = app();
    let mut guide_stops = vec![GuideStop {
        title: "Gone".into(),
        note: String::new(),
        hunks: vec![GuideHunk {
            path: PathBuf::from(MAIN),
            key: "not-in-this-diff".into(),
        }],
    }];
    guide_stops.insert(
        0,
        GuideStop {
            title: "Here".into(),
            note: String::new(),
            hunks: vec![GuideHunk {
                path: PathBuf::from(MAIN),
                key: key_of(&app, MAIN, 0),
            }],
        },
    );
    set_guide(
        &mut app,
        ReviewGuide::new("Claude", "", guide_stops).expect("valid guide"),
    );
    app.enter_guide_mode();
    assert_eq!(
        rows(&app)[1],
        "  2. Gone   0/0 reviewed \u{00b7} 1 not in this view"
    );
    app.guide.select(1);

    press(&mut app, KeyCode::Enter);

    assert_eq!(app.input_mode, InputMode::Guide);
    assert_eq!(message(&app), "None of that stop's hunks are in this view");
}

// ---- a guide arriving --------------------------------------------------

fn arrive(app: &mut App, guide: Option<ReviewGuide>) {
    let base = app.session.clone();
    let mut latest = base.clone();
    latest.guide = guide;
    let marks = app.agent_marks_snapshot();
    let before = app.session.guide.clone();
    App::merge_external_session_changes(&mut app.session, &base, &latest);
    app.rebuild_after_external_merge(&marks);
    app.note_guide_change(before.as_ref());
}

#[test]
fn should_announce_a_guide_that_arrives_and_one_that_goes() {
    let mut app = app();
    let guide = guide_of(
        &app,
        &[("Logic", "", &[(MAIN, 1)]), ("Wiring", "", &[(LIB, 0)])],
    );

    arrive(&mut app, Some(guide));

    assert_eq!(
        message(&app),
        "Claude wrote a guide: 2 stops \u{00b7} :guide opens it"
    );
    assert_eq!(
        app.guide_hunk_label(file_idx(&app, MAIN), 1).as_deref(),
        Some(" \u{00b7} 1/2 Logic")
    );

    app.enter_guide_mode();
    arrive(&mut app, None);

    assert_eq!(message(&app), "The guide was removed");
    assert_eq!(app.input_mode, InputMode::Normal, "the popup closed");
}

#[test]
fn should_refresh_the_open_popup_when_the_guide_changes() {
    let mut app = guided_app();
    app.enter_guide_mode();
    app.guide.select(2);
    let one_stop = guide_of(&app, &[("Only", "", &[(MAIN, 0)])]);

    arrive(&mut app, Some(one_stop));

    assert_eq!(app.input_mode, InputMode::Guide);
    assert_eq!(rows(&app)[0], "  1. Only   0/1 reviewed");
    assert_eq!(app.guide.selected(), 1, "clamped to the last row");
    assert_eq!(
        message(&app),
        "Claude wrote a guide: 1 stop \u{00b7} :guide opens it"
    );
}
