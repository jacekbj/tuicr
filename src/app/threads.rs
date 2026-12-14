//! Replying in local comment threads from the TUI (`a`).
//!
//! The thread logic lives in `crate::model::thread`; this file only starts a
//! reply at the comment under the cursor and saves it.

use super::*;
use crate::model::review::CommentLocation;
use crate::model::thread;

impl App {
    /// Start a reply in the thread of the local comment under the cursor. The
    /// input box opens where a new comment at that spot would.
    pub fn reply_to_comment_at_cursor(&mut self) {
        if self.cursor_on_locked_comment() {
            let forge = self.forge_display_name();
            self.set_message(format!(
                "Comment already pushed to {forge} — read only in tuicr"
            ));
            return;
        }
        let Some(location) = self.find_comment_at_cursor() else {
            if self.cursor_on_remote_thread() {
                let forge = self.forge_display_name();
                self.set_message(format!("{forge} comment — read only in tuicr"));
            } else {
                self.set_message("No comment at cursor to reply to");
            }
            return;
        };
        let Some(comment) = self.session.comment_at(&location) else {
            self.set_message("No comment at cursor to reply to");
            return;
        };
        let root_id = thread::thread_root(comment).to_string();
        let author = comment.author.clone();

        match location {
            CommentLocation::Review { .. } => self.enter_review_comment_mode(),
            CommentLocation::File { .. } => self.enter_comment_mode(true, None),
            CommentLocation::Line { line, side, .. } => {
                self.enter_comment_mode(false, Some((line, side)));
                self.comment_line_range = None;
            }
        }
        self.reply_to_comment_id = Some(root_id);
        self.set_message(format!("Replying to @{author}"));
    }

    /// Save the comment being written as a reply in the thread of `root_id`.
    pub(in crate::app) fn save_reply(&mut self, root_id: &str, content: &str) {
        let result = thread::add_reply_to_session(
            &mut self.session,
            root_id,
            content,
            self.comment_type.clone(),
            &self.username,
        );
        match result {
            Ok(_) => {
                self.dirty = true;
                match self.save_current_session_merging_external() {
                    Ok(_) => self.set_message("Reply added"),
                    Err(e) => self.set_error(format!("Reply added; autosave failed: {e}")),
                }
            }
            Err(e) => self.set_error(format!("Error: Could not save reply: {e}")),
        }
        self.rebuild_annotations();
        self.exit_comment_mode();
    }

    /// `:clearc <type>...`: delete every local comment of these types, with
    /// the replies of those that start a thread. Reviewed marks stay.
    pub fn clear_comment_types(&mut self, type_ids: &[&str]) {
        let types: Vec<CommentType> = type_ids.iter().map(|id| CommentType::from_id(id)).collect();
        let removed = thread::clear_comment_types(&mut self.session, &types);
        let names = type_ids.join(", ");
        if removed == 0 {
            self.set_message(format!("No comments of type {names} to clear"));
            return;
        }
        self.dirty = true;
        self.rebuild_annotations();
        let s = if removed == 1 { "" } else { "s" };
        self.set_message(format!("Cleared {removed} comment{s} (types: {names})"));
    }
}
