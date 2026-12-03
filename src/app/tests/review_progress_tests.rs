//! Hunk and line shares behind the file tree's progress title.

use crate::app::generated::ChangeProgress;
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

/// `a.rs`: hunks of 3 and 1 changed lines. `b.rs`: one hunk of 6.
fn two_files() -> App {
    app_with(vec![
        file("a.rs", vec![hunk("a0", 2, 1), hunk("a1", 1, 0)]),
        file("b.rs", vec![hunk("b0", 4, 2)]),
    ])
}

#[test]
fn should_start_with_nothing_reviewed() {
    let app = two_files();

    let progress = app.change_progress();

    assert_eq!(
        progress,
        ChangeProgress {
            hunks_reviewed: 0,
            hunks_total: 3,
            lines_reviewed: 0,
            lines_total: 10,
        }
    );
    assert_eq!(progress.hunk_percent(), Some(0));
    assert_eq!(progress.line_percent(), Some(0));
}

#[test]
fn should_count_every_hunk_of_a_reviewed_file() {
    let mut app = two_files();

    mark_file(&mut app, "b.rs");

    let progress = app.change_progress();
    assert_eq!((progress.hunks_reviewed, progress.lines_reviewed), (1, 6));
    assert_eq!(progress.hunk_percent(), Some(33));
    assert_eq!(progress.line_percent(), Some(60));
}

#[test]
fn should_count_a_hunk_marked_on_its_own() {
    let mut app = two_files();

    mark_hunk(&mut app, "a.rs", 0);

    let progress = app.change_progress();
    // Context lines are not counted: the hunk has 3 changed lines of 4.
    assert_eq!((progress.hunks_reviewed, progress.lines_reviewed), (1, 3));
    // The file is not reviewed, so the files fraction does not move.
    assert_eq!(app.review_progress(), (0, 2));
}

#[test]
fn should_not_count_a_hunk_twice_when_its_file_is_also_reviewed() {
    let mut app = two_files();

    mark_hunk(&mut app, "a.rs", 1);
    mark_file(&mut app, "a.rs");

    let progress = app.change_progress();
    assert_eq!((progress.hunks_reviewed, progress.lines_reviewed), (2, 4));
}

#[test]
fn should_round_down_so_only_a_finished_review_reads_100() {
    // 199 of 200 changed lines reviewed is 99.5%, which must not read 100%.
    let mut app = app_with(vec![
        file("big.rs", vec![hunk("big", 199, 0)]),
        file("one.rs", vec![hunk("one", 1, 0)]),
    ]);

    mark_file(&mut app, "big.rs");

    assert_eq!(app.change_progress().line_percent(), Some(99));
    mark_file(&mut app, "one.rs");
    assert_eq!(app.change_progress().line_percent(), Some(100));
}

#[test]
fn should_report_no_percent_when_the_diff_has_no_hunks() {
    let mut binary = file("logo.png", Vec::new());
    binary.is_binary = true;
    let app = app_with(vec![binary]);

    let progress = app.change_progress();

    assert_eq!(progress.hunk_percent(), None);
    assert_eq!(progress.line_percent(), None);
}

#[test]
fn should_scope_hunks_to_the_include_exclude_filters() {
    let mut app = two_files();
    mark_file(&mut app, "b.rs");

    app.begin_file_tree_prompt(FileTreePrompt::Include);
    for ch in "^a".chars() {
        app.file_tree_prompt_insert_char(ch);
    }
    app.commit_file_tree_prompt();

    let progress = app.change_progress();
    assert_eq!(
        (progress.hunks_reviewed, progress.hunks_total),
        (0, 2),
        "the filtered-out reviewed file must leave both halves"
    );
}
