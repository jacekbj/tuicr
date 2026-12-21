use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::error::{Result, TuicrError};
use crate::model::{
    AgentUnmark, ClearScope, Comment, CommentType, LineRange, LineSide, ReviewGuide, ReviewSession,
};
use crate::persistence::manifest::{ManifestEntry, ManifestKind};
use crate::persistence::storage;
pub use crate::persistence::storage::DeleteOutcome;

/// File-backed access to persisted tuicr review sessions.
#[derive(Debug, Clone, Default)]
pub struct ReviewStore {
    reviews_dir: Option<PathBuf>,
}

impl ReviewStore {
    /// Use tuicr's platform data directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Use an explicit reviews directory. This is primarily useful for
    /// wrappers, tests, and tools that want isolated session storage.
    pub fn with_reviews_dir(reviews_dir: impl Into<PathBuf>) -> Self {
        Self {
            reviews_dir: Some(reviews_dir.into()),
        }
    }

    /// List persisted sessions for a repo selector — a checkout path or a
    /// forge coordinate like `owner/repo`. A checkout path matches its own
    /// local sessions and, via its `origin` remote, any PR sessions for the
    /// same repo; a coordinate matches local and PR sessions by `owner/repo`.
    pub fn list_sessions_for_repo(
        &self,
        selector: impl AsRef<Path>,
    ) -> Result<Vec<SessionSummary>> {
        let reviews_dir = self.reviews_dir()?;
        let entries = storage::list_sessions_for_selector_in_dir(&reviews_dir, selector.as_ref())?;
        let active_paths = storage::active_session_paths_in_dir(&reviews_dir)?;
        Ok(entries
            .into_iter()
            .map(|(slug, entry)| summary_from_entry(&reviews_dir, &active_paths, slug, entry))
            .collect())
    }

    /// List every persisted session, local and PR, newest first. Backs
    /// `tuicr review list --all` for when the caller does not know the repo.
    pub fn list_all_sessions(&self) -> Result<Vec<SessionSummary>> {
        let reviews_dir = self.reviews_dir()?;
        let entries = storage::list_all_sessions_in_dir(&reviews_dir)?;
        let active_paths = storage::active_session_paths_in_dir(&reviews_dir)?;
        Ok(entries
            .into_iter()
            .map(|(slug, entry)| summary_from_entry(&reviews_dir, &active_paths, slug, entry))
            .collect())
    }

    /// Resolve a PR session to its [`SessionRef`] from a PR slug
    /// (`gh:owner/repo/pr/<n>`). Returns `None` when no PR session is
    /// persisted for that slug.
    pub fn resolve_pr_session(&self, slug: &str) -> Result<Option<SessionRef>> {
        let reviews_dir = self.reviews_dir()?;
        Ok(storage::pr_session_path_in_dir(&reviews_dir, slug)?.map(SessionRef::from_path))
    }

    /// Load a persisted review session.
    pub fn get_review(&self, session_ref: &SessionRef) -> Result<ReviewSession> {
        storage::load_session(session_ref.path())
    }

    /// Add a local draft comment to a persisted session and save it.
    pub fn add_comment(
        &self,
        session_ref: &SessionRef,
        request: AddCommentRequest,
    ) -> Result<Comment> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, comment) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                add_comment_to_session(session, request)
            })?;
        Ok(comment)
    }

    /// Delete one comment by id from a persisted session.
    /// Delete a draft comment. A comment of a dismissed thread is refused
    /// unless `force`: it is the record that keeps a later review from
    /// raising the same finding again.
    pub fn delete_comment(
        &self,
        session_ref: &SessionRef,
        comment_id: &str,
        force: bool,
    ) -> Result<bool> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, removed) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                let Some(location) = session.find_comment_by_id(comment_id) else {
                    return Ok(false);
                };
                let dismissed = session
                    .comment_at(&location)
                    .is_some_and(|comment| comment.dismissed);
                if dismissed && !force {
                    return Err(TuicrError::InvalidInput(format!(
                        "comment '{comment_id}' is dismissed: keep it so the finding is not \
                         raised again, or pass --force to delete it"
                    )));
                }
                if session.remove_comment(&location) {
                    Ok(true)
                } else {
                    let forge = session
                        .pr_session_key
                        .as_ref()
                        .map(|key| key.repository.display_name())
                        .unwrap_or_else(|| "the forge".to_string());
                    Err(TuicrError::InvalidInput(format!(
                        "Comment already pushed to {forge} — read only in tuicr"
                    )))
                }
            })?;
        Ok(removed)
    }

    /// Add a reply to the thread of the comment with `parent_id`. Returns the
    /// saved session with the reply.
    pub fn add_reply(
        &self,
        session_ref: &SessionRef,
        parent_id: &str,
        content: &str,
        comment_type: CommentType,
        author: &str,
    ) -> Result<(ReviewSession, Comment)> {
        let reviews_dir = self.reviews_dir()?;
        storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
            crate::model::thread::add_reply_to_session(
                session,
                parent_id,
                content,
                comment_type,
                author,
            )
        })
    }

    /// Delete the comments of these types from a persisted session, with the
    /// replies of those that start a thread.
    pub fn clear_comment_types(
        &self,
        session_ref: &SessionRef,
        types: &[CommentType],
    ) -> Result<usize> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, cleared) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                Ok(crate::model::thread::clear_comment_types(session, types))
            })?;
        Ok(cleared)
    }

    /// Clear comments from a persisted session.
    pub fn clear_comments(
        &self,
        session_ref: &SessionRef,
        scope: ClearScope,
    ) -> Result<(usize, usize)> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, counts) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                Ok(session.clear_comments(scope))
            })?;
        Ok(counts)
    }

    /// Mark hunks reviewed on an agent's behalf and save the session. See
    /// [`mark_hunks_in_session`].
    pub fn mark_hunks(
        &self,
        session_ref: &SessionRef,
        ids: &[String],
        by: &str,
        reason: &str,
    ) -> Result<MarkHunksOutcome> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, outcome) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                mark_hunks_in_session(session, ids, by, reason)
            })?;
        Ok(outcome)
    }

    /// Remove an agent's hunk marks and save the session. See
    /// [`unmark_hunks_in_session`].
    pub fn unmark_hunks(
        &self,
        session_ref: &SessionRef,
        selector: &UnmarkSelector,
    ) -> Result<UnmarkHunksOutcome> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, outcome) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                unmark_hunks_in_session(session, selector)
            })?;
        Ok(outcome)
    }

    /// Store a review guide, replacing the one there, and save the session.
    /// See [`set_guide_in_session`].
    pub fn set_guide(
        &self,
        session_ref: &SessionRef,
        guide: ReviewGuide,
    ) -> Result<SetGuideOutcome> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, outcome) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                set_guide_in_session(session, guide)
            })?;
        Ok(outcome)
    }

    /// Remove the review guide and save the session. Returns whether there
    /// was one.
    pub fn clear_guide(&self, session_ref: &SessionRef) -> Result<bool> {
        let reviews_dir = self.reviews_dir()?;
        let (_session, cleared) =
            storage::update_session_in_dir(session_ref.path(), &reviews_dir, |session| {
                Ok(clear_guide_in_session(session))
            })?;
        Ok(cleared)
    }

    /// Delete a persisted session and prune its manifest entry, unless a
    /// live tuicr has it open (checked at delete time, under the storage
    /// lock). A file already gone from disk still has its manifest entry
    /// pruned and reports [`DeleteOutcome::Missing`].
    ///
    /// Unlike quit-time cleanup this also discards sessions that carry
    /// comments, so callers are expected to confirm first.
    pub fn delete_review(&self, session_ref: &SessionRef) -> Result<DeleteOutcome> {
        let reviews_dir = self.reviews_dir()?;
        storage::delete_inactive_session_in_dir(session_ref.path(), &reviews_dir)
    }

    /// Delete a persisted session this process itself has open.
    ///
    /// The registration this process wrote does not block the delete, while a
    /// registration from any other live tuicr still reports
    /// [`DeleteOutcome::Active`]. The owning TUI must also drop its in-memory
    /// copy (as the Sessions tab does), or its next save writes the review
    /// back.
    pub fn delete_open_review(&self, session_ref: &SessionRef) -> Result<DeleteOutcome> {
        let reviews_dir = self.reviews_dir()?;
        storage::delete_inactive_session_except_own_pid_in_dir(session_ref.path(), &reviews_dir)
    }

    /// Save a session through this store's storage root.
    pub fn save_review(&self, session: &ReviewSession) -> Result<SessionRef> {
        let reviews_dir = self.reviews_dir()?;
        storage::save_session_in_dir(session, &reviews_dir).map(SessionRef::from_path)
    }

    fn reviews_dir(&self) -> Result<PathBuf> {
        match &self.reviews_dir {
            Some(path) => Ok(path.clone()),
            None => storage::get_reviews_dir(),
        }
    }
}

/// Build a [`SessionSummary`] from a manifest entry, resolving its absolute
/// path and active state. Shared by the per-repo and `--all` listings.
fn summary_from_entry(
    reviews_dir: &Path,
    active_paths: &std::collections::HashSet<PathBuf>,
    slug: String,
    entry: ManifestEntry,
) -> SessionSummary {
    let path = reviews_dir.join(entry.path);
    let active = active_paths.contains(&storage::normalize_path_for_comparison(&path));
    let kind = match entry.kind {
        ManifestKind::Local => SessionKind::Local,
        ManifestKind::Pr { .. } => SessionKind::Pr,
    };
    // A legacy hostless manifest key for a non-default host only resolves
    // through its `@host` form, which the file's own key supplies.
    let slug = if kind == SessionKind::Pr {
        storage::load_session(&path)
            .ok()
            .and_then(|s| storage::session_marker_slug(&s).ok())
            .filter(|marker| {
                marker
                    .strip_prefix(&slug)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
            })
            .unwrap_or(slug)
    } else {
        slug
    };
    SessionSummary {
        session_ref: SessionRef::from_path(path),
        slug,
        kind,
        updated_at: entry.updated_at,
        comment_count: entry.display.comment_count,
        reviewed_count: entry.display.reviewed_count,
        file_count: entry.display.file_count,
        anchor: entry.display.anchor,
        active,
    }
}

/// Opaque reference to a persisted review session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionRef {
    path: PathBuf,
}

impl SessionRef {
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Whether a persisted session tracks a local checkout or a forge PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Local,
    Pr,
}

impl SessionKind {
    pub fn id(self) -> &'static str {
        match self {
            SessionKind::Local => "local",
            SessionKind::Pr => "pr",
        }
    }
}

/// Lightweight metadata for a persisted session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub session_ref: SessionRef,
    pub slug: String,
    pub kind: SessionKind,
    pub updated_at: DateTime<Utc>,
    pub comment_count: usize,
    pub reviewed_count: usize,
    pub file_count: usize,
    pub anchor: String,
    pub active: bool,
}

/// Request to add a local draft comment to a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddCommentRequest {
    pub target: CommentTarget,
    pub content: String,
    pub comment_type: CommentType,
    /// Author to stamp on the resulting comment. Caller is responsible for
    /// picking a sensible default (`Comment::DEFAULT_AUTHOR`) when none is
    /// supplied.
    pub author: String,
    /// Commit SHA to stamp on the comment when it was created while the
    /// inline commit selector showed exactly one commit. `None` for
    /// review-level comments and full-range selections. Library callers
    /// (the `review add` CLI) leave this `None`.
    pub commit_id: Option<String>,
}

/// Where a new local draft comment should be attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentTarget {
    Review,
    File {
        path: PathBuf,
    },
    Line {
        path: PathBuf,
        line: u32,
        side: LineSide,
    },
    LineRange {
        path: PathBuf,
        range: LineRange,
        side: LineSide,
    },
}

/// Add a local draft comment to an in-memory session.
///
/// This is the shared primitive used by the TUI and by [`ReviewStore`].
pub fn add_comment_to_session(
    session: &mut ReviewSession,
    request: AddCommentRequest,
) -> Result<Comment> {
    let content = request.content.trim().to_string();
    if content.is_empty() {
        return Err(TuicrError::InvalidInput(
            "comment cannot be empty".to_string(),
        ));
    }

    let author = request.author;
    let commit_id = request.commit_id;
    let comment = match request.target {
        CommentTarget::Review => {
            let comment = Comment::new(content, request.comment_type, None).with_author(author);
            session.review_comments.push(comment.clone());
            comment
        }
        CommentTarget::File { path } => {
            let review = file_review_mut(session, &path)?;
            let mut comment = Comment::new(content, request.comment_type, None).with_author(author);
            if let Some(sha) = &commit_id {
                comment = comment.with_commit_id(sha.clone());
            }
            review.add_file_comment(comment.clone());
            comment
        }
        CommentTarget::Line { path, line, side } => {
            let review = file_review_mut(session, &path)?;
            let mut comment =
                Comment::new(content, request.comment_type, Some(side)).with_author(author);
            if let Some(sha) = &commit_id {
                comment = comment.with_commit_id(sha.clone());
            }
            review.add_line_comment(line, comment.clone());
            comment
        }
        CommentTarget::LineRange { path, range, side } => {
            let review = file_review_mut(session, &path)?;
            let mut comment =
                Comment::new_with_range(content, request.comment_type, Some(side), range)
                    .with_author(author);
            if let Some(sha) = &commit_id {
                comment = comment.with_commit_id(sha.clone());
            }
            review.add_line_comment(range.end, comment.clone());
            comment
        }
    };

    session.updated_at = Utc::now();
    Ok(comment)
}

/// Split a hunk id, `<path>@<hunk key>`, on its last `@`: a path may hold
/// `@`, a hunk key never does.
pub fn parse_hunk_id(id: &str) -> Result<(PathBuf, String)> {
    match id.rsplit_once('@') {
        Some((path, key)) if !path.is_empty() && !key.is_empty() => {
            Ok((PathBuf::from(path), key.to_string()))
        }
        _ => Err(TuicrError::InvalidInput(format!(
            "'{id}' is not a hunk id: expected <path>@<hunk key>, as `tuicr review hunks` prints"
        ))),
    }
}

/// Result of [`mark_hunks_in_session`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkHunksOutcome {
    /// Hunks newly marked reviewed.
    pub marked: usize,
    /// Hunks already reviewed, by anyone: left as they were.
    pub already_reviewed: usize,
    /// Ids whose path is not a file of the session.
    pub unknown: Vec<String>,
}

/// Mark the hunks named by `ids` reviewed on behalf of the agent `by`. The
/// session file alone decides: a key the diff does not hold is harmless, the
/// TUI prunes it on load. Nothing is changed when an id is malformed.
pub fn mark_hunks_in_session(
    session: &mut ReviewSession,
    ids: &[String],
    by: &str,
    reason: &str,
) -> Result<MarkHunksOutcome> {
    let reason =
        crate::model::HunkMark::normalize_reason(reason).map_err(TuicrError::InvalidInput)?;
    let parsed = ids
        .iter()
        .map(|id| parse_hunk_id(id))
        .collect::<Result<Vec<_>>>()?;
    let mut outcome = MarkHunksOutcome::default();
    for (id, (path, key)) in ids.iter().zip(parsed) {
        match session.mark_hunks_by_agent(&path, [key], by, &reason) {
            Some((marked, already)) => {
                outcome.marked += marked;
                outcome.already_reviewed += already;
            }
            None => outcome.unknown.push(id.clone()),
        }
    }
    Ok(outcome)
}

/// Which agent marks [`unmark_hunks_in_session`] removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnmarkSelector {
    /// The marks of these hunk ids.
    Ids(Vec<String>),
    /// Every mark whose reason is exactly this.
    Reason(String),
    /// Every agent mark.
    All,
}

/// Result of [`unmark_hunks_in_session`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnmarkHunksOutcome {
    /// Agent marks removed.
    pub unmarked: usize,
    /// Selected hunks the reviewer marked: still reviewed.
    pub left_user_marks: usize,
    /// Selected hunks that were not marked reviewed.
    pub not_marked: usize,
}

/// Remove agent marks from the session. The reviewer's own marks are never
/// touched. Nothing is changed when an id is malformed.
pub fn unmark_hunks_in_session(
    session: &mut ReviewSession,
    selector: &UnmarkSelector,
) -> Result<UnmarkHunksOutcome> {
    let mut outcome = UnmarkHunksOutcome::default();
    match selector {
        UnmarkSelector::Ids(ids) => {
            let parsed = ids
                .iter()
                .map(|id| parse_hunk_id(id))
                .collect::<Result<Vec<_>>>()?;
            for (path, key) in parsed {
                match session.unmark_agent_hunk(&path, &key) {
                    AgentUnmark::Removed => outcome.unmarked += 1,
                    AgentUnmark::UserMark => outcome.left_user_marks += 1,
                    AgentUnmark::NotMarked => outcome.not_marked += 1,
                }
            }
        }
        UnmarkSelector::Reason(reason) => {
            outcome.unmarked = session.unmark_agent_hunks(Some(reason));
        }
        UnmarkSelector::All => outcome.unmarked = session.unmark_agent_hunks(None),
    }
    Ok(outcome)
}

/// Result of [`set_guide_in_session`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SetGuideOutcome {
    pub stops: usize,
    pub hunks: usize,
    /// Whether the session held a guide that this one replaced.
    pub replaced: bool,
}

/// Store `guide` in the session, replacing the one there. Every hunk's path
/// must be a file of the session; otherwise nothing changes. A key the diff
/// does not hold is accepted: the TUI shows that hunk as not in view.
pub fn set_guide_in_session(
    session: &mut ReviewSession,
    guide: ReviewGuide,
) -> Result<SetGuideOutcome> {
    const SHOWN: usize = 5;
    let unknown: Vec<String> = guide
        .stops()
        .iter()
        .flat_map(|stop| &stop.hunks)
        .filter(|hunk| !session.files.contains_key(&hunk.path))
        .map(|hunk| hunk.id())
        .collect();
    if !unknown.is_empty() {
        let mut listed = unknown
            .iter()
            .take(SHOWN)
            .map(|id| format!("'{id}'"))
            .collect::<Vec<_>>()
            .join(", ");
        if unknown.len() > SHOWN {
            listed.push_str(&format!(" and {} more", unknown.len() - SHOWN));
        }
        return Err(TuicrError::InvalidInput(format!(
            "the session has no file for {listed}: take the ids from `tuicr review hunks`"
        )));
    }
    let outcome = SetGuideOutcome {
        stops: guide.stops().len(),
        hunks: guide.hunk_count(),
        replaced: session.guide.is_some(),
    };
    session.guide = Some(guide);
    session.updated_at = Utc::now();
    Ok(outcome)
}

/// Remove the session's guide. Returns whether there was one.
pub fn clear_guide_in_session(session: &mut ReviewSession) -> bool {
    let cleared = session.guide.take().is_some();
    if cleared {
        session.updated_at = Utc::now();
    }
    cleared
}

fn file_review_mut<'a>(
    session: &'a mut ReviewSession,
    path: &Path,
) -> Result<&'a mut crate::model::review::FileReview> {
    session.get_file_mut(&path.to_path_buf()).ok_or_else(|| {
        TuicrError::InvalidInput(format!("session does not contain file {}", path.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::comment::CommentLifecycleState;
    use crate::model::{FileStatus, SessionDiffSource};
    use tempfile::tempdir;

    fn test_session(repo_path: PathBuf) -> ReviewSession {
        let mut session = ReviewSession::new(
            repo_path,
            "abc1234".to_string(),
            Some("main".to_string()),
            SessionDiffSource::WorkingTree,
        );
        session.add_file(PathBuf::from("src/main.rs"), FileStatus::Modified, 0);
        session
    }

    #[test]
    fn should_refuse_to_delete_a_dismissed_comment_unless_forced() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let mut session = test_session(PathBuf::from("/repo"));
        let mut comment = Comment::new("note".to_string(), CommentType::from_id("note"), None);
        comment.dismissed = true;
        let comment_id = comment.id.clone();
        session.review_comments.push(comment);
        let session_ref = store.save_review(&session).unwrap();

        let refused = store.delete_comment(&session_ref, &comment_id, false);

        assert!(refused.unwrap_err().to_string().contains("dismissed"));
        assert_eq!(
            store
                .get_review(&session_ref)
                .unwrap()
                .review_comments
                .len(),
            1
        );
        assert!(
            store
                .delete_comment(&session_ref, &comment_id, true)
                .unwrap()
        );
        assert!(
            store
                .get_review(&session_ref)
                .unwrap()
                .review_comments
                .is_empty()
        );
    }

    #[test]
    fn should_delete_comment_by_id_through_store() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let mut session = test_session(PathBuf::from("/repo"));
        let comment = Comment::new("note".to_string(), CommentType::from_id("note"), None);
        let comment_id = comment.id.clone();
        session.review_comments.push(comment);
        let session_ref = store.save_review(&session).unwrap();

        let deleted = store
            .delete_comment(&session_ref, &comment_id, false)
            .unwrap();

        assert!(deleted);
        let loaded = store.get_review(&session_ref).unwrap();
        assert!(loaded.review_comments.is_empty());
        assert!(
            !store
                .delete_comment(&session_ref, &comment_id, false)
                .unwrap()
        );
    }

    #[test]
    fn should_clear_comments_keeping_review_marks() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let mut session = test_session(PathBuf::from("/repo"));
        session.review_comments.push(Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        let path = PathBuf::from("src/main.rs");
        session.files.get_mut(&path).unwrap().mark_scope_reviewed();
        let session_ref = store.save_review(&session).unwrap();

        let (cleared, unreviewed) = store
            .clear_comments(&session_ref, ClearScope::CommentsOnly)
            .unwrap();

        assert_eq!(cleared, 1);
        assert_eq!(unreviewed, 0);
        let loaded = store.get_review(&session_ref).unwrap();
        assert!(loaded.review_comments.is_empty());
        assert!(loaded.files.get(&path).unwrap().is_scope_reviewed());
    }

    #[test]
    fn should_clear_comments_and_review_marks() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let mut session = test_session(PathBuf::from("/repo"));
        session.review_comments.push(Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        let path = PathBuf::from("src/main.rs");
        session.files.get_mut(&path).unwrap().mark_scope_reviewed();
        let session_ref = store.save_review(&session).unwrap();

        let (cleared, unreviewed) = store
            .clear_comments(&session_ref, ClearScope::CommentsAndReviewed)
            .unwrap();

        assert_eq!(cleared, 1);
        assert_eq!(unreviewed, 1);
        let loaded = store.get_review(&session_ref).unwrap();
        assert!(loaded.review_comments.is_empty());
        assert!(!loaded.files.get(&path).unwrap().is_scope_reviewed());
    }

    #[test]
    fn should_refuse_to_delete_pushed_comment() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let mut session = test_session(PathBuf::from("/repo"));
        let mut comment = Comment::new("note".to_string(), CommentType::from_id("note"), None);
        comment.lifecycle_state = CommentLifecycleState::PushedDraft;
        let comment_id = comment.id.clone();
        session.review_comments.push(comment);
        let session_ref = store.save_review(&session).unwrap();

        let result = store.delete_comment(&session_ref, &comment_id, false);

        assert!(matches!(result, Err(TuicrError::InvalidInput(_))));
        let loaded = store.get_review(&session_ref).unwrap();
        assert_eq!(loaded.review_comments.len(), 1);
    }

    #[test]
    fn should_add_review_level_comment_to_session() {
        let mut session = test_session(PathBuf::from("/repo"));

        let comment = add_comment_to_session(
            &mut session,
            AddCommentRequest {
                target: CommentTarget::Review,
                content: "looks good".to_string(),
                comment_type: CommentType::from_id("praise"),
                author: crate::model::comment::DEFAULT_AUTHOR.to_string(),
                commit_id: None,
            },
        )
        .unwrap();

        assert_eq!(session.review_comments, vec![comment]);
    }

    #[test]
    fn should_add_file_comment_to_session() {
        let mut session = test_session(PathBuf::from("/repo"));

        let comment = add_comment_to_session(
            &mut session,
            AddCommentRequest {
                target: CommentTarget::File {
                    path: PathBuf::from("src/main.rs"),
                },
                content: "file note".to_string(),
                comment_type: CommentType::from_id("note"),
                author: crate::model::comment::DEFAULT_AUTHOR.to_string(),
                commit_id: None,
            },
        )
        .unwrap();

        let review = session.files.get(&PathBuf::from("src/main.rs")).unwrap();
        assert_eq!(review.file_comments, vec![comment]);
    }

    #[test]
    fn should_add_line_range_comment_by_range_end() {
        let mut session = test_session(PathBuf::from("/repo"));
        let range = LineRange::new(10, 12);

        let comment = add_comment_to_session(
            &mut session,
            AddCommentRequest {
                target: CommentTarget::LineRange {
                    path: PathBuf::from("src/main.rs"),
                    range,
                    side: LineSide::New,
                },
                content: "range note".to_string(),
                comment_type: CommentType::from_id("suggestion"),
                author: crate::model::comment::DEFAULT_AUTHOR.to_string(),
                commit_id: None,
            },
        )
        .unwrap();

        let review = session.files.get(&PathBuf::from("src/main.rs")).unwrap();
        assert_eq!(review.line_comments.get(&12), Some(&vec![comment]));
    }

    #[test]
    fn should_reject_unknown_file() {
        let mut session = test_session(PathBuf::from("/repo"));

        let err = add_comment_to_session(
            &mut session,
            AddCommentRequest {
                target: CommentTarget::File {
                    path: PathBuf::from("missing.rs"),
                },
                content: "note".to_string(),
                comment_type: CommentType::from_id("note"),
                author: crate::model::comment::DEFAULT_AUTHOR.to_string(),
                commit_id: None,
            },
        )
        .unwrap_err();

        assert!(matches!(err, TuicrError::InvalidInput(_)));
    }

    #[test]
    fn should_split_a_hunk_id_on_its_last_at_sign() {
        let (path, key) = parse_hunk_id("src/main.rs@hunk-content-v1:00aa:0").unwrap();
        assert_eq!(path, PathBuf::from("src/main.rs"));
        assert_eq!(key, "hunk-content-v1:00aa:0");

        let (path, key) = parse_hunk_id("packages/@scope/pkg/index.ts@k1").unwrap();
        assert_eq!(path, PathBuf::from("packages/@scope/pkg/index.ts"));
        assert_eq!(key, "k1");

        for bad in ["src/main.rs", "@key", "src/main.rs@", ""] {
            assert!(
                matches!(parse_hunk_id(bad), Err(TuicrError::InvalidInput(_))),
                "{bad:?}"
            );
        }
    }

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn should_mark_hunk_ids_counting_reviewed_and_unknown_ones() {
        let mut session = test_session(PathBuf::from("/repo"));
        session
            .get_file_mut(&PathBuf::from("src/main.rs"))
            .unwrap()
            .reviewed_hunks
            .insert("by-user".to_string());

        let outcome = mark_hunks_in_session(
            &mut session,
            &ids(&[
                "src/main.rs@a",
                "src/main.rs@by-user",
                "src/main.rs@a",
                "src/other.rs@a",
            ]),
            "Claude",
            " Imports ",
        )
        .unwrap();

        assert_eq!(
            outcome,
            MarkHunksOutcome {
                marked: 1,
                already_reviewed: 2,
                unknown: ids(&["src/other.rs@a"]),
            }
        );
        let path = PathBuf::from("src/main.rs");
        let mark = session.agent_hunk_mark(&path, "a").unwrap();
        assert_eq!(
            (mark.by.as_str(), mark.reason.as_str()),
            ("Claude", "Imports")
        );
        assert!(session.agent_hunk_mark(&path, "by-user").is_none());
        assert!(session.is_hunk_reviewed(&path, "a"));
    }

    #[test]
    fn should_change_nothing_when_a_hunk_id_is_malformed_or_the_reason_is_bad() {
        let mut session = test_session(PathBuf::from("/repo"));

        let malformed =
            mark_hunks_in_session(&mut session, &ids(&["src/main.rs@a", "oops"]), "c", "r");
        let blank = mark_hunks_in_session(&mut session, &ids(&["src/main.rs@a"]), "c", "  ");
        let long = mark_hunks_in_session(
            &mut session,
            &ids(&["src/main.rs@a"]),
            "c",
            &"x".repeat(121),
        );

        assert!(matches!(malformed, Err(TuicrError::InvalidInput(_))));
        assert!(matches!(blank, Err(TuicrError::InvalidInput(_))));
        assert!(long.unwrap_err().to_string().contains("short label"));
        assert!(!session.has_reviewed_state());
    }

    #[test]
    fn should_unmark_by_id_reason_or_all_leaving_reviewer_marks_alone() {
        let build = || {
            let mut session = test_session(PathBuf::from("/repo"));
            mark_hunks_in_session(&mut session, &ids(&["src/main.rs@a"]), "c", "Imports").unwrap();
            mark_hunks_in_session(&mut session, &ids(&["src/main.rs@b"]), "c", "Fixtures").unwrap();
            session
                .get_file_mut(&PathBuf::from("src/main.rs"))
                .unwrap()
                .reviewed_hunks
                .insert("mine".to_string());
            session
        };

        let mut session = build();
        let by_id = unmark_hunks_in_session(
            &mut session,
            &UnmarkSelector::Ids(ids(&[
                "src/main.rs@a",
                "src/main.rs@mine",
                "src/main.rs@zzz",
            ])),
        )
        .unwrap();
        assert_eq!(
            by_id,
            UnmarkHunksOutcome {
                unmarked: 1,
                left_user_marks: 1,
                not_marked: 1
            }
        );
        assert!(session.is_hunk_reviewed(&PathBuf::from("src/main.rs"), "mine"));
        assert!(session.is_hunk_reviewed(&PathBuf::from("src/main.rs"), "b"));

        let mut session = build();
        let by_reason =
            unmark_hunks_in_session(&mut session, &UnmarkSelector::Reason("Imports".into()))
                .unwrap();
        assert_eq!(by_reason.unmarked, 1);
        assert_eq!(session.agent_marked_hunk_count(), 1);

        let mut session = build();
        let all = unmark_hunks_in_session(&mut session, &UnmarkSelector::All).unwrap();
        assert_eq!(all.unmarked, 2);
        assert!(session.is_hunk_reviewed(&PathBuf::from("src/main.rs"), "mine"));

        let err = unmark_hunks_in_session(&mut session, &UnmarkSelector::Ids(ids(&["bad"])));
        assert!(matches!(err, Err(TuicrError::InvalidInput(_))));
    }

    #[test]
    fn should_save_hunk_marks_and_unmarks_through_the_store() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let session_ref = store
            .save_review(&test_session(PathBuf::from("/repo")))
            .unwrap();

        let marked = store
            .mark_hunks(&session_ref, &ids(&["src/main.rs@a"]), "Claude", "Imports")
            .unwrap();
        assert_eq!(marked.marked, 1);
        let loaded = store.get_review(&session_ref).unwrap();
        assert!(loaded.is_hunk_reviewed(&PathBuf::from("src/main.rs"), "a"));
        assert_eq!(loaded.agent_marked_hunk_count(), 1);

        let unmarked = store
            .unmark_hunks(&session_ref, &UnmarkSelector::All)
            .unwrap();
        assert_eq!(unmarked.unmarked, 1);
        assert!(!store.get_review(&session_ref).unwrap().has_reviewed_state());
    }

    fn guide(ids: &[&str]) -> ReviewGuide {
        let stops = ids
            .iter()
            .map(|id| crate::model::GuideStop {
                title: format!("Stop {id}"),
                note: String::new(),
                hunks: vec![crate::model::GuideHunk::parse(id).unwrap()],
            })
            .collect();
        ReviewGuide::new("Claude", "", stops).unwrap()
    }

    #[test]
    fn should_set_replace_and_clear_a_guide() {
        let mut session = test_session(PathBuf::from("/repo"));

        let set = set_guide_in_session(&mut session, guide(&["src/main.rs@a"])).unwrap();
        assert_eq!(
            set,
            SetGuideOutcome {
                stops: 1,
                hunks: 1,
                replaced: false
            }
        );
        let replaced =
            set_guide_in_session(&mut session, guide(&["src/main.rs@a", "src/main.rs@b"])).unwrap();
        assert_eq!(
            replaced,
            SetGuideOutcome {
                stops: 2,
                hunks: 2,
                replaced: true
            }
        );
        assert_eq!(session.guide.as_ref().unwrap().stops().len(), 2);

        assert!(clear_guide_in_session(&mut session));
        assert!(session.guide.is_none());
        assert!(!clear_guide_in_session(&mut session));
    }

    #[test]
    fn should_refuse_a_guide_with_an_unknown_path_leaving_the_session_alone() {
        let mut session = test_session(PathBuf::from("/repo"));
        set_guide_in_session(&mut session, guide(&["src/main.rs@a"])).unwrap();

        let err = set_guide_in_session(&mut session, guide(&["src/main.rs@b", "src/other.rs@c"]))
            .unwrap_err()
            .to_string();

        assert!(err.contains("'src/other.rs@c'"), "{err}");
        assert!(
            err.contains("take the ids from `tuicr review hunks`"),
            "{err}"
        );
        assert!(!err.contains("src/main.rs@b"), "{err}");
        assert_eq!(session.guide, Some(guide(&["src/main.rs@a"])));
    }

    #[test]
    fn should_keep_the_guide_when_comments_and_marks_are_cleared() {
        let mut session = test_session(PathBuf::from("/repo"));
        set_guide_in_session(&mut session, guide(&["src/main.rs@a"])).unwrap();

        session.clear_comments(ClearScope::CommentsAndReviewed);

        assert!(session.guide.is_some());
    }

    #[test]
    fn should_save_and_clear_a_guide_through_the_store() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let session_ref = store
            .save_review(&test_session(PathBuf::from("/repo")))
            .unwrap();

        store
            .set_guide(&session_ref, guide(&["src/main.rs@a"]))
            .unwrap();
        let loaded = store.get_review(&session_ref).unwrap();
        assert_eq!(loaded.guide, Some(guide(&["src/main.rs@a"])));

        assert!(store.clear_guide(&session_ref).unwrap());
        assert!(store.get_review(&session_ref).unwrap().guide.is_none());
    }

    #[test]
    fn should_list_and_update_sessions_through_store() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let reviews_dir = temp.path().join("reviews");
        let store = ReviewStore::with_reviews_dir(reviews_dir.clone());
        let session = test_session(repo.clone());
        let session_ref = store.save_review(&session).unwrap();

        let listed = store.list_sessions_for_repo(&repo).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].session_ref, session_ref);
        assert_eq!(listed[0].file_count, 1);
        assert_eq!(listed[0].comment_count, 0);
        assert!(!listed[0].active);

        crate::persistence::storage::mark_session_active_in_dir(
            &session,
            session_ref.path(),
            &reviews_dir,
        )
        .unwrap();
        let listed = store.list_sessions_for_repo(&repo).unwrap();
        assert!(listed[0].active);

        store
            .add_comment(
                &session_ref,
                AddCommentRequest {
                    target: CommentTarget::Line {
                        path: PathBuf::from("src/main.rs"),
                        line: 7,
                        side: LineSide::New,
                    },
                    content: "line note".to_string(),
                    comment_type: CommentType::from_id("note"),
                    author: crate::model::comment::DEFAULT_AUTHOR.to_string(),
                    commit_id: None,
                },
            )
            .unwrap();

        let loaded = store.get_review(&session_ref).unwrap();
        let review = loaded.files.get(&PathBuf::from("src/main.rs")).unwrap();
        assert_eq!(review.line_comments.get(&7).unwrap().len(), 1);

        let listed = store.list_sessions_for_repo(&repo).unwrap();
        assert_eq!(listed[0].comment_count, 1);
    }
}

#[cfg(test)]
mod list_slug_tests {
    use super::*;
    use crate::forge::traits::{ForgeRepository, PrSessionKey};
    use crate::model::SessionDiffSource;

    // A legacy hostless manifest entry of a non-default host must be listed
    // with a slug that `resolve_pr_session` accepts (list -> --session flow).
    #[test]
    fn should_list_resolvable_slug_for_legacy_non_default_host_session() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("reviews");
        let key = PrSessionKey::new(ForgeRepository::github("ghe.internal", "o", "r"), 42, "abc");
        let mut session = ReviewSession::new(
            PathBuf::from("forge:ghe.internal/o/r"),
            "abc".to_string(),
            Some("b".to_string()),
            SessionDiffSource::PullRequest,
        );
        session.pr_session_key = Some(key.clone());
        let target = storage::legacy_pr_target(&key);
        let path = dir.join(&target.relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string(&session).unwrap()).unwrap();
        let entry = crate::persistence::manifest::entry_from_session(
            &session,
            target.relative,
            target.anchor,
        );
        let mut m = crate::persistence::manifest::load_manifest(&dir).unwrap_or_default();
        m.upsert(target.manifest_slug, entry);
        crate::persistence::manifest::save_manifest(&dir, &m).unwrap();

        let store = ReviewStore::with_reviews_dir(&dir);
        let listed = store.list_all_sessions().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].slug, "gh:o/r/pr/42@ghe.internal");
        let resolved = store.resolve_pr_session(&listed[0].slug).unwrap();
        assert_eq!(resolved.map(|r| r.path().to_path_buf()), Some(path));
    }
}
