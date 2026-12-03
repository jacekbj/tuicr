//! Which remote PR comments the reviewer has not seen yet.
//!
//! A remote comment is new until it is marked seen, and again once its body
//! changes. Marks live in `ReviewSession::seen_remote_comments` (comment id to
//! body fingerprint), so they survive restarts and carry over to new heads.
//! The viewer's own comments never count as new. Marking is explicit only:
//! `s` toggles the item at the cursor, `:seen all` marks everything.

use super::*;
use crate::forge::remote_comments::{
    RemoteReviewComment, RemoteReviewSummary, RemoteReviewThread, body_fingerprint,
};
use crate::forge::traits::PullRequestIssueComment;

/// A remote item `s` can mark: a whole thread, a review summary, or a PR
/// conversation comment, by index into the app's fetched lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenTarget {
    Thread(usize),
    Summary(usize),
    IssueComment(usize),
}

impl App {
    /// Reviewing a pull request, where remote comments (and so seen marks)
    /// exist.
    pub fn is_pr_mode(&self) -> bool {
        matches!(self.diff_source, DiffSource::PullRequest(_))
    }

    fn is_own_remote_comment(&self, author: Option<&str>) -> bool {
        match (self.pr_viewer_login.as_deref(), author) {
            (Some(viewer), Some(author)) => viewer.eq_ignore_ascii_case(author),
            _ => false,
        }
    }

    fn remote_body_is_new(&self, key: &str, author: Option<&str>, body: &str) -> bool {
        !key.is_empty()
            && !self.is_own_remote_comment(author)
            && self
                .session
                .seen_remote_comments
                .get(key)
                .is_none_or(|seen| *seen != body_fingerprint(body))
    }

    /// One comment of a thread (root or reply).
    pub fn remote_comment_is_new(&self, comment: &RemoteReviewComment) -> bool {
        self.remote_body_is_new(&comment.id, comment.author.as_deref(), &comment.body)
    }

    /// A thread is new when any of its comments is: a new reply makes the
    /// whole thread worth reopening.
    pub fn remote_thread_is_new(&self, thread: &RemoteReviewThread) -> bool {
        thread
            .comments
            .iter()
            .any(|comment| self.remote_comment_is_new(comment))
    }

    pub fn remote_summary_is_new(&self, summary: &RemoteReviewSummary) -> bool {
        self.remote_body_is_new(&summary.id, summary.author.as_deref(), &summary.body)
    }

    pub fn issue_comment_is_new(&self, comment: &PullRequestIssueComment) -> bool {
        comment.seen_key().is_some_and(|key| {
            self.remote_body_is_new(key, comment.author.as_deref(), &comment.body)
        })
    }

    /// New remote comments, counted one by one: thread comments and replies,
    /// review summaries, and PR conversation comments.
    pub fn new_remote_comment_count(&self) -> usize {
        let thread_comments = self
            .forge_review_threads
            .iter()
            .flat_map(|thread| &thread.comments)
            .filter(|comment| self.remote_comment_is_new(comment))
            .count();
        let summaries = self
            .forge_review_summaries
            .iter()
            .filter(|summary| self.remote_summary_is_new(summary))
            .count();
        let conversation = self.pr_info.as_ref().map_or(0, |info| {
            info.issue_comments
                .iter()
                .filter(|comment| self.issue_comment_is_new(comment))
                .count()
        });
        thread_comments + summaries + conversation
    }

    /// The remote item the diff cursor is on, if any.
    pub(in crate::app) fn seen_target_at_cursor(&self) -> Option<SeenTarget> {
        match self.line_annotations.get(self.diff_state.cursor_line)? {
            AnnotatedLine::RemoteThreadLine { thread_idx, .. } => {
                Some(SeenTarget::Thread(*thread_idx))
            }
            AnnotatedLine::RemoteReviewSummaryLine { summary_idx } => {
                Some(SeenTarget::Summary(*summary_idx))
            }
            AnnotatedLine::IssueComment { comment_idx } => {
                Some(SeenTarget::IssueComment(*comment_idx))
            }
            _ => None,
        }
    }

    /// `s` in the diff: toggle the seen mark of the remote item at the cursor.
    pub fn toggle_seen_at_cursor(&mut self) {
        match self.seen_target_at_cursor() {
            Some(target) => self.toggle_seen(target),
            None => self.set_warning("Move the cursor to a remote comment to mark it seen"),
        }
    }

    /// `s` in the comment navigator: toggle the selected remote item.
    pub fn toggle_seen_of_selected_navigator_item(&mut self) {
        let items = self.build_comment_navigator_items();
        let target = match items.get(self.comment_navigator_state.selected()) {
            Some(CommentNavigatorItem {
                key: CommentNavigatorKey::Remote { thread_idx },
                ..
            }) => SeenTarget::Thread(*thread_idx),
            Some(CommentNavigatorItem {
                key: CommentNavigatorKey::RemoteReview { summary_idx },
                ..
            }) => SeenTarget::Summary(*summary_idx),
            _ => {
                self.set_warning("Select a remote comment to mark it seen");
                return;
            }
        };
        self.toggle_seen(target);
    }

    /// `s` in `:summary`: toggle the selected entry. In the New scope a
    /// marked entry leaves the list, and the selection moves to the next.
    pub fn toggle_seen_of_selected_summary_entry(&mut self) {
        let target = self
            .summary_state
            .seen_targets
            .get(self.summary_state.selected_comment)
            .copied()
            .flatten();
        match target {
            Some(target) => self.toggle_seen(target),
            None => self.set_warning("Only remote comments can be marked seen"),
        }
    }

    /// Mark every comment of `target` seen when any of them is new, else mark
    /// them all new again (to undo a mark, or to flag something to come back
    /// to).
    pub fn toggle_seen(&mut self, target: SeenTarget) {
        let Some((marks, was_new)) = self.seen_marks(target) else {
            return;
        };
        if was_new {
            for (key, fingerprint) in marks {
                self.session.seen_remote_comments.insert(key, fingerprint);
            }
            self.set_message("Marked seen");
        } else {
            for (key, _) in marks {
                self.session.seen_remote_comments.remove(&key);
            }
            if self.seen_marks(target).is_some_and(|(_, is_new)| is_new) {
                self.set_message("Marked new");
            } else {
                self.set_message("Your own comments never count as new");
            }
        }
        self.dirty = true;
    }

    /// `:seen all`: mark every fetched remote comment seen.
    pub fn mark_all_remote_seen(&mut self) {
        let count = self.new_remote_comment_count();
        if count == 0 {
            self.set_message("No new comments");
            return;
        }
        let marks: Vec<_> = self
            .all_seen_targets()
            .into_iter()
            .filter_map(|target| self.seen_marks(target))
            .flat_map(|(marks, _)| marks)
            .collect();
        self.session.seen_remote_comments.extend(marks);
        self.dirty = true;
        let noun = if count == 1 { "comment" } else { "comments" };
        self.set_message(format!("Marked {count} {noun} seen"));
    }

    /// Every remote item: threads, review summaries, conversation comments.
    pub(in crate::app) fn all_seen_targets(&self) -> Vec<SeenTarget> {
        let conversation = self
            .pr_info
            .as_ref()
            .map_or(0, |info| info.issue_comments.len());
        (0..self.forge_review_threads.len())
            .map(SeenTarget::Thread)
            .chain((0..self.forge_review_summaries.len()).map(SeenTarget::Summary))
            .chain((0..conversation).map(SeenTarget::IssueComment))
            .collect()
    }

    /// The `(key, fingerprint)` marks that make `target` seen, and whether it
    /// is new now. `None` when the target is gone or has nothing to key on.
    fn seen_marks(&self, target: SeenTarget) -> Option<(Vec<(String, String)>, bool)> {
        let mark = |key: &str, body: &str| (key.to_string(), body_fingerprint(body));
        match target {
            SeenTarget::Thread(idx) => {
                let thread = self.forge_review_threads.get(idx)?;
                let marks = thread
                    .comments
                    .iter()
                    .filter(|comment| !comment.id.is_empty())
                    .map(|comment| mark(&comment.id, &comment.body))
                    .collect();
                Some((marks, self.remote_thread_is_new(thread)))
            }
            SeenTarget::Summary(idx) => {
                let summary = self.forge_review_summaries.get(idx)?;
                let marks = (!summary.id.is_empty())
                    .then(|| mark(&summary.id, &summary.body))
                    .into_iter()
                    .collect();
                Some((marks, self.remote_summary_is_new(summary)))
            }
            SeenTarget::IssueComment(idx) => {
                let comment = self.pr_info.as_ref()?.issue_comments.get(idx)?;
                let key = comment.seen_key()?;
                Some((
                    vec![mark(key, &comment.body)],
                    self.issue_comment_is_new(comment),
                ))
            }
        }
    }
}
