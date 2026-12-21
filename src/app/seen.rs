//! Which comments the reviewer has not seen yet: remote PR comments, and
//! local comments someone else wrote (an agent through `tuicr review add`).
//!
//! Such a comment is new until it is marked seen, and again once its body
//! changes. Marks live in `ReviewSession::seen_remote_comments` (comment id to
//! body fingerprint), so they survive restarts and carry over to new heads.
//! The viewer's own comments never count as new, and neither do comments by
//! authors `comment_authors` hides (shown or not, so the count stays put
//! when `:set hiddenauthors` flips). Marking is explicit only:
//! `s` toggles the item at the cursor, `:seen all` marks everything.

use super::comments::HIDDEN_AUTHORS_NOT_DRAWN;
use super::*;
use crate::forge::remote_comments::{
    RemoteReviewComment, RemoteReviewSummary, RemoteReviewThread, body_fingerprint,
};
use crate::forge::traits::PullRequestIssueComment;
use crate::model::thread;

/// An item `s` can mark: a whole remote thread, a review summary, or a PR
/// conversation comment, by index into the app's fetched lists; or a whole
/// local thread, by the id of its first comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeenTarget {
    Thread(usize),
    Summary(usize),
    IssueComment(usize),
    LocalThread(String),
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

    /// Whether a comment could count as new at all: it has a key, is not the
    /// viewer's own, and its author is not hidden.
    fn remote_body_can_be_new(&self, key: &str, author: Option<&str>) -> bool {
        !key.is_empty()
            && !self.is_own_remote_comment(author)
            && !self.remote_display.author_hidden(author)
    }

    fn remote_body_is_new(&self, key: &str, author: Option<&str>, body: &str) -> bool {
        self.remote_body_can_be_new(key, author)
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

    /// Whether a local comment could count as new at all: someone else
    /// wrote it, it is still a draft (submitting one takes it as read), and
    /// its thread is not dismissed.
    fn local_comment_can_be_new(&self, comment: &Comment) -> bool {
        comment.author != self.username && !comment.is_locked() && !comment.dismissed
    }

    /// A local comment by another author (an agent's comment or reply) that
    /// the reviewer has not marked seen, or that changed since.
    pub fn local_comment_is_new(&self, comment: &Comment) -> bool {
        self.local_comment_can_be_new(comment)
            && self
                .session
                .seen_remote_comments
                .get(&comment.id)
                .is_none_or(|seen| *seen != body_fingerprint(&comment.content))
    }

    /// Every local comment of the session, in `thread::comment_lists` order.
    pub(in crate::app) fn local_comments(&self) -> impl Iterator<Item = &Comment> {
        thread::comment_lists(&self.session)
            .into_iter()
            .flat_map(|(_, comments)| comments)
    }

    pub fn new_local_comment_count(&self) -> usize {
        self.local_comments()
            .filter(|comment| self.local_comment_is_new(comment))
            .count()
    }

    /// New comments, remote and local, counted one by one.
    pub fn new_comment_count(&self) -> usize {
        self.new_remote_comment_count() + self.new_local_comment_count()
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

    /// The thread of a local comment, as something `s` can mark.
    fn local_seen_target(comment: &Comment) -> SeenTarget {
        SeenTarget::LocalThread(thread::thread_root(comment).to_string())
    }

    /// The local comment a navigator row stands for; `None` for a remote row.
    pub(in crate::app) fn local_navigator_comment(
        &self,
        key: &CommentNavigatorKey,
    ) -> Option<&Comment> {
        match key {
            CommentNavigatorKey::Review { comment_idx } => {
                self.session.review_comments.get(*comment_idx)
            }
            CommentNavigatorKey::File {
                file_idx,
                comment_idx,
            } => {
                let path = self.diff_files.get(*file_idx)?.display_path();
                self.session
                    .files
                    .get(path)?
                    .file_comments
                    .get(*comment_idx)
            }
            CommentNavigatorKey::Line {
                file_idx,
                line,
                comment_idx,
                ..
            } => {
                let path = self.diff_files.get(*file_idx)?.display_path();
                self.session
                    .files
                    .get(path)?
                    .line_comments
                    .get(line)?
                    .get(*comment_idx)
            }
            _ => None,
        }
    }

    /// The remote item or local thread the diff cursor is on, if any.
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
            _ => {
                let location = self.find_comment_at_cursor()?;
                self.session
                    .comment_at(&location)
                    .map(Self::local_seen_target)
            }
        }
    }

    /// `s` in the diff: toggle the seen mark of the item at the cursor.
    pub fn toggle_seen_at_cursor(&mut self) {
        match self.seen_target_at_cursor() {
            Some(target) => self.toggle_seen(target),
            None => self.set_warning("Move the cursor to a comment to mark it seen"),
        }
    }

    /// `s` in the comment navigator: toggle the selected item.
    pub fn toggle_seen_of_selected_navigator_item(&mut self) {
        let items = self.build_comment_navigator_items();
        let selected = items.get(self.comment_navigator_state.selected());
        if selected.is_some_and(|item| {
            matches!(item.kind, CommentNavigatorKind::Remote { hidden: true, .. })
        }) {
            self.set_warning(HIDDEN_AUTHORS_NOT_DRAWN);
            return;
        }
        let target = match selected {
            Some(CommentNavigatorItem {
                key: CommentNavigatorKey::Remote { thread_idx },
                ..
            }) => SeenTarget::Thread(*thread_idx),
            Some(CommentNavigatorItem {
                key: CommentNavigatorKey::RemoteReview { summary_idx },
                ..
            }) => SeenTarget::Summary(*summary_idx),
            Some(CommentNavigatorItem {
                key: CommentNavigatorKey::IssueComment { comment_idx },
                ..
            }) => SeenTarget::IssueComment(*comment_idx),
            Some(item) => match self.local_navigator_comment(&item.key) {
                Some(comment) => Self::local_seen_target(comment),
                None => {
                    self.set_warning("Select a comment to mark it seen");
                    return;
                }
            },
            None => {
                self.set_warning("Select a comment to mark it seen");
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
            .cloned()
            .flatten();
        match target {
            Some(target) => self.toggle_seen(target),
            None => self.set_warning("Select a comment to mark it seen"),
        }
    }

    /// Mark every comment of `target` seen when any of them is new, else mark
    /// them all new again (to undo a mark, or to flag something to come back
    /// to). Marks of comments that can never count as new (the viewer's own,
    /// hidden authors') are left alone, so a hide rule dropped later does not
    /// bring them back as new.
    pub fn toggle_seen(&mut self, target: SeenTarget) {
        let Some((marks, was_new)) = self
            .seen_marks(&target)
            .filter(|(marks, _)| !marks.is_empty())
        else {
            if matches!(target, SeenTarget::LocalThread(_)) {
                self.set_message("Your own comments never count as new");
            } else {
                self.set_warning("This comment has no id, so it cannot be marked seen");
            }
            return;
        };
        if was_new {
            for mark in marks {
                self.session
                    .seen_remote_comments
                    .insert(mark.key, mark.fingerprint);
            }
            self.set_message("Marked seen");
        } else {
            let removable: Vec<String> = marks
                .into_iter()
                .filter(|mark| mark.can_be_new)
                .map(|mark| mark.key)
                .collect();
            if removable.is_empty() {
                self.set_message("Your own comments and hidden authors never count as new");
                return;
            }
            for key in removable {
                self.session.seen_remote_comments.remove(&key);
            }
            self.set_message("Marked new");
        }
        self.dirty = true;
    }

    /// `:seen all`: mark every fetched remote comment and every local
    /// comment by another author seen.
    pub fn mark_all_remote_seen(&mut self) {
        let count = self.new_comment_count();
        if count == 0 {
            self.set_message("No new comments");
            return;
        }
        let marks: Vec<_> = self
            .all_seen_targets()
            .into_iter()
            .filter_map(|target| self.seen_marks(&target))
            .flat_map(|(marks, _)| marks)
            .map(|mark| (mark.key, mark.fingerprint))
            .collect();
        self.session.seen_remote_comments.extend(marks);
        self.dirty = true;
        let noun = if count == 1 { "comment" } else { "comments" };
        self.set_message(format!("Marked {count} {noun} seen"));
    }

    /// Every remote item (threads, review summaries, conversation comments)
    /// and every local thread.
    pub(in crate::app) fn all_seen_targets(&self) -> Vec<SeenTarget> {
        let conversation = self
            .pr_info
            .as_ref()
            .map_or(0, |info| info.issue_comments.len());
        let local_threads: std::collections::BTreeSet<&str> =
            self.local_comments().map(thread::thread_root).collect();
        (0..self.forge_review_threads.len())
            .map(SeenTarget::Thread)
            .chain((0..self.forge_review_summaries.len()).map(SeenTarget::Summary))
            .chain((0..conversation).map(SeenTarget::IssueComment))
            .chain(
                local_threads
                    .into_iter()
                    .map(|root| SeenTarget::LocalThread(root.to_string())),
            )
            .collect()
    }

    /// The marks that make `target` seen, and whether it is new now. `None`
    /// when the target is gone or (a conversation comment) has nothing to
    /// key on; a thread's or summary's comments without an id are left out,
    /// and so are a local thread's comments that can never count as new.
    fn seen_marks(&self, target: &SeenTarget) -> Option<(Vec<SeenMark>, bool)> {
        let mark = |key: &str, author: Option<&str>, body: &str| SeenMark {
            key: key.to_string(),
            fingerprint: body_fingerprint(body),
            can_be_new: self.remote_body_can_be_new(key, author),
        };
        match target {
            SeenTarget::Thread(idx) => {
                let thread = self.forge_review_threads.get(*idx)?;
                let marks = thread
                    .comments
                    .iter()
                    .filter(|comment| !comment.id.is_empty())
                    .map(|comment| mark(&comment.id, comment.author.as_deref(), &comment.body))
                    .collect();
                Some((marks, self.remote_thread_is_new(thread)))
            }
            SeenTarget::Summary(idx) => {
                let summary = self.forge_review_summaries.get(*idx)?;
                let marks = (!summary.id.is_empty())
                    .then(|| mark(&summary.id, summary.author.as_deref(), &summary.body))
                    .into_iter()
                    .collect();
                Some((marks, self.remote_summary_is_new(summary)))
            }
            SeenTarget::IssueComment(idx) => {
                let comment = self.pr_info.as_ref()?.issue_comments.get(*idx)?;
                let key = comment.seen_key()?;
                Some((
                    vec![mark(key, comment.author.as_deref(), &comment.body)],
                    self.issue_comment_is_new(comment),
                ))
            }
            SeenTarget::LocalThread(root) => {
                let comments: Vec<&Comment> = self
                    .local_comments()
                    .filter(|comment| thread::thread_root(comment) == root)
                    .filter(|comment| self.local_comment_can_be_new(comment))
                    .collect();
                let marks = comments
                    .iter()
                    .map(|comment| SeenMark {
                        key: comment.id.clone(),
                        fingerprint: body_fingerprint(&comment.content),
                        can_be_new: true,
                    })
                    .collect();
                let is_new = comments
                    .iter()
                    .any(|comment| self.local_comment_is_new(comment));
                Some((marks, is_new))
            }
        }
    }
}

/// One comment's seen mark: its key and body fingerprint, and whether it
/// could count as new at all (see `remote_body_can_be_new`).
struct SeenMark {
    key: String,
    fingerprint: String,
    can_be_new: bool,
}
