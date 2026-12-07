//! Folding and hiding remote PR comments by author (`comment_authors`).
//!
//! The display policy itself lives in
//! [`crate::forge::remote_comments::RemoteCommentDisplay`]; this module holds
//! the App side: applying the config, `za` / `zR` / `zM`, the
//! `:set hiddenauthors` toggle, the status-bar count, and keeping the cursor
//! on the same row while rows above it appear or disappear.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::forge::remote_comments::{
    AuthorDisplayMode, FoldRefusal, FoldSubject, FoldSurface, normalize_login,
};

/// A remote comment `za` can fold, by index into the app's fetched lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FoldTarget {
    Thread {
        thread_idx: usize,
        comment_idx: usize,
    },
    Summary {
        summary_idx: usize,
    },
    Issue {
        comment_idx: usize,
    },
}

impl FoldTarget {
    /// The annotation every row of this comment carries.
    fn annotation(self) -> AnnotatedLine {
        match self {
            FoldTarget::Thread {
                thread_idx,
                comment_idx,
            } => AnnotatedLine::RemoteThreadLine {
                thread_idx,
                comment_idx,
            },
            FoldTarget::Summary { summary_idx } => {
                AnnotatedLine::RemoteReviewSummaryLine { summary_idx }
            }
            FoldTarget::Issue { comment_idx } => AnnotatedLine::IssueComment { comment_idx },
        }
    }
}

impl App {
    /// Apply the configured `comment_authors` rules (or the built-in default)
    /// and rebuild the rows when they changed. PR conversation comment rows
    /// already exist by then, built with the default rules in `App::new`.
    pub fn apply_comment_authors_config(&mut self, authors: BTreeMap<String, AuthorDisplayMode>) {
        if self.remote_display.set_authors(authors) {
            self.rebuild_annotations_keeping_cursor(None);
        }
    }

    /// `za`: fold or unfold the remote comment at the cursor. Only comments
    /// by `collapse` authors that are long enough fold.
    pub fn toggle_comment_fold_at_cursor(&mut self) {
        self.change_comment_fold_at_cursor(None);
    }

    /// `zo` (`unfold`) / `zc` (`!unfold`): unfold or fold the remote comment
    /// at the cursor, leaving it as it is when it already is.
    pub fn set_comment_fold_at_cursor(&mut self, unfold: bool) {
        self.change_comment_fold_at_cursor(Some(unfold));
    }

    /// Fold or unfold the comment at the cursor: to `unfold` when given,
    /// else the other way round from now.
    fn change_comment_fold_at_cursor(&mut self, unfold: Option<bool>) {
        if !self.is_pr_mode() {
            self.set_warning("Folding applies to PR comments");
            return;
        }
        let Some(target) = self.fold_target_at_cursor() else {
            self.set_warning("No remote comment at cursor");
            return;
        };
        let Some(subject) = self.fold_subject(target) else {
            self.set_warning("No remote comment at cursor");
            return;
        };
        let key = match self.remote_display.foldable_key(subject) {
            Ok(key) => key.to_string(),
            Err(FoldRefusal::NotCollapsed) => {
                self.set_warning("Only comments by collapsed authors fold (comment_authors)");
                return;
            }
            Err(FoldRefusal::NoKey) => {
                self.set_warning("Comment has no forge id, so it cannot fold");
                return;
            }
            Err(FoldRefusal::TooShort) => {
                self.set_message("Comment is too short to fold");
                return;
            }
        };
        let surface = subject.surface;
        let was_unfolded = self.remote_display.is_unfolded(surface, &key);
        let unfolded = unfold.unwrap_or(!was_unfolded);
        if unfolded == was_unfolded {
            self.set_message(if unfolded {
                "Comment is already unfolded"
            } else {
                "Comment is already folded"
            });
            return;
        }
        self.remote_display.toggle_unfolded(surface, &key);
        self.rebuild_annotations_keeping_cursor(Some(target.annotation()));
        self.set_message(if unfolded {
            "Unfolded comment"
        } else {
            "Folded comment"
        });
    }

    /// `zR`: unfold every foldable comment of the PR for this session. The
    /// message counts only the comments drawn now; those `:comments` or a
    /// collapsed file keep off screen unfold too, but are not counted.
    pub fn unfold_all_comments(&mut self) {
        if !self.is_pr_mode() {
            self.set_warning("Folding applies to PR comments");
            return;
        }
        let foldable: Vec<(FoldSurface, String, AnnotatedLine)> = self
            .all_fold_targets()
            .into_iter()
            .filter_map(|target| {
                let subject = self.fold_subject(target)?;
                let key = self.remote_display.foldable_key(subject).ok()?;
                Some((subject.surface, key.to_string(), target.annotation()))
            })
            .collect();
        let mut changed = false;
        let mut shown = 0;
        for (surface, key, annotation) in foldable {
            if self.remote_display.unfold(surface, &key) {
                changed = true;
                if self.line_annotations.contains(&annotation) {
                    shown += 1;
                }
            }
        }
        if changed {
            self.rebuild_annotations_keeping_cursor(None);
        }
        if shown == 0 {
            self.set_message("No folded comments shown");
            return;
        }
        let noun = if shown == 1 { "comment" } else { "comments" };
        self.set_message(format!("Unfolded {shown} {noun}"));
    }

    /// `zM`: fold every comment `za` or `zR` unfolded.
    pub fn fold_all_comments(&mut self) {
        if !self.is_pr_mode() {
            self.set_warning("Folding applies to PR comments");
            return;
        }
        if self.remote_display.fold_all() > 0 {
            self.rebuild_annotations_keeping_cursor(None);
        }
        self.set_message("Folded all comments");
    }

    /// `:set hiddenauthors` / `:set nohiddenauthors`: draw comments by
    /// hidden authors, or hide them again. Session-only.
    pub fn set_show_hidden_authors(&mut self, show: bool) {
        if !self.is_pr_mode() {
            self.set_warning(":set hiddenauthors only applies in PR mode");
            return;
        }
        if !self.remote_display.has_hide_rules() {
            self.set_warning("No hidden authors in comment_authors");
            return;
        }
        if self.remote_display.show_hidden() != show {
            self.remote_display.set_show_hidden(show);
            self.rebuild_annotations_keeping_cursor(None);
        }
        self.set_message(if show {
            "Showing comments by hidden authors"
        } else {
            "Hiding comments by hidden authors"
        });
    }

    /// `:set hiddenauthors!`.
    pub fn toggle_show_hidden_authors(&mut self) {
        self.set_show_hidden_authors(!self.remote_display.show_hidden());
    }

    /// How many remote comments are left undrawn because their author is
    /// hidden, with the hidden logins (normalized, sorted). Counts only
    /// comments `:set hiddenauthors` would bring back: threads that
    /// `:comments` hides, or whose file is not drawn or is collapsed, are left
    /// out. `None` when nothing is hidden (including while hidden authors are
    /// shown).
    pub fn hidden_remote_comment_summary(&self) -> Option<(usize, Vec<String>)> {
        let display = &self.remote_display;
        if display.show_hidden() || !display.has_hide_rules() {
            return None;
        }
        let mut count = 0;
        let mut logins = BTreeSet::new();
        let mut note = |author: Option<&str>| {
            if display.comment_hidden(author) {
                count += 1;
                logins.insert(normalize_login(author.unwrap_or_default()));
            }
        };
        for thread in &self.forge_review_threads {
            // Author rules first: they are cheap, the file lookup is not.
            let any_hidden = thread
                .comments
                .iter()
                .any(|comment| display.comment_hidden(comment.author.as_deref()));
            if !any_hidden || !self.thread_shown_ignoring_authors(thread) {
                continue;
            }
            for comment in &thread.comments {
                note(comment.author.as_deref());
            }
        }
        for summary in &self.forge_review_summaries {
            note(summary.author.as_deref());
        }
        if let Some(info) = &self.pr_info {
            for comment in &info.issue_comments {
                note(comment.author.as_deref());
            }
        }
        (count > 0).then(|| (count, logins.into_iter().collect()))
    }

    /// Whether a thread would draw if no author were hidden: `:comments`
    /// (or a summary-jump reveal) shows it, and it is review-level or its
    /// file is drawn with its body: in the diff, passing the file filter,
    /// not collapsed (reviewed, generated, `Space`), and the current file in
    /// single-file view.
    pub(in crate::app) fn thread_shown_ignoring_authors(
        &self,
        thread: &crate::forge::remote_comments::RemoteReviewThread,
    ) -> bool {
        if self
            .remote_thread_decision_ignoring_authors(thread)
            .is_none()
        {
            return false;
        }
        if thread.line.is_none() {
            return true;
        }
        let path = Path::new(&thread.path);
        self.diff_files.iter().enumerate().any(|(file_idx, file)| {
            file.display_path() == path
                && (!self.is_single_file_view || file_idx == self.diff_state.current_file_idx)
                && self.file_passes_filter(file)
                && !self.should_collapse_file(file_idx)
        })
    }

    /// The comment `za` acts on. On a thread's closing rule, which belongs to
    /// the last drawn comment, a comment that cannot fold hands over to the
    /// nearest one in the thread that can, so `za` on the box's bottom edge
    /// still folds the bot comment in it. On a diff line threads are
    /// attached to, it is the first drawn comment that folds, across all of
    /// them.
    fn fold_target_at_cursor(&self) -> Option<FoldTarget> {
        let cursor = self.diff_state.cursor_line;
        match self.line_annotations.get(cursor)? {
            AnnotatedLine::RemoteThreadLine {
                thread_idx,
                comment_idx,
            } => {
                let target = FoldTarget::Thread {
                    thread_idx: *thread_idx,
                    comment_idx: *comment_idx,
                };
                let on_footer = !matches!(
                    self.line_annotations.get(cursor + 1),
                    Some(AnnotatedLine::RemoteThreadLine { thread_idx: next, .. })
                        if next == thread_idx
                );
                if !on_footer || self.fold_target_can_fold(target) {
                    return Some(target);
                }
                let thread = self.forge_review_threads.get(*thread_idx)?;
                let nearest = (0..thread.comments.len())
                    .map(|idx| FoldTarget::Thread {
                        thread_idx: *thread_idx,
                        comment_idx: idx,
                    })
                    .filter(|candidate| {
                        self.line_annotations.contains(&candidate.annotation())
                            && self.fold_target_can_fold(*candidate)
                    })
                    .min_by_key(|candidate| match candidate {
                        FoldTarget::Thread { comment_idx: c, .. } => c.abs_diff(*comment_idx),
                        _ => usize::MAX,
                    });
                Some(nearest.unwrap_or(target))
            }
            AnnotatedLine::RemoteReviewSummaryLine { summary_idx } => Some(FoldTarget::Summary {
                summary_idx: *summary_idx,
            }),
            AnnotatedLine::IssueComment { comment_idx } => Some(FoldTarget::Issue {
                comment_idx: *comment_idx,
            }),
            // The diff line threads hang off: the first drawn comment that
            // folds across every thread anchored there, in draw order, else
            // the first drawn comment.
            annotation => {
                let mut drawn: Vec<(usize, FoldTarget)> = self
                    .remote_threads_anchored_at(annotation)
                    .into_iter()
                    .filter_map(|thread_idx| {
                        Some((thread_idx, self.forge_review_threads.get(thread_idx)?))
                    })
                    .flat_map(|(thread_idx, thread)| {
                        (0..thread.comments.len()).map(move |comment_idx| FoldTarget::Thread {
                            thread_idx,
                            comment_idx,
                        })
                    })
                    .filter_map(|target| {
                        let row = self
                            .line_annotations
                            .iter()
                            .position(|a| *a == target.annotation())?;
                        Some((row, target))
                    })
                    .collect();
                drawn.sort_by_key(|(row, _)| *row);
                drawn
                    .iter()
                    .map(|(_, target)| *target)
                    .find(|target| self.fold_target_can_fold(*target))
                    .or_else(|| drawn.first().map(|(_, target)| *target))
            }
        }
    }

    fn fold_target_can_fold(&self, target: FoldTarget) -> bool {
        self.fold_subject(target)
            .is_some_and(|subject| self.remote_display.can_fold(subject))
    }

    fn fold_subject(&self, target: FoldTarget) -> Option<FoldSubject<'_>> {
        match target {
            FoldTarget::Thread {
                thread_idx,
                comment_idx,
            } => self
                .forge_review_threads
                .get(thread_idx)?
                .comments
                .get(comment_idx)
                .map(FoldSubject::thread_comment),
            FoldTarget::Summary { summary_idx } => self
                .forge_review_summaries
                .get(summary_idx)
                .map(FoldSubject::summary),
            FoldTarget::Issue { comment_idx } => self
                .pr_info
                .as_ref()?
                .issue_comments
                .get(comment_idx)
                .map(FoldSubject::issue),
        }
    }

    /// Every fetched remote comment, drawn or not.
    fn all_fold_targets(&self) -> Vec<FoldTarget> {
        let threads =
            self.forge_review_threads
                .iter()
                .enumerate()
                .flat_map(|(thread_idx, thread)| {
                    (0..thread.comments.len()).map(move |comment_idx| FoldTarget::Thread {
                        thread_idx,
                        comment_idx,
                    })
                });
        let summaries = (0..self.forge_review_summaries.len())
            .map(|summary_idx| FoldTarget::Summary { summary_idx });
        let conversation = self
            .pr_info
            .as_ref()
            .map_or(0, |info| info.issue_comments.len());
        let issues = (0..conversation).map(|comment_idx| FoldTarget::Issue { comment_idx });
        threads.chain(summaries).chain(issues).collect()
    }

    /// Rebuild the rows after rows above the cursor may have come or gone
    /// (a comment fold or hide change, a revealed file folding back, a hunk
    /// mark) and keep the cursor on the same thing, at the same screen row:
    /// on `focus`'s first row when given (the comment `za` toggled; its
    /// header stays where it was drawn), else on the row the cursor was on.
    /// Its old index means nothing once rows above it change.
    pub(in crate::app) fn rebuild_annotations_keeping_cursor(
        &mut self,
        focus: Option<AnnotatedLine>,
    ) {
        let old = self.line_annotations.clone();
        let cursor = self.diff_state.cursor_line.min(old.len().saturating_sub(1));
        let scroll = self.diff_state.scroll_offset;
        let anchor_row = focus
            .as_ref()
            .and_then(|annotation| old.iter().position(|a| a == annotation))
            .unwrap_or(cursor);
        let screen_row = anchor_row.saturating_sub(scroll);

        self.rebuild_annotations();

        let target = focus
            .and_then(|annotation| self.line_annotations.iter().position(|a| *a == annotation))
            .or_else(|| reanchor(&old, cursor, &self.line_annotations));
        match target {
            Some(idx) => {
                self.diff_state.cursor_line = idx;
                self.diff_state.scroll_offset = idx.saturating_sub(screen_row);
            }
            None => {
                self.diff_state.cursor_line =
                    self.diff_state.cursor_line.min(self.max_cursor_line());
            }
        }
        // The same bound `zt` / `zz` use, so a view they left with empty
        // space below the content is not snapped back.
        self.diff_state.scroll_offset = self.diff_state.scroll_offset.min(self.max_scroll_offset());
        self.ensure_cursor_visible();
        self.update_current_file_from_cursor();
    }
}

/// Where the row at `cursor` of `old` is in `new`. Rows are matched by
/// identity: the run of equal annotations holding the cursor (one comment
/// box, one diff line) and its rank among equal runs. The offset inside the
/// run is kept when the run's content kept its length, else the cursor goes
/// to its first row (the comment itself folded or unfolded). A thread's
/// closing rule belongs to its last drawn comment and moves when a reply
/// after it appears or goes, so it does not count as content, and a cursor
/// on it stays on the thread's closing rule (even when the comment that
/// owned it is now hidden). When the cursor's row is gone
/// (a comment just hidden), a remote thread falls back to its first drawn
/// row, then any row before the cursor that still exists.
pub(in crate::app) fn reanchor(
    old: &[AnnotatedLine],
    cursor: usize,
    new: &[AnnotatedLine],
) -> Option<usize> {
    let current = old.get(cursor)?;
    // `Spacing` closes every drawn file and carries no identity, so its rank
    // shifts when a file above folds to its header (a collapsed file has no
    // `Spacing`). Anchor on the row before it, which belongs to the same file.
    if matches!(current, AnnotatedLine::Spacing)
        && cursor > 0
        && let Some(prev) = reanchor(old, cursor - 1, new)
        && matches!(new.get(prev + 1), Some(AnnotatedLine::Spacing))
    {
        return Some(prev + 1);
    }
    if let AnnotatedLine::RemoteThreadLine { thread_idx, .. } = current
        && closes_thread(old, cursor + 1, *thread_idx)
        && let Some(footer) = new.iter().rposition(|annotation| {
            matches!(annotation, AnnotatedLine::RemoteThreadLine { thread_idx: t, .. } if t == thread_idx)
        })
    {
        return Some(footer);
    }
    let start = run_start(old, cursor);
    if let Some(found) = find_run(old, start, new) {
        let old_len = run_len(old, start);
        let new_len = run_len(new, found);
        let offset = cursor - start;
        let (old_content, new_content) = match current {
            AnnotatedLine::RemoteThreadLine { thread_idx, .. } => {
                let old_closes = closes_thread(old, start + old_len, *thread_idx);
                let new_closes = closes_thread(new, found + new_len, *thread_idx);
                (
                    old_len - usize::from(old_closes),
                    new_len - usize::from(new_closes),
                )
            }
            _ => (old_len, new_len),
        };
        let offset = if old_content == new_content {
            offset
        } else {
            0
        };
        return Some(found + offset);
    }
    if let AnnotatedLine::RemoteThreadLine { thread_idx, .. } = current
        && let Some(idx) = new.iter().position(|annotation| {
            matches!(annotation, AnnotatedLine::RemoteThreadLine { thread_idx: t, .. } if t == thread_idx)
        })
    {
        return Some(idx);
    }
    let mut idx = start;
    while idx > 0 {
        let previous = run_start(old, idx - 1);
        if let Some(found) = find_run(old, previous, new) {
            return Some(found + run_len(new, found) - 1);
        }
        idx = previous;
    }
    None
}

/// Whether the row at `end` (just past a run of `thread_idx`) is outside the
/// thread, so the run's last row is the thread's closing rule.
fn closes_thread(annotations: &[AnnotatedLine], end: usize, thread_idx: usize) -> bool {
    !matches!(
        annotations.get(end),
        Some(AnnotatedLine::RemoteThreadLine { thread_idx: next, .. }) if *next == thread_idx
    )
}

fn run_start(annotations: &[AnnotatedLine], idx: usize) -> usize {
    let mut start = idx;
    while start > 0 && annotations[start - 1] == annotations[idx] {
        start -= 1;
    }
    start
}

fn run_len(annotations: &[AnnotatedLine], start: usize) -> usize {
    annotations[start..]
        .iter()
        .take_while(|annotation| **annotation == annotations[start])
        .count()
}

/// The start in `new` of the run matching the run at `start` in `old`: the
/// same annotation, and the same rank among runs of it (`Spacing` repeats).
fn find_run(old: &[AnnotatedLine], start: usize, new: &[AnnotatedLine]) -> Option<usize> {
    let annotation = &old[start];
    let rank = run_starts(old, annotation)
        .take_while(|s| *s < start)
        .count();
    run_starts(new, annotation).nth(rank)
}

fn run_starts<'a>(
    annotations: &'a [AnnotatedLine],
    annotation: &'a AnnotatedLine,
) -> impl Iterator<Item = usize> + 'a {
    (0..annotations.len()).filter(move |&idx| {
        annotations[idx] == *annotation && (idx == 0 || annotations[idx - 1] != *annotation)
    })
}
