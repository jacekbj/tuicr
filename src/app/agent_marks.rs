//! Hunks an agent marked reviewed (`tuicr review mark`): the label on the
//! hunk, the rule that a comment reopens it, the message when marks arrive,
//! and the `:marks` popup that lists them in batches.
//!
//! An agent's mark is the hunk's key in `FileReview::reviewed_hunks` plus an
//! entry in `FileReview::agent_hunk_marks`, so the hunk collapses, counts and
//! unmarks with `R` like one the reviewer marked.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::model::review::{AgentUnmark, HunkMark};

/// Longest label (`by: reason`) drawn after a hunk header, in characters.
const LABEL_MAX_CHARS: usize = 60;
/// Longest reason drawn in a collapsed file header's hint.
const HINT_REASON_MAX_CHARS: usize = 40;

/// Every agent mark of a session by `(path, hunk key)`, taken before an
/// external merge to tell afterwards which marks arrived.
pub(in crate::app) type AgentMarkSnapshot = BTreeMap<(PathBuf, String), HunkMark>;

pub(in crate::app) fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

fn hunks_phrase(count: usize) -> String {
    if count == 1 {
        "1 hunk".to_string()
    } else {
        format!("{count} hunks")
    }
}

impl App {
    // ---- label ---------------------------------------------------------

    /// The agent's mark on a hunk of the loaded diff.
    pub fn agent_hunk_mark_at(&self, file_idx: usize, hunk_idx: usize) -> Option<&HunkMark> {
        let file = self.diff_files.get(file_idx)?;
        let review = self.session.files.get(file.display_path())?;
        // The common case (no agent marks in the file) skips the key hashing.
        if review.agent_hunk_marks.is_empty() {
            return None;
        }
        let keys = self.hunk_review_keys_of(file);
        review.agent_mark(keys.get(hunk_idx)?)
    }

    /// ` · Claude: Imports`, drawn dimmed after the header of an agent-marked
    /// hunk. Long labels are cut so the header keeps to one row.
    pub fn agent_hunk_label(&self, file_idx: usize, hunk_idx: usize) -> Option<String> {
        let mark = self.agent_hunk_mark_at(file_idx, hunk_idx)?;
        Some(format!(
            " \u{00b7} {}",
            truncate_chars(&format!("{}: {}", mark.by, mark.reason), LABEL_MAX_CHARS)
        ))
    }

    /// The hint on a collapsed file header whose file reads reviewed only
    /// because all its hunks are marked, at least one by an agent:
    /// `agent: Imports` when the agent marks share a reason, else
    /// `agent: 3 hunks`.
    pub fn collapsed_file_agent_hint(&self, file_idx: usize) -> Option<String> {
        let file = self.diff_files.get(file_idx)?;
        let review = self.session.files.get(file.display_path())?;
        if review.agent_hunk_marks.is_empty()
            || !self.should_collapse_file(file_idx)
            || review.is_reviewed_for(self.file_review_key(file))
        {
            return None;
        }
        let keys = self.hunk_review_keys_of(file);
        if keys.is_empty() || !keys.iter().all(|key| review.reviewed_hunks.contains(key)) {
            return None;
        }
        let marks: Vec<&HunkMark> = keys
            .iter()
            .filter_map(|key| review.agent_mark(key))
            .collect();
        let first = marks.first()?;
        Some(if marks.iter().all(|mark| mark.reason == first.reason) {
            format!(
                "agent: {}",
                truncate_chars(&first.reason, HINT_REASON_MAX_CHARS)
            )
        } else {
            format!("agent: {}", hunks_phrase(marks.len()))
        })
    }

    // ---- a comment reopens an agent-marked hunk -------------------------

    /// Remove the agent marks from hunks of the loaded diff that carry a live
    /// local line comment. The reviewer's own marks are never touched.
    /// Returns how many hunks were reopened; the session is marked dirty.
    pub(in crate::app) fn reopen_commented_agent_hunks(&mut self) -> usize {
        if self.session.agent_marked_hunk_count() == 0 {
            return 0;
        }
        let mut reopen: Vec<(PathBuf, String)> = Vec::new();
        for file in &self.diff_files {
            let Some(review) = self.session.files.get(file.display_path()) else {
                continue;
            };
            if review.agent_hunk_marks.is_empty() || review.line_comments.is_empty() {
                continue;
            }
            let keys = self.hunk_review_keys_of(file);
            for (hunk, key) in file.hunks.iter().zip(keys.iter()) {
                if review.agent_hunk_marks.contains_key(key)
                    && review.hunk_live_comment_count(hunk) > 0
                {
                    reopen.push((file.display_path().clone(), key.clone()));
                }
            }
        }
        for (path, key) in &reopen {
            if let Some(review) = self.session.files.get_mut(path) {
                review.unmark_hunk(key);
            }
        }
        if !reopen.is_empty() {
            self.dirty = true;
        }
        reopen.len()
    }

    /// [`Self::reopen_commented_agent_hunks`] at a point the reviewer did not
    /// ask for it (a load, a reload, an external merge): say so.
    pub(in crate::app) fn reopen_commented_agent_hunks_with_notice(&mut self) {
        let reopened = self.reopen_commented_agent_hunks();
        // A comment being saved is the reviewer's own keystroke.
        if reopened > 0 && self.input_mode != InputMode::Comment {
            self.set_message(if reopened == 1 {
                "Reopened 1 agent-marked hunk that has a comment".to_string()
            } else {
                format!("Reopened {reopened} agent-marked hunks that have comments")
            });
        }
    }

    // ---- marks arriving from outside ------------------------------------

    pub(in crate::app) fn agent_marks_snapshot(&self) -> AgentMarkSnapshot {
        self.session
            .agent_hunk_marks()
            .into_iter()
            .map(|(path, key, mark)| ((path.clone(), key.clone()), mark.clone()))
            .collect()
    }

    /// Rebuild the rows after an external merge (`before` is the marks held
    /// ahead of it), keeping the cursor on what it was on when marks came or
    /// went and hunks collapsed or opened around it, and tell the reviewer
    /// about marks that arrived.
    pub(in crate::app) fn rebuild_after_external_merge(&mut self, before: &AgentMarkSnapshot) {
        if self.agent_marks_snapshot() == *before {
            self.rebuild_annotations();
            return;
        }
        self.rebuild_annotations_keeping_cursor(None);
        // After the rebuild: a mark reopened by a comment did not arrive.
        let after = self.agent_marks_snapshot();
        let arrived: Vec<&HunkMark> = after
            .iter()
            .filter(|(key, mark)| before.get(*key) != Some(*mark))
            .map(|(_, mark)| mark)
            .collect();
        if self.input_mode == InputMode::AgentMarks {
            self.refresh_agent_marks_rows();
        }
        let Some(first) = arrived.first() else {
            return;
        };
        let who = if arrived.iter().all(|mark| mark.by == first.by) {
            first.by.clone()
        } else {
            "Agents".to_string()
        };
        self.set_message(format!(
            "{who} marked {} reviewed \u{00b7} :marks lists them",
            hunks_phrase(arrived.len())
        ));
    }

    // ---- `:marks` popup --------------------------------------------------

    pub fn enter_agent_marks_mode(&mut self) {
        self.agent_marks.rows = self.build_agent_marks_rows();
        self.agent_marks.list_state = ratatui::widgets::ListState::default();
        self.agent_marks.select(0);
        self.input_mode = InputMode::AgentMarks;
    }

    pub fn exit_agent_marks_mode(&mut self) {
        self.input_mode = InputMode::Normal;
        self.agent_marks = AgentMarksState::default();
    }

    /// Rows of the popup: a header per batch (the marks of one agent with one
    /// reason, counted over the whole session), then a row for each of its
    /// hunks that the loaded diff contains, in diff order, then a count of
    /// those it does not. Batches are in order of first appearance in the
    /// diff; a batch with nothing in the diff comes last.
    pub fn build_agent_marks_rows(&self) -> Vec<AgentMarksRow> {
        struct Batch {
            by: String,
            reason: String,
            hunks: usize,
            files: BTreeSet<PathBuf>,
            listed: Vec<(PathBuf, String, u32)>,
        }
        let mut batches: Vec<Batch> = Vec::new();
        let batch_of = |batches: &mut Vec<Batch>, mark: &HunkMark| -> usize {
            if let Some(idx) = batches
                .iter()
                .position(|batch| batch.by == mark.by && batch.reason == mark.reason)
            {
                return idx;
            }
            batches.push(Batch {
                by: mark.by.clone(),
                reason: mark.reason.clone(),
                hunks: 0,
                files: BTreeSet::new(),
                listed: Vec::new(),
            });
            batches.len() - 1
        };

        for file in &self.diff_files {
            let Some(review) = self.session.files.get(file.display_path()) else {
                continue;
            };
            if review.agent_hunk_marks.is_empty() || file.is_commit_message {
                continue;
            }
            let keys = self.hunk_review_keys_of(file);
            for (hunk, key) in file.hunks.iter().zip(keys.iter()) {
                if let Some(mark) = review.agent_mark(key) {
                    let line = if hunk.new_count == 0 {
                        hunk.old_start
                    } else {
                        hunk.new_start
                    };
                    let idx = batch_of(&mut batches, mark);
                    batches[idx]
                        .listed
                        .push((file.display_path().clone(), key.clone(), line));
                }
            }
        }
        for (path, _, mark) in self.session.agent_hunk_marks() {
            let idx = batch_of(&mut batches, mark);
            batches[idx].hunks += 1;
            batches[idx].files.insert(path.clone());
        }

        let mut rows = Vec::new();
        for batch in batches {
            let not_in_view = batch.hunks.saturating_sub(batch.listed.len());
            rows.push(AgentMarksRow::Batch {
                by: batch.by.clone(),
                reason: batch.reason.clone(),
                hunks: batch.hunks,
                files: batch.files.len(),
            });
            for (path, key, line) in batch.listed {
                rows.push(AgentMarksRow::Hunk {
                    path,
                    key,
                    line,
                    by: batch.by.clone(),
                    reason: batch.reason.clone(),
                });
            }
            if not_in_view > 0 {
                rows.push(AgentMarksRow::NotInView { count: not_in_view });
            }
        }
        rows
    }

    /// Rebuild the rows, keeping the selection on the same index where it
    /// still exists.
    fn refresh_agent_marks_rows(&mut self) {
        self.agent_marks.rows = self.build_agent_marks_rows();
        let last = self.agent_marks.rows.len().saturating_sub(1);
        let selected = self.agent_marks.selected().min(last);
        self.agent_marks.select(selected);
    }

    /// Move the highlighted row. Clamps rather than wraps.
    pub fn move_agent_marks_selection(&mut self, delta: isize) {
        let len = self.agent_marks.rows.len();
        if len == 0 {
            return;
        }
        let next = (self.agent_marks.selected() as isize + delta).clamp(0, len as isize - 1);
        self.agent_marks.select(next as usize);
    }

    /// `Enter`: jump to the selected hunk, or to the first hunk of the
    /// selected batch that the diff contains, and close the popup.
    pub fn confirm_agent_marks(&mut self) {
        let selected = self.agent_marks.selected();
        let target = match self.agent_marks.rows.get(selected) {
            Some(AgentMarksRow::Hunk { path, key, .. }) => Some((path.clone(), key.clone())),
            Some(AgentMarksRow::Batch { .. }) => match self.agent_marks.rows.get(selected + 1) {
                Some(AgentMarksRow::Hunk { path, key, .. }) => Some((path.clone(), key.clone())),
                _ => {
                    self.set_warning("None of that batch's hunks are in this view");
                    return;
                }
            },
            _ => return,
        };
        if let Some((path, key)) = target {
            self.jump_to_marked_hunk(&path, &key);
        }
    }

    /// Put the cursor on the header of a hunk, revealing it the way a
    /// `:summary` jump does (its file, and the hunk when it is folded), then
    /// close the popup. Returns whether it got there.
    fn jump_to_marked_hunk(&mut self, path: &PathBuf, key: &str) -> bool {
        if !self
            .diff_files
            .iter()
            .any(|file| file.display_path() == path)
        {
            self.set_warning(format!("{} is no longer in the diff", path.display()));
            return false;
        }
        let Some((file_idx, hunk_idx)) = self.locate_hunk(path, key) else {
            self.set_warning("That hunk is no longer in the diff");
            return false;
        };
        if !self.jump_to_hunk_revealing(file_idx, hunk_idx) {
            return false;
        }
        self.exit_agent_marks_mode();
        true
    }

    /// The `(file_idx, hunk_idx)` in `diff_files` of the hunk with this
    /// display path and review key.
    pub(in crate::app) fn locate_hunk(&self, path: &PathBuf, key: &str) -> Option<(usize, usize)> {
        let file_idx = self
            .diff_files
            .iter()
            .position(|file| file.display_path() == path)?;
        let hunk_idx = self
            .hunk_review_keys_of(&self.diff_files[file_idx])
            .iter()
            .position(|candidate| candidate == key)?;
        Some((file_idx, hunk_idx))
    }

    /// Put the cursor on the header of a hunk, revealing it the way a
    /// `:summary` jump does (its file, and the hunk when it is folded). It
    /// leaves single-file view. When the hunk stays hidden (by the diff or
    /// the filters) the view is put back, a warning is set and it returns
    /// false. It closes no popup.
    pub(in crate::app) fn jump_to_hunk_revealing(
        &mut self,
        file_idx: usize,
        hunk_idx: usize,
    ) -> bool {
        let previous_file_idx = self.diff_state.current_file_idx;
        let previous_single_file_view = self.is_single_file_view;
        let previous_revealed_file = self.revealed_reviewed_file.clone();
        let previous_revealed_hunk = self.revealed_reviewed_hunk.clone();

        self.is_single_file_view = false;
        self.revealed_reviewed_file = None;
        self.revealed_reviewed_hunk = None;
        self.diff_state.current_file_idx = file_idx;
        if self.file_idx_passes_filter(file_idx) {
            self.reveal_file_if_collapsed(file_idx);
        } else {
            self.reveal_reviewed_file(file_idx);
        }
        if self.is_hunk_reviewed(file_idx, hunk_idx) {
            self.reveal_reviewed_hunk(file_idx, hunk_idx);
        }
        self.rebuild_annotations();

        let Some(header) = self.hunk_header_line(file_idx, hunk_idx) else {
            self.diff_state.current_file_idx = previous_file_idx;
            self.is_single_file_view = previous_single_file_view;
            self.revealed_reviewed_file = previous_revealed_file;
            self.revealed_reviewed_hunk = previous_revealed_hunk;
            self.rebuild_annotations();
            self.set_warning("That hunk is hidden by the current diff or filters");
            return false;
        };
        self.move_cursor_to_annotation(header);
        self.center_cursor();
        self.focused_panel = FocusedPanel::Diff;
        true
    }

    /// `x`: unmark the selected batch (every mark with its `by` and `reason`,
    /// the ones outside this view too) or the selected hunk. The popup stays
    /// open.
    pub fn unmark_selected_agent_marks(&mut self) {
        match self
            .agent_marks
            .rows
            .get(self.agent_marks.selected())
            .cloned()
        {
            Some(AgentMarksRow::Batch { by, reason, .. }) => {
                let removed = self.session.unmark_agent_batch(&by, &reason);
                if removed == 0 {
                    self.refresh_agent_marks_rows();
                    self.set_warning("That batch is no longer marked");
                    return;
                }
                self.finish_agent_unmark(format!(
                    "Unmarked {} ({by}: {reason})",
                    hunks_phrase(removed)
                ));
            }
            Some(AgentMarksRow::Hunk {
                path,
                key,
                line,
                by,
                reason,
            }) => match self.session.unmark_agent_hunk(&path, &key) {
                AgentUnmark::Removed => self.finish_agent_unmark(format!(
                    "Unmarked {}:{line} ({by}: {reason})",
                    path.display()
                )),
                _ => {
                    self.refresh_agent_marks_rows();
                    self.set_warning("That hunk is no longer marked by an agent");
                }
            },
            _ => self.set_warning("Select a batch or a marked hunk to unmark it"),
        }
    }

    fn finish_agent_unmark(&mut self, message: String) {
        self.dirty = true;
        self.refresh_agent_marks_rows();
        self.rebuild_annotations_keeping_cursor(None);
        self.set_message(message);
    }
}
