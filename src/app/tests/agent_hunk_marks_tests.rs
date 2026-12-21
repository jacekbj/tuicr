//! Hunks an agent marked reviewed: the three-way merge of an external edit and
//! the carry-forward to a new PR head. The side map lives next to
//! `reviewed_hunks`, so both are checked together.

use crate::app::*;
use crate::model::{DiffFile, DiffHunk, DiffLine, HunkMark, LineOrigin};

const MAIN: &str = "src/main.rs";

fn session() -> ReviewSession {
    let mut session = ReviewSession::new(
        PathBuf::from("/repo"),
        "abc1234".to_string(),
        Some("main".to_string()),
        SessionDiffSource::WorkingTree,
    );
    session.add_file(PathBuf::from(MAIN), FileStatus::Modified, 0xabc);
    session
}

fn review(session: &ReviewSession) -> &FileReview {
    &session.files[&PathBuf::from(MAIN)]
}

fn agent_mark(session: &mut ReviewSession, key: &str, reason: &str) {
    session.mark_hunks_by_agent(&PathBuf::from(MAIN), [key.to_string()], "Claude", reason);
}

fn user_mark(session: &mut ReviewSession, key: &str) {
    session
        .get_file_mut(&PathBuf::from(MAIN))
        .unwrap()
        .toggle_hunk_reviewed(key.to_string());
}

fn mark_keys(session: &ReviewSession) -> Vec<(String, String)> {
    review(session)
        .agent_hunk_marks
        .iter()
        .map(|(key, mark)| (key.clone(), mark.reason.clone()))
        .collect()
}

#[test]
fn should_merge_an_external_agent_mark_with_its_reviewed_key() {
    let base = session();
    let mut current = base.clone();
    user_mark(&mut current, "local");
    let mut latest = base.clone();
    agent_mark(&mut latest, "external", "Imports");

    let changed = App::merge_external_session_changes(&mut current, &base, &latest);

    assert_eq!(changed, 1);
    assert_eq!(
        mark_keys(&current),
        vec![("external".to_string(), "Imports".to_string())]
    );
    assert!(current.is_hunk_reviewed(&PathBuf::from(MAIN), "external"));
    assert!(current.is_hunk_reviewed(&PathBuf::from(MAIN), "local"));
    assert!(
        current
            .agent_hunk_mark(&PathBuf::from(MAIN), "local")
            .is_none()
    );
}

#[test]
fn should_apply_an_external_agent_unmark_and_keep_a_local_mark() {
    let mut base = session();
    agent_mark(&mut base, "a", "Imports");
    let mut current = base.clone();
    user_mark(&mut current, "local");
    let mut latest = base.clone();
    latest
        .get_file_mut(&PathBuf::from(MAIN))
        .unwrap()
        .unmark_agent_hunks(None);

    let changed = App::merge_external_session_changes(&mut current, &base, &latest);

    assert_eq!(changed, 1);
    assert!(mark_keys(&current).is_empty());
    assert!(!current.is_hunk_reviewed(&PathBuf::from(MAIN), "a"));
    assert!(current.is_hunk_reviewed(&PathBuf::from(MAIN), "local"));
}

#[test]
fn should_keep_a_local_unmark_of_an_agent_mark_that_the_disk_still_holds() {
    let mut base = session();
    agent_mark(&mut base, "a", "Imports");
    let mut current = base.clone();
    // the reviewer pressed `R` on the agent's hunk
    user_mark(&mut current, "a");
    let latest = base.clone();

    let changed = App::merge_external_session_changes(&mut current, &base, &latest);

    assert_eq!(changed, 0);
    assert!(mark_keys(&current).is_empty());
    assert!(!current.is_hunk_reviewed(&PathBuf::from(MAIN), "a"));
}

#[test]
fn should_keep_the_reviewers_own_mark_when_an_agent_marks_the_same_hunk() {
    let base = session();
    let mut current = base.clone();
    user_mark(&mut current, "same");
    let mut latest = base.clone();
    agent_mark(&mut latest, "same", "Imports");

    App::merge_external_session_changes(&mut current, &base, &latest);

    assert!(current.is_hunk_reviewed(&PathBuf::from(MAIN), "same"));
    assert!(mark_keys(&current).is_empty());
}

#[test]
fn should_take_an_external_change_of_an_agent_marks_reason() {
    let mut base = session();
    agent_mark(&mut base, "a", "Imports");
    let mut current = base.clone();
    let mut latest = base.clone();
    latest
        .get_file_mut(&PathBuf::from(MAIN))
        .unwrap()
        .agent_hunk_marks
        .insert(
            "a".to_string(),
            HunkMark {
                by: "Claude".to_string(),
                reason: "Formatting".to_string(),
            },
        );

    let changed = App::merge_external_session_changes(&mut current, &base, &latest);

    assert_eq!(changed, 1);
    assert_eq!(
        mark_keys(&current),
        vec![("a".to_string(), "Formatting".to_string())]
    );
}

#[test]
fn should_prune_an_agent_mark_whose_key_is_not_reviewed_after_a_merge() {
    let base = session();
    let mut current = base.clone();
    let mut latest = base.clone();
    // a stale entry written by someone else: no reviewed key behind it
    latest
        .get_file_mut(&PathBuf::from(MAIN))
        .unwrap()
        .agent_hunk_marks
        .insert(
            "orphan".to_string(),
            HunkMark {
                by: "Claude".to_string(),
                reason: "Imports".to_string(),
            },
        );

    App::merge_external_session_changes(&mut current, &base, &latest);

    assert!(mark_keys(&current).is_empty());
}

fn diff_line(origin: LineOrigin, content: &str) -> DiffLine {
    DiffLine {
        origin,
        content: content.to_string(),
        raw_content: None,
        old_lineno: None,
        new_lineno: None,
        highlighted_spans: None,
        stage: None,
    }
}

fn hunk(tag: &str) -> DiffHunk {
    DiffHunk {
        header: format!("@@ {tag} @@"),
        lines: vec![
            diff_line(LineOrigin::Context, &format!("{tag} context")),
            diff_line(LineOrigin::Addition, &format!("{tag} new")),
        ],
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 2,
    }
}

fn diff_file(hunks: Vec<DiffHunk>) -> DiffFile {
    let content_hash = DiffFile::compute_content_hash(&hunks);
    DiffFile {
        old_path: None,
        new_path: Some(PathBuf::from(MAIN)),
        status: FileStatus::Modified,
        hunks,
        is_binary: false,
        is_too_large: false,
        is_commit_message: false,
        content_hash,
    }
}

#[test]
fn should_carry_the_agent_mark_of_a_hunk_that_survives_a_new_pr_head() {
    // given a file with three hunks, two marked by an agent and one by the reviewer
    let before = diff_file(vec![hunk("keep"), hunk("gone"), hunk("mine")]);
    let keys = before.hunk_review_keys();
    let mut previous = session();
    previous.add_diff_file(&before);
    let path = PathBuf::from(MAIN);
    previous.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");
    previous.mark_hunks_by_agent(&path, [keys[1].clone()], "Claude", "Formatting");
    previous
        .get_file_mut(&path)
        .unwrap()
        .toggle_hunk_reviewed(keys[2].clone());

    // when the new head drops the second hunk and adds another
    let after = diff_file(vec![hunk("keep"), hunk("mine"), hunk("fresh")]);
    let mut next = session();
    next.add_diff_file(&after);
    let carried =
        App::reviewed_state_carried_forward(&previous, next, std::slice::from_ref(&after), &[]);

    // then the surviving agent mark keeps its reason and the vanished one is gone
    let kept = carried.agent_hunk_mark(&path, &keys[0]).unwrap();
    assert_eq!(
        (kept.by.as_str(), kept.reason.as_str()),
        ("Claude", "Imports")
    );
    assert!(carried.is_hunk_reviewed(&path, &keys[0]));
    assert!(!carried.is_hunk_reviewed(&path, &keys[1]));
    assert!(carried.agent_hunk_mark(&path, &keys[1]).is_none());
    // and the reviewer's own mark carries without an agent entry
    assert!(carried.is_hunk_reviewed(&path, &keys[2]));
    assert!(carried.agent_hunk_mark(&path, &keys[2]).is_none());
    assert_eq!(carried.agent_marked_hunk_count(), 1);
}

fn guide(title: &str) -> crate::model::ReviewGuide {
    crate::model::ReviewGuide::new(
        "Claude",
        "",
        vec![crate::model::GuideStop {
            title: title.to_string(),
            note: String::new(),
            hunks: vec![crate::model::GuideHunk::parse(&format!("{MAIN}@k")).unwrap()],
        }],
    )
    .unwrap()
}

#[test]
fn should_take_a_guide_that_appears_changes_or_disappears_on_disk() {
    // appears
    let base = session();
    let mut current = base.clone();
    let mut latest = base.clone();
    latest.guide = Some(guide("First"));
    assert_eq!(
        App::merge_external_session_changes(&mut current, &base, &latest),
        1
    );
    assert_eq!(current.guide, Some(guide("First")));

    // changes
    let base = current.clone();
    let mut latest = base.clone();
    latest.guide = Some(guide("Second"));
    App::merge_external_session_changes(&mut current, &base, &latest);
    assert_eq!(current.guide, Some(guide("Second")));

    // disappears
    let base = current.clone();
    let mut latest = base.clone();
    latest.guide = None;
    App::merge_external_session_changes(&mut current, &base, &latest);
    assert_eq!(current.guide, None);

    // unchanged on disk: nothing to take
    let base = current.clone();
    let latest = base.clone();
    assert_eq!(
        App::merge_external_session_changes(&mut current, &base, &latest),
        0
    );
}

#[test]
fn should_carry_the_guide_to_a_new_pr_head() {
    let before = diff_file(vec![hunk("keep")]);
    let mut previous = session();
    previous.add_diff_file(&before);
    previous.guide = Some(guide("Logic"));

    let after = diff_file(vec![hunk("keep"), hunk("fresh")]);
    let mut next = session();
    next.add_diff_file(&after);
    let carried =
        App::reviewed_state_carried_forward(&previous, next, std::slice::from_ref(&after), &[]);

    assert_eq!(carried.guide, Some(guide("Logic")));
}
