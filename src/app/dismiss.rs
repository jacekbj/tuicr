//! Dismissing a thread an agent started: the reviewer rejects it, and it
//! leaves the diff, the comment navigator, the counts, the forge submit and
//! the export, while the session keeps it as a record. A later review reads
//! the record and does not raise the same finding again.
//!
//! Every comment of the thread carries `Comment::dismissed`. `x` toggles the
//! thread at the cursor, on a navigator row, or in `:summary` (the All scope
//! lists dismissed threads, which is where `x` restores one).

use super::*;
use crate::model::thread;

impl App {
    /// The first comment of the thread `root_id`, or the first comment of
    /// it that is still there.
    fn thread_first_comment(&self, root_id: &str) -> Option<&Comment> {
        let mut members = self
            .local_comments()
            .filter(|comment| thread::thread_root(comment) == root_id);
        let first = members.next()?;
        Some(if first.id == root_id {
            first
        } else {
            members.find(|c| c.id == root_id).unwrap_or(first)
        })
    }

    /// Dismissed threads, one per thread.
    pub fn dismissed_thread_count(&self) -> usize {
        self.local_comments()
            .filter(|comment| comment.dismissed)
            .map(thread::thread_root)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    /// `x` in the diff: dismiss the thread at the cursor, or restore it.
    pub fn toggle_dismiss_at_cursor(&mut self) {
        let root = self
            .find_comment_at_cursor()
            .and_then(|location| self.session.comment_at(&location))
            .map(|comment| thread::thread_root(comment).to_string());
        match root {
            Some(root) => self.toggle_dismiss(&root),
            None => self.set_warning("Move the cursor to an agent comment to dismiss it"),
        }
    }

    /// `x` in the comment navigator: toggle the selected thread.
    pub fn toggle_dismiss_of_selected_navigator_item(&mut self) {
        let items = self.build_comment_navigator_items();
        let root = items
            .get(self.comment_navigator_state.selected())
            .and_then(|item| self.local_navigator_comment(&item.key))
            .map(|comment| thread::thread_root(comment).to_string());
        match root {
            Some(root) => self.toggle_dismiss(&root),
            None => self.set_warning("Select an agent comment to dismiss it"),
        }
    }

    /// `x` in `:summary`: toggle the selected entry's thread.
    pub fn toggle_dismiss_of_selected_summary_entry(&mut self) {
        let root = match self
            .summary_state
            .seen_targets
            .get(self.summary_state.selected_comment)
            .cloned()
            .flatten()
        {
            Some(SeenTarget::LocalThread(root)) => Some(root),
            _ => None,
        };
        match root {
            Some(root) => self.toggle_dismiss(&root),
            None => self.set_warning("Select an agent comment to dismiss it"),
        }
    }

    /// Dismiss the thread `root_id`, or restore it when it is dismissed.
    /// Only a thread someone else started and that is still a draft can be
    /// dismissed: the reviewer's own comments are deleted with `dd`, and a
    /// pushed one is the forge's.
    fn toggle_dismiss(&mut self, root_id: &str) {
        let Some(first) = self.thread_first_comment(root_id) else {
            self.set_warning("That comment no longer exists");
            return;
        };
        let restoring = first.dismissed;
        if !restoring && (first.author == self.username || first.is_locked()) {
            self.set_message(
                "Only an agent's draft thread can be dismissed; dd deletes your own comments",
            );
            return;
        }
        thread::set_thread_dismissed(&mut self.session, root_id, !restoring);
        self.dirty = true;
        self.set_message(if restoring {
            "Restored the thread"
        } else {
            "Dismissed the thread; x in :summary (All) restores it"
        });
        self.rebuild_annotations();
        self.summary_state.selection_needs_scroll = true;
    }
}
