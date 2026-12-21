//! Local comment threads.
//!
//! A thread is a comment plus the comments whose `reply_to` names it. Threads
//! are one level deep: a reply to a reply points at the thread's first
//! comment. A reply is stored in the same list as its first comment
//! (`review_comments`, a file's `file_comments`, or one line's
//! `line_comments`), right after the thread's last comment, so every loop
//! that walks a list in order already sees a thread's comments together.
//!
//! Threads stay local: replies, and threads whose first comment has the
//! `ask` type, are left out of forge submits and the export ([`is_shared`]).
//! A session without replies or `ask` comments behaves as it did before
//! threads existed.

use std::path::{Path, PathBuf};

use crate::error::{Result, TuicrError};
use crate::model::{Comment, CommentType, ReviewSession};

/// Comment type id of a question for an agent session that watches the review
/// (`tuicr review watch`). Threads that start with one stay local.
pub const ASK_TYPE_ID: &str = "ask";

/// Whether `comment_type` is the [`ASK_TYPE_ID`] type.
pub fn is_ask(comment_type: &CommentType) -> bool {
    matches!(comment_type, CommentType::Custom(id) if id.eq_ignore_ascii_case(ASK_TYPE_ID))
}

/// Id of the first comment of the thread `comment` belongs to.
pub fn thread_root(comment: &Comment) -> &str {
    comment.reply_to.as_deref().unwrap_or(&comment.id)
}

/// Whether the comment is submitted to the forge and included in the export:
/// it starts a thread, and that thread is not a question for an agent and not
/// dismissed.
pub fn is_shared(comment: &Comment) -> bool {
    comment.reply_to.is_none() && !is_ask(&comment.comment_type) && !comment.dismissed
}

/// Whether the session holds a comment that [`is_shared`]. Without replies
/// or `ask` comments this is the same as having any comment.
pub fn has_shared_comments(session: &ReviewSession) -> bool {
    comment_lists(session)
        .into_iter()
        .any(|(_, comments)| comments.iter().any(is_shared))
}

/// Number of replies to the comment with `id` in `comments`.
pub fn reply_count(comments: &[Comment], id: &str) -> usize {
    comments
        .iter()
        .filter(|c| c.reply_to.as_deref() == Some(id))
        .count()
}

/// Insert `reply` after the last comment of its thread, or at the end when
/// the thread's first comment is not in `comments`.
pub fn insert_reply(comments: &mut Vec<Comment>, reply: Comment) {
    let root = thread_root(&reply).to_string();
    let end = comments
        .iter()
        .rposition(|c| thread_root(c) == root)
        .map_or(comments.len(), |idx| idx + 1);
    comments.insert(end, reply);
}

/// Move every reply right after its thread's first comment, keeping the order
/// of threads and of replies within a thread. A reply whose first comment is
/// not in `comments` stays where it is. Returns whether anything moved.
///
/// Repairs lists saved before external merges kept threads together.
pub fn group_threads(comments: &mut Vec<Comment>) -> bool {
    let order: Vec<usize> = {
        let roots: std::collections::HashSet<&str> = comments
            .iter()
            .filter(|c| c.reply_to.is_none())
            .map(|c| c.id.as_str())
            .collect();
        let mut order = Vec::with_capacity(comments.len());
        for (idx, comment) in comments.iter().enumerate() {
            match comment.reply_to.as_deref() {
                // Placed after its first comment.
                Some(root) if roots.contains(root) => {}
                Some(_) => order.push(idx),
                None => {
                    order.push(idx);
                    order.extend(
                        comments
                            .iter()
                            .enumerate()
                            .filter(|(_, c)| c.reply_to.as_deref() == Some(comment.id.as_str()))
                            .map(|(reply_idx, _)| reply_idx),
                    );
                }
            }
        }
        order
    };
    if order.iter().copied().eq(0..comments.len()) {
        return false;
    }
    let mut slots: Vec<Option<Comment>> = std::mem::take(comments).into_iter().map(Some).collect();
    *comments = order
        .into_iter()
        .filter_map(|idx| slots[idx].take())
        .collect();
    true
}

/// [`group_threads`] on every comment list of the session. Returns how many
/// lists changed.
pub fn group_session_threads(session: &mut ReviewSession) -> usize {
    let mut changed = usize::from(group_threads(&mut session.review_comments));
    for review in session.files.values_mut() {
        changed += usize::from(group_threads(&mut review.file_comments));
        for comments in review.line_comments.values_mut() {
            changed += usize::from(group_threads(comments));
        }
    }
    changed
}

/// Remove the comment with `id` and, when it starts a thread, its replies.
/// Returns the number of comments removed.
pub fn remove_with_replies(comments: &mut Vec<Comment>, id: &str) -> usize {
    let before = comments.len();
    comments.retain(|c| c.id != id && c.reply_to.as_deref() != Some(id));
    before - comments.len()
}

/// Where a local comment lives in a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListLocation {
    Review,
    File { path: PathBuf },
    Line { path: PathBuf, line: u32 },
}

impl ListLocation {
    pub fn path(&self) -> Option<&Path> {
        match self {
            ListLocation::Review => None,
            ListLocation::File { path } | ListLocation::Line { path, .. } => Some(path),
        }
    }

    pub fn line(&self) -> Option<u32> {
        match self {
            ListLocation::Line { line, .. } => Some(*line),
            _ => None,
        }
    }
}

/// Every comment list in the session with its location: review comments
/// first, then files and lines sorted by path and line.
pub fn comment_lists(session: &ReviewSession) -> Vec<(ListLocation, &Vec<Comment>)> {
    let mut lists = vec![(ListLocation::Review, &session.review_comments)];
    let mut paths: Vec<&PathBuf> = session.files.keys().collect();
    paths.sort();
    for path in paths {
        let review = &session.files[path];
        lists.push((
            ListLocation::File { path: path.clone() },
            &review.file_comments,
        ));
        let mut lines: Vec<&u32> = review.line_comments.keys().collect();
        lines.sort();
        for line in lines {
            lists.push((
                ListLocation::Line {
                    path: path.clone(),
                    line: *line,
                },
                &review.line_comments[line],
            ));
        }
    }
    lists
}

/// The list holding the comment with `id`, and where it is.
pub fn find_comment<'a>(
    session: &'a ReviewSession,
    id: &str,
) -> Option<(ListLocation, &'a Comment)> {
    comment_lists(session)
        .into_iter()
        .find_map(|(location, comments)| {
            comments
                .iter()
                .find(|c| c.id == id)
                .map(|comment| (location, comment))
        })
}

fn comment_list_mut<'a>(
    session: &'a mut ReviewSession,
    location: &ListLocation,
) -> Option<&'a mut Vec<Comment>> {
    match location {
        ListLocation::Review => Some(&mut session.review_comments),
        ListLocation::File { path } => session.files.get_mut(path).map(|r| &mut r.file_comments),
        ListLocation::Line { path, line } => session
            .files
            .get_mut(path)
            .and_then(|r| r.line_comments.get_mut(line)),
    }
}

/// Add a reply to the thread of the comment with `parent_id`. The reply takes
/// the thread's spot (side, line range, commit) from its first comment, or
/// from the parent when the first comment is gone.
pub fn add_reply_to_session(
    session: &mut ReviewSession,
    parent_id: &str,
    content: &str,
    comment_type: CommentType,
    author: &str,
) -> Result<Comment> {
    let content = content.trim();
    if content.is_empty() {
        return Err(TuicrError::InvalidInput(
            "comment cannot be empty".to_string(),
        ));
    }
    let (location, parent) = find_comment(session, parent_id).ok_or_else(|| {
        TuicrError::InvalidInput(format!("no comment with id {parent_id} in this session"))
    })?;
    let root_id = thread_root(parent).to_string();
    let comments = comment_lists(session)
        .into_iter()
        .find(|(l, _)| *l == location)
        .map(|(_, comments)| comments)
        .expect("location was just found");
    let anchor = comments.iter().find(|c| c.id == root_id).unwrap_or(parent);

    let mut reply =
        Comment::new(content.to_string(), comment_type, anchor.side).with_author(author);
    reply.line_range = anchor.line_range;
    reply.line_context = anchor.line_context.clone();
    reply.commit_id = anchor.commit_id.clone();
    reply.dismissed = anchor.dismissed;
    reply.reply_to = Some(root_id);

    let comments = comment_list_mut(session, &location).expect("location was just found");
    insert_reply(comments, reply.clone());
    Ok(reply)
}

/// Set the dismissed flag on every comment of the thread that starts with
/// `root_id`. Returns how many comments changed.
pub fn set_thread_dismissed(session: &mut ReviewSession, root_id: &str, dismissed: bool) -> usize {
    fn set(comments: &mut [Comment], root_id: &str, dismissed: bool) -> usize {
        let mut changed = 0;
        for comment in comments
            .iter_mut()
            .filter(|c| thread_root(c) == root_id && c.dismissed != dismissed)
        {
            comment.dismissed = dismissed;
            changed += 1;
        }
        changed
    }
    let mut changed = set(&mut session.review_comments, root_id, dismissed);
    for review in session.files.values_mut() {
        changed += set(&mut review.file_comments, root_id, dismissed);
        for comments in review.line_comments.values_mut() {
            changed += set(comments, root_id, dismissed);
        }
    }
    changed
}

/// Give every reply the dismissed flag of its thread's first comment, so a
/// reply that lands from outside after the thread was dismissed (an agent
/// answering while the reviewer dismisses it) or restored does not show up
/// alone, or stay hidden in a live thread. Returns how many comments
/// changed.
pub fn align_dismissed_replies(session: &mut ReviewSession) -> usize {
    fn align(comments: &mut [Comment]) -> usize {
        let roots: Vec<(String, bool)> = comments
            .iter()
            .filter(|c| c.reply_to.is_none())
            .map(|c| (c.id.clone(), c.dismissed))
            .collect();
        let mut changed = 0;
        for reply in comments.iter_mut() {
            let Some(root_id) = reply.reply_to.as_deref() else {
                continue;
            };
            let Some((_, dismissed)) = roots.iter().find(|(id, _)| id == root_id) else {
                continue;
            };
            if reply.dismissed != *dismissed {
                reply.dismissed = *dismissed;
                changed += 1;
            }
        }
        changed
    }
    let mut changed = align(&mut session.review_comments);
    for review in session.files.values_mut() {
        changed += align(&mut review.file_comments);
        for comments in review.line_comments.values_mut() {
            changed += align(comments);
        }
    }
    changed
}

/// Delete every comment whose type is in `types`, with the replies of those
/// that start a thread. Comments already pushed to the forge, and dismissed
/// ones, are kept.
/// Returns the number of comments removed.
pub fn clear_comment_types(session: &mut ReviewSession, types: &[CommentType]) -> usize {
    fn clear(comments: &mut Vec<Comment>, types: &[CommentType]) -> usize {
        let ids: Vec<String> = comments
            .iter()
            .filter(|c| !c.is_locked() && !c.dismissed && types.contains(&c.comment_type))
            .map(|c| c.id.clone())
            .collect();
        let mut removed = 0;
        for id in ids {
            // Replies of a pushed first comment are local drafts too.
            let locked_root = comments.iter().any(|c| c.id == id && c.is_locked());
            if locked_root {
                continue;
            }
            removed += remove_with_replies(comments, &id);
        }
        removed
    }

    let mut removed = clear(&mut session.review_comments, types);
    for review in session.files.values_mut() {
        removed += clear(&mut review.file_comments, types);
        for comments in review.line_comments.values_mut() {
            removed += clear(comments, types);
        }
        review.line_comments.retain(|_, v| !v.is_empty());
    }
    removed
}

/// One thread: where it is and its comments, first comment first.
#[derive(Debug, Clone)]
pub struct Thread<'a> {
    pub location: ListLocation,
    pub comments: Vec<&'a Comment>,
}

/// Every thread in the session, in [`comment_lists`] order. A reply whose
/// first comment is gone forms a thread of its own.
pub fn threads(session: &ReviewSession) -> Vec<Thread<'_>> {
    let mut out = Vec::new();
    for (location, comments) in comment_lists(session) {
        let mut roots: Vec<&str> = Vec::new();
        for comment in comments {
            let root = thread_root(comment);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        for root in roots {
            out.push(Thread {
                location: location.clone(),
                comments: comments.iter().filter(|c| thread_root(c) == root).collect(),
            });
        }
    }
    out
}

/// Threads that hold a comment of `ask_type`, are not dismissed, and whose
/// newest comment is not by `agent`: the questions an agent watching the
/// review still has to answer.
pub fn threads_waiting_for<'a>(
    session: &'a ReviewSession,
    ask_type: &CommentType,
    agent: &str,
) -> Vec<Thread<'a>> {
    threads(session)
        .into_iter()
        .filter(|thread| {
            thread.comments.iter().any(|c| &c.comment_type == ask_type)
                && !thread.comments.iter().any(|c| c.dismissed)
                && thread
                    .comments
                    .last()
                    .is_some_and(|last| last.author != agent)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FileStatus, LineSide, SessionDiffSource};

    fn custom(id: &str) -> CommentType {
        CommentType::Custom(id.to_string())
    }

    fn comment(content: &str, comment_type: CommentType, author: &str) -> Comment {
        Comment::new(content.to_string(), comment_type, Some(LineSide::New)).with_author(author)
    }

    fn session_with_line(comments: Vec<Comment>) -> ReviewSession {
        let mut session = ReviewSession::new(
            PathBuf::from("/repo"),
            "abc".to_string(),
            None,
            SessionDiffSource::WorkingTree,
        );
        session.add_file(PathBuf::from("src/lib.rs"), FileStatus::Modified, 0);
        session
            .files
            .get_mut(Path::new("src/lib.rs"))
            .unwrap()
            .line_comments
            .insert(10, comments);
        session
    }

    fn line(session: &ReviewSession) -> &Vec<Comment> {
        &session.files[Path::new("src/lib.rs")].line_comments[&10]
    }

    #[test]
    fn group_threads_moves_replies_under_their_first_comment() {
        let first = comment("first", CommentType::None, "user");
        let second = comment("second", CommentType::None, "user");
        let mut answer = comment("answer", custom("reply"), "Claude");
        answer.reply_to = Some(first.id.clone());
        let mut follow_up = comment("follow up", custom("reply"), "user");
        follow_up.reply_to = Some(first.id.clone());
        let mut orphan = comment("orphan", custom("reply"), "Claude");
        orphan.reply_to = Some("gone".to_string());
        let mut comments = vec![first, orphan, second, answer, follow_up];

        assert!(group_threads(&mut comments));
        let contents: Vec<&str> = comments.iter().map(|c| c.content.as_str()).collect();
        assert_eq!(
            contents,
            ["first", "answer", "follow up", "orphan", "second"]
        );
        assert!(!group_threads(&mut comments), "grouped list changed again");
    }

    #[test]
    fn reply_goes_after_its_thread_not_at_the_end_of_the_line() {
        let first = comment("first", CommentType::None, "user");
        let second = comment("second", CommentType::None, "user");
        let first_id = first.id.clone();
        let mut session = session_with_line(vec![first, second]);

        let reply =
            add_reply_to_session(&mut session, &first_id, "answer", custom("reply"), "Claude")
                .unwrap();

        let contents: Vec<&str> = line(&session).iter().map(|c| c.content.as_str()).collect();
        assert_eq!(contents, ["first", "answer", "second"]);
        assert_eq!(reply.reply_to.as_deref(), Some(first_id.as_str()));
        assert_eq!(reply.side, Some(LineSide::New));
    }

    #[test]
    fn reply_to_a_reply_joins_the_same_thread() {
        let first = comment("q", custom("ask"), "user");
        let first_id = first.id.clone();
        let mut session = session_with_line(vec![first]);
        let answer =
            add_reply_to_session(&mut session, &first_id, "a", custom("reply"), "Claude").unwrap();

        let follow_up =
            add_reply_to_session(&mut session, &answer.id, "and?", CommentType::None, "user")
                .unwrap();

        assert_eq!(follow_up.reply_to.as_deref(), Some(first_id.as_str()));
        let contents: Vec<&str> = line(&session).iter().map(|c| c.content.as_str()).collect();
        assert_eq!(contents, ["q", "a", "and?"]);
    }

    #[test]
    fn reply_to_an_unknown_comment_is_an_error() {
        let mut session = session_with_line(vec![comment("x", CommentType::None, "user")]);
        assert!(add_reply_to_session(&mut session, "nope", "a", CommentType::None, "u").is_err());
    }

    #[test]
    fn removing_a_first_comment_removes_its_replies_only() {
        let first = comment("q", CommentType::None, "user");
        let other = comment("other", CommentType::None, "user");
        let first_id = first.id.clone();
        let mut session = session_with_line(vec![first, other]);
        add_reply_to_session(&mut session, &first_id, "a", CommentType::None, "Claude").unwrap();

        let comments = &mut session
            .files
            .get_mut(Path::new("src/lib.rs"))
            .unwrap()
            .line_comments
            .get_mut(&10)
            .unwrap();
        assert_eq!(remove_with_replies(comments, &first_id), 2);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].content, "other");
    }

    #[test]
    fn shared_comments_exclude_replies_and_ask_threads() {
        let normal = comment("n", custom("issue"), "user");
        let ask = comment("q", custom("ask"), "user");
        let mut reply = comment("r", custom("reply"), "Claude");
        reply.reply_to = Some(normal.id.clone());

        assert!(is_shared(&normal));
        assert!(!is_shared(&ask));
        assert!(!is_shared(&reply));
        assert!(is_shared(&comment("u", CommentType::None, "user")));
    }

    #[test]
    fn clearing_types_keeps_a_normal_first_comment_and_drops_ask_threads() {
        let normal = comment("finding", custom("issue"), "user");
        let ask = comment("question", custom("ask"), "user");
        let normal_id = normal.id.clone();
        let ask_id = ask.id.clone();
        let mut session = session_with_line(vec![normal, ask]);
        add_reply_to_session(&mut session, &normal_id, "why?", custom("ask"), "user").unwrap();
        add_reply_to_session(
            &mut session,
            &normal_id,
            "because",
            custom("reply"),
            "Claude",
        )
        .unwrap();
        add_reply_to_session(&mut session, &ask_id, "answer", CommentType::None, "Claude").unwrap();

        let removed = clear_comment_types(&mut session, &[custom("ask"), custom("reply")]);

        assert_eq!(removed, 4);
        let contents: Vec<&str> = line(&session).iter().map(|c| c.content.as_str()).collect();
        assert_eq!(contents, ["finding"]);
    }

    #[test]
    fn waiting_threads_are_ask_threads_whose_newest_comment_is_not_the_agent() {
        let ask = comment("q", custom("ask"), "user");
        let normal = comment("n", custom("issue"), "user");
        let ask_id = ask.id.clone();
        let mut session = session_with_line(vec![ask, normal]);

        let waiting = threads_waiting_for(&session, &custom("ask"), "Claude");
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].comments[0].content, "q");
        assert_eq!(waiting[0].location.line(), Some(10));

        add_reply_to_session(&mut session, &ask_id, "a", custom("reply"), "Claude").unwrap();
        assert!(threads_waiting_for(&session, &custom("ask"), "Claude").is_empty());

        add_reply_to_session(&mut session, &ask_id, "more?", CommentType::None, "user").unwrap();
        let waiting = threads_waiting_for(&session, &custom("ask"), "Claude");
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].comments.len(), 3);
    }

    #[test]
    fn reply_to_is_left_out_of_json_when_absent() {
        let c = comment("x", CommentType::None, "user");
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("reply_to"));
        let back: Comment = serde_json::from_str(&json).unwrap();
        assert_eq!(back.reply_to, None);
    }
}
