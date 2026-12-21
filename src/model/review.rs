use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use super::comment::{Comment, LineSide};
use super::diff_types::{DiffFile, DiffHunk, FileStatus};
use super::guide::ReviewGuide;
use crate::forge::remote_comments::PrCommentsVisibility;
use crate::forge::traits::PrSessionKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearScope {
    CommentsOnly,
    CommentsAndReviewed,
}

pub(crate) enum CommentLocation {
    Review {
        index: usize,
    },
    File {
        path: PathBuf,
        index: usize,
    },
    Line {
        path: PathBuf,
        line: u32,
        side: LineSide,
        index: usize,
    },
}

/// Reversible serde codec for session paths. Serde's own `PathBuf` impl
/// refuses non-UTF-8 paths, which would make the whole session unsaveable.
/// UTF-8 paths stay plain strings (so existing files read unchanged); on Unix
/// any other path is written as `"\0unix-hex:<hex bytes>"` (a path cannot
/// contain NUL, so the tag is unambiguous) and decoded back to the exact bytes.
mod path_codec {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const TAG: &str = "\0unix-hex:";

    fn encode(path: &Path) -> String {
        if let Some(s) = path.to_str() {
            return s.to_string();
        }
        #[cfg(unix)]
        {
            use std::fmt::Write;
            use std::os::unix::ffi::OsStrExt;
            let mut out = String::from(TAG);
            for b in path.as_os_str().as_bytes() {
                let _ = write!(out, "{b:02x}");
            }
            out
        }
        #[cfg(not(unix))]
        {
            path.to_string_lossy().into_owned()
        }
    }

    fn decode(s: String) -> PathBuf {
        #[cfg(unix)]
        if let Some(hex) = s.strip_prefix(TAG) {
            use std::os::unix::ffi::OsStringExt;
            let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
                .map(|i| {
                    hex.get(2 * i..2 * i + 2)
                        .and_then(|h| u8::from_str_radix(h, 16).ok())
                })
                .collect();
            if let Some(bytes) = bytes {
                return PathBuf::from(std::ffi::OsString::from_vec(bytes));
            }
        }
        PathBuf::from(s)
    }

    pub fn serialize<S: Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(path))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(decode(String::deserialize(d)?))
    }

    pub mod map {
        use super::*;
        use serde::ser::SerializeMap;

        pub fn serialize<S: Serializer, V: serde::Serialize>(
            map: &HashMap<PathBuf, V>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            let mut out = s.serialize_map(Some(map.len()))?;
            for (k, v) in map {
                out.serialize_entry(&encode(k), v)?;
            }
            out.end()
        }

        pub fn deserialize<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
            d: D,
        ) -> Result<HashMap<PathBuf, V>, D::Error> {
            let raw = HashMap::<String, V>::deserialize(d)?;
            Ok(raw.into_iter().map(|(k, v)| (decode(k), v)).collect())
        }
    }
}

/// Who marked a hunk reviewed in place of the reviewer, and why. The hunk's
/// key is also in [`FileReview::reviewed_hunks`], so every reader of reviewed
/// hunks treats it like a hunk the reviewer marked with `R`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkMark {
    /// The agent's name, as `--username` gave it.
    pub by: String,
    /// A short label the reviewer recognises, e.g. "Imports".
    pub reason: String,
}

impl HunkMark {
    /// Longest reason, in characters: it is a label on the hunk, not an
    /// explanation.
    pub const MAX_REASON_CHARS: usize = 120;

    /// Trim a reason and check it is a short, non-empty label.
    pub fn normalize_reason(reason: &str) -> Result<String, String> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err("--reason cannot be empty: give a short label such as \"Imports\"".into());
        }
        let chars = reason.chars().count();
        if chars > Self::MAX_REASON_CHARS {
            return Err(format!(
                "--reason is {chars} characters; it is a short label shown on the hunk, \
                 not an explanation (at most {})",
                Self::MAX_REASON_CHARS
            ));
        }
        Ok(reason.to_string())
    }
}

/// What [`FileReview::unmark_agent_hunk`] found for a hunk key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentUnmark {
    /// An agent's mark was removed.
    Removed,
    /// The reviewer marked the hunk: it stays reviewed.
    UserMark,
    /// The hunk is not marked reviewed.
    NotMarked,
}

/// One file's review state within a session.
///
/// A file-level reviewed mark (`r`) covers the diff that was on screen when it
/// was made: `reviewed_diffs` holds the review key of every diff view the file
/// was marked reviewed in (see `App::file_review_key`). A view shows the file
/// reviewed only when its own key is in the set, so a mark made while one
/// commit is selected does not carry over to another commit, to the whole
/// range, or to a new push that changes the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "FileReviewRecord", into = "FileReviewRecord")]
pub struct FileReview {
    pub path: PathBuf,
    pub status: FileStatus,
    pub file_comments: Vec<Comment>,
    pub line_comments: HashMap<u32, Vec<Comment>>,
    pub reviewed_hunks: BTreeSet<String>,
    /// Hunks of `reviewed_hunks` that an agent marked, with who and why. A key
    /// missing from `reviewed_hunks` is stale: whoever unmarks or prunes a
    /// hunk key calls [`FileReview::prune_agent_marks`]. A mark the reviewer
    /// made with `R` has no entry here.
    pub agent_hunk_marks: BTreeMap<String, HunkMark>,
    /// Review keys of the diff views this file was marked reviewed in.
    pub reviewed_diffs: BTreeSet<u64>,
    /// Content hash of the file's diff over the session's full scope, as last
    /// registered by a full (not narrowed) load.
    pub content_hash: Option<u64>,
}

/// On-disk shape of [`FileReview`].
///
/// `reviewed` predates `reviewed_diffs`. It is still written, meaning
/// "reviewed over the session's full scope", for readers that only know the
/// flag (older binaries). A file without `reviewed_diffs` was saved by such a
/// reader, so its `reviewed` flag seeds the set with `content_hash`.
#[derive(Serialize, Deserialize)]
struct FileReviewRecord {
    #[serde(with = "path_codec")]
    path: PathBuf,
    #[serde(default)]
    reviewed: bool,
    status: FileStatus,
    file_comments: Vec<Comment>,
    line_comments: HashMap<u32, Vec<Comment>>,
    #[serde(default)]
    reviewed_hunks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    agent_hunk_marks: BTreeMap<String, HunkMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_diffs: Option<BTreeSet<u64>>,
    #[serde(default)]
    content_hash: Option<u64>,
}

impl From<FileReviewRecord> for FileReview {
    fn from(record: FileReviewRecord) -> Self {
        let reviewed_diffs = record.reviewed_diffs.unwrap_or_else(|| {
            match (record.reviewed, record.content_hash) {
                (true, Some(hash)) => BTreeSet::from([hash]),
                // A legacy mark without a hash cannot name the diff it covered.
                _ => BTreeSet::new(),
            }
        });
        let mut review = Self {
            path: record.path,
            status: record.status,
            file_comments: record.file_comments,
            line_comments: record.line_comments,
            reviewed_hunks: record.reviewed_hunks,
            agent_hunk_marks: record.agent_hunk_marks,
            reviewed_diffs,
            content_hash: record.content_hash,
        };
        review.prune_agent_marks();
        review
    }
}

impl From<FileReview> for FileReviewRecord {
    fn from(review: FileReview) -> Self {
        Self {
            reviewed: review.is_scope_reviewed(),
            path: review.path,
            status: review.status,
            file_comments: review.file_comments,
            line_comments: review.line_comments,
            reviewed_hunks: review.reviewed_hunks,
            agent_hunk_marks: review.agent_hunk_marks,
            reviewed_diffs: Some(review.reviewed_diffs),
            content_hash: review.content_hash,
        }
    }
}

impl FileReview {
    pub fn new(path: PathBuf, status: FileStatus, content_hash: u64) -> Self {
        Self {
            path,
            status,
            file_comments: Vec::new(),
            line_comments: HashMap::new(),
            reviewed_hunks: BTreeSet::new(),
            agent_hunk_marks: BTreeMap::new(),
            reviewed_diffs: BTreeSet::new(),
            content_hash: Some(content_hash),
        }
    }

    /// Whether the diff view with this review key was marked reviewed.
    pub fn is_reviewed_for(&self, review_key: u64) -> bool {
        self.reviewed_diffs.contains(&review_key)
    }

    /// Toggle the mark for the diff view with this review key; returns the
    /// new state.
    pub fn toggle_reviewed_for(&mut self, review_key: u64) -> bool {
        if self.reviewed_diffs.remove(&review_key) {
            false
        } else {
            self.reviewed_diffs.insert(review_key);
            true
        }
    }

    /// Whether the file is reviewed over the session's full scope, the diff
    /// `content_hash` names. For readers with no diff view at hand: the
    /// sessions list, the exit summary and the persisted `reviewed` flag.
    pub fn is_scope_reviewed(&self) -> bool {
        self.content_hash
            .is_some_and(|hash| self.reviewed_diffs.contains(&hash))
    }

    /// Mark the file reviewed over the session's full scope.
    pub fn mark_scope_reviewed(&mut self) {
        if let Some(hash) = self.content_hash {
            self.reviewed_diffs.insert(hash);
        }
    }

    pub fn comment_count(&self) -> usize {
        self.file_comments.len() + self.line_comments.values().map(|v| v.len()).sum::<usize>()
    }

    pub fn add_file_comment(&mut self, comment: Comment) {
        self.file_comments.push(comment);
    }

    pub fn add_line_comment(&mut self, line: u32, comment: Comment) {
        self.line_comments.entry(line).or_default().push(comment);
    }

    pub fn toggle_hunk_reviewed(&mut self, key: String) -> bool {
        if self.reviewed_hunks.contains(&key) {
            self.unmark_hunk(&key);
            false
        } else {
            self.reviewed_hunks.insert(key);
            true
        }
    }

    /// Clear the reviewed mark of a hunk, whoever made it. Returns whether the
    /// hunk was marked.
    pub fn unmark_hunk(&mut self, key: &str) -> bool {
        self.agent_hunk_marks.remove(key);
        self.reviewed_hunks.remove(key)
    }

    /// The agent's mark on the hunk with this key, if an agent marked it.
    pub fn agent_mark(&self, key: &str) -> Option<&HunkMark> {
        self.agent_hunk_marks.get(key)
    }

    /// Mark hunks reviewed on behalf of an agent. A key that is already
    /// reviewed, by anyone, is left as it is. Returns `(marked,
    /// already_reviewed)`.
    pub fn mark_hunks_by_agent<I>(&mut self, keys: I, by: &str, reason: &str) -> (usize, usize)
    where
        I: IntoIterator<Item = String>,
    {
        let (mut marked, mut already) = (0, 0);
        for key in keys {
            if self.reviewed_hunks.contains(&key) {
                already += 1;
                continue;
            }
            self.agent_hunk_marks.insert(
                key.clone(),
                HunkMark {
                    by: by.to_string(),
                    reason: reason.to_string(),
                },
            );
            self.reviewed_hunks.insert(key);
            marked += 1;
        }
        (marked, already)
    }

    /// Remove an agent's mark from one hunk. The reviewer's own marks stay.
    pub fn unmark_agent_hunk(&mut self, key: &str) -> AgentUnmark {
        if self.agent_hunk_marks.contains_key(key) {
            self.unmark_hunk(key);
            AgentUnmark::Removed
        } else if self.reviewed_hunks.contains(key) {
            AgentUnmark::UserMark
        } else {
            AgentUnmark::NotMarked
        }
    }

    /// Remove the agent marks whose reason is exactly `reason`; `None` removes
    /// every agent mark. Returns how many were removed.
    pub fn unmark_agent_hunks(&mut self, reason: Option<&str>) -> usize {
        let keys: Vec<String> = self
            .agent_hunk_marks
            .iter()
            .filter(|(_, mark)| reason.is_none_or(|reason| mark.reason == reason))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &keys {
            self.unmark_hunk(key);
        }
        keys.len()
    }

    /// Remove the agent marks made by `by` with exactly this `reason`: one
    /// batch of `:marks`. Returns how many were removed.
    pub fn unmark_agent_batch(&mut self, by: &str, reason: &str) -> usize {
        let keys: Vec<String> = self
            .agent_hunk_marks
            .iter()
            .filter(|(_, mark)| mark.by == by && mark.reason == reason)
            .map(|(key, _)| key.clone())
            .collect();
        for key in &keys {
            self.unmark_hunk(key);
        }
        keys.len()
    }

    /// Non-dismissed line comments of this file that touch a line of `hunk`,
    /// on the side the comment was made on. A range comment counts when any
    /// line of its range is in the hunk. The one definition of "a comment is
    /// on this hunk": `tuicr review hunks` reports it, and the TUI reopens an
    /// agent-marked hunk that has one.
    pub fn hunk_live_comment_count(&self, hunk: &DiffHunk) -> usize {
        let inside = |start: u32, count: u32, line_start: u32, line_end: u32| {
            count > 0 && line_start < start + count && line_end >= start
        };
        self.line_comments
            .iter()
            .flat_map(|(line, comments)| comments.iter().map(move |comment| (*line, comment)))
            .filter(|(_, comment)| !comment.dismissed)
            .filter(|(line, comment)| {
                let (first, last) = comment
                    .line_range
                    .map_or((*line, *line), |range| (range.start, range.end));
                match comment.side.unwrap_or(LineSide::New) {
                    LineSide::New => inside(hunk.new_start, hunk.new_count, first, last),
                    LineSide::Old => inside(hunk.old_start, hunk.old_count, first, last),
                }
            })
            .count()
    }

    /// Drop agent marks whose hunk is no longer marked reviewed. Call it
    /// wherever `reviewed_hunks` is pruned.
    pub fn prune_agent_marks(&mut self) {
        let reviewed = &self.reviewed_hunks;
        self.agent_hunk_marks
            .retain(|key, _| reviewed.contains(key));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum SessionDiffSource {
    #[default]
    WorkingTree,
    Staged,
    Unstaged,
    StagedAndUnstaged,
    CommitRange,
    WorkingTreeAndCommits,
    StagedUnstagedAndCommits,
    /// Remote pull request review. Per-PR identity lives in
    /// `ReviewSession::pr_session_key`; this variant is a discriminator so
    /// the persistence layer can route to PR-specific filename construction.
    PullRequest,
    /// Single-file annotation surface opened with `--file <file>`. The
    /// persisted `base_commit` is a stable hash of the canonical target path.
    File,
    /// Whole-repo annotation surface. Every tracked file is shown in
    /// context-only rendering, sourced from `git ls-files`. The persisted
    /// `base_commit` for these sessions starts with `"pristine:"` so the
    /// reload path can match by prefix instead of exact HEAD.
    Pristine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewSession {
    pub id: String,
    pub version: String,
    pub repo_path: PathBuf,
    #[serde(default)]
    pub branch_name: Option<String>,
    pub base_commit: String,
    #[serde(default)]
    pub diff_source: SessionDiffSource,
    #[serde(default)]
    pub commit_range: Option<Vec<String>>,
    /// Identity for PR-mode sessions. `None` for local sessions. Default is
    /// `None` so existing local session JSON deserializes unchanged.
    #[serde(default)]
    pub pr_session_key: Option<PrSessionKey>,
    /// Per-session visibility setting for existing remote forge comments.
    /// Only meaningful in PR mode. Defaults to `Unresolved` so a fresh PR
    /// session — or a session saved before this field existed — shows
    /// unresolved threads.
    #[serde(default)]
    pub remote_comments_visibility: PrCommentsVisibility,
    /// Persisted inline commit selector range for PR sessions. Indices
    /// reference the per-head-SHA `pr_commits` list captured at open
    /// time. `None` means "all commits" (or no selector). Older sessions
    /// without this field deserialize as `None`.
    #[serde(default)]
    pub commit_selection_range: Option<(usize, usize)>,
    /// PR mode only: the reviewer marked the PR description reviewed, which
    /// collapses it to its title row. Older sessions without this field
    /// deserialize as `false`.
    #[serde(default)]
    pub pr_description_reviewed: bool,
    /// Comments the reviewer marked seen, from the comment's id to the
    /// `body_fingerprint` it had then: remote PR comments (forge id), and
    /// local comments someone else wrote (the comment's uuid). A comment is
    /// new while its id is missing or its body has changed since. Carried to
    /// new heads unconditionally, like `pr_description_reviewed`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen_remote_comments: BTreeMap<String, String>,
    /// The review guide an agent wrote with `tuicr review guide set`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<ReviewGuide>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub review_comments: Vec<Comment>,
    #[serde(with = "path_codec::map")]
    pub files: HashMap<PathBuf, FileReview>,
    pub session_notes: Option<String>,
}

impl ReviewSession {
    /// Whether moving the full scope's diff to `content_hash` loses a mark: the
    /// old scope diff was reviewed and the new one never was.
    fn file_review_is_invalidated(review: &FileReview, content_hash: u64) -> bool {
        review.is_scope_reviewed()
            && review.content_hash != Some(content_hash)
            && !review.is_reviewed_for(content_hash)
    }

    pub fn new(
        repo_path: PathBuf,
        base_commit: String,
        branch_name: Option<String>,
        diff_source: SessionDiffSource,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            version: "1.3".to_string(),
            repo_path,
            branch_name,
            base_commit,
            diff_source,
            commit_range: None,
            pr_session_key: None,
            remote_comments_visibility: PrCommentsVisibility::default(),
            commit_selection_range: None,
            pr_description_reviewed: false,
            seen_remote_comments: BTreeMap::new(),
            guide: None,
            created_at: now,
            updated_at: now,
            review_comments: Vec::new(),
            files: HashMap::new(),
            session_notes: None,
        }
    }

    /// Files reviewed over the session's full scope (see
    /// [`FileReview::is_scope_reviewed`]).
    pub fn reviewed_count(&self) -> usize {
        self.files
            .values()
            .filter(|f| f.is_scope_reviewed())
            .count()
    }

    /// Reviewed marks, seen marks on remote or agent comments, or a review
    /// guide: state worth keeping a session for even without comments.
    pub fn has_reviewed_state(&self) -> bool {
        self.pr_description_reviewed
            || self.guide.is_some()
            || !self.seen_remote_comments.is_empty()
            || self
                .files
                .values()
                .any(|file| !file.reviewed_diffs.is_empty() || !file.reviewed_hunks.is_empty())
    }

    /// Registers a file in the session, recording `content_hash` as its full
    /// scope's diff. Returns true if the file was reviewed over the old scope
    /// diff and the new one was never marked, so the file reads unreviewed.
    ///
    /// Earlier marks stay in `reviewed_diffs`: they name diffs, so they only
    /// match a view showing that same diff again.
    pub fn add_file(&mut self, path: PathBuf, status: FileStatus, content_hash: u64) -> bool {
        if let Some(review) = self.files.get_mut(&path) {
            let invalidated = Self::file_review_is_invalidated(review, content_hash);
            review.content_hash = Some(content_hash);
            return invalidated;
        }
        self.files
            .insert(path.clone(), FileReview::new(path, status, content_hash));
        false
    }

    pub fn add_diff_file(&mut self, file: &DiffFile) -> bool {
        let path = file.display_path().clone();
        let invalidated = self.add_file(path.clone(), file.status, file.content_hash);
        if let Some(review) = self.files.get_mut(&path) {
            let valid_hunks: BTreeSet<_> = file.hunk_review_keys().into_iter().collect();
            review
                .reviewed_hunks
                .retain(|key| valid_hunks.contains(key));
            review.prune_agent_marks();
        }
        invalidated
    }

    pub(crate) fn reconcile_diff_files(&mut self, diff_files: &[DiffFile]) {
        for file in diff_files {
            self.add_diff_file(file);
        }
    }

    pub(crate) fn invalidated_diff_file_count(&self, diff_files: &[DiffFile]) -> usize {
        diff_files
            .iter()
            .filter(|file| {
                self.files.get(file.display_path()).is_some_and(|review| {
                    Self::file_review_is_invalidated(review, file.content_hash)
                })
            })
            .count()
    }

    /// Register a transient filtered diff without dropping hunk keys that
    /// belong to the broader persisted review scope.
    /// A subset hash must not overwrite the persisted one, so an existing
    /// file keeps its `content_hash`, reviewed diffs and hunk marks. Whether
    /// the subset view itself is reviewed is a lookup of its own review key.
    pub fn add_diff_file_preserving_hunks(&mut self, file: &DiffFile) -> bool {
        let path = file.display_path().clone();
        if !self.files.contains_key(&path) {
            self.add_file(path, file.status, file.content_hash);
        }
        false
    }

    pub fn get_file_mut(&mut self, path: &PathBuf) -> Option<&mut FileReview> {
        self.files.get_mut(path)
    }

    pub(crate) fn remove_comment(&mut self, location: &CommentLocation) -> bool {
        match location {
            CommentLocation::Review { index } => {
                if self
                    .review_comments
                    .get(*index)
                    .is_some_and(|comment| !comment.is_locked())
                {
                    let removed = self.review_comments.remove(*index);
                    crate::model::thread::remove_with_replies(
                        &mut self.review_comments,
                        &removed.id,
                    );
                    return true;
                }
            }
            CommentLocation::File { path, index } => {
                if let Some(review) = self.get_file_mut(path)
                    && review
                        .file_comments
                        .get(*index)
                        .is_some_and(|comment| !comment.is_locked())
                {
                    let removed = review.file_comments.remove(*index);
                    crate::model::thread::remove_with_replies(
                        &mut review.file_comments,
                        &removed.id,
                    );
                    return true;
                }
            }
            CommentLocation::Line {
                path,
                line,
                side,
                index,
            } => {
                if let Some(review) = self.get_file_mut(path)
                    && let Some(comments) = review.line_comments.get_mut(line)
                    && comments.get(*index).is_some_and(|comment| {
                        !comment.is_locked() && comment.side.unwrap_or(LineSide::New) == *side
                    })
                {
                    let removed = comments.remove(*index);
                    crate::model::thread::remove_with_replies(comments, &removed.id);
                    if comments.is_empty() {
                        review.line_comments.remove(line);
                    }
                    return true;
                }
            }
        }
        false
    }

    /// The comment at `location`, if it is still there.
    pub(crate) fn comment_at(&self, location: &CommentLocation) -> Option<&Comment> {
        match location {
            CommentLocation::Review { index } => self.review_comments.get(*index),
            CommentLocation::File { path, index } => {
                self.files.get(path)?.file_comments.get(*index)
            }
            CommentLocation::Line {
                path, line, index, ..
            } => self.files.get(path)?.line_comments.get(line)?.get(*index),
        }
    }

    pub(crate) fn find_comment_by_id(&self, comment_id: &str) -> Option<CommentLocation> {
        for (index, comment) in self.review_comments.iter().enumerate() {
            if comment.id == comment_id {
                return Some(CommentLocation::Review { index });
            }
        }
        for (path, review) in &self.files {
            for (index, comment) in review.file_comments.iter().enumerate() {
                if comment.id == comment_id {
                    return Some(CommentLocation::File {
                        path: path.clone(),
                        index,
                    });
                }
            }
            for (line, comments) in &review.line_comments {
                for (index, comment) in comments.iter().enumerate() {
                    if comment.id == comment_id {
                        return Some(CommentLocation::Line {
                            path: path.clone(),
                            line: *line,
                            side: comment.side.unwrap_or(LineSide::New),
                            index,
                        });
                    }
                }
            }
        }
        None
    }

    pub fn has_comments(&self) -> bool {
        !self.review_comments.is_empty() || self.files.values().any(|f| f.comment_count() > 0)
    }

    pub fn comment_count(&self) -> usize {
        self.review_comments.len()
            + self
                .files
                .values()
                .map(|f| f.comment_count())
                .sum::<usize>()
    }

    pub fn clear_comments(&mut self, scope: ClearScope) -> (usize, usize) {
        let mut cleared = self.review_comments.len();
        let mut unreviewed = 0;
        self.review_comments.clear();
        for file in self.files.values_mut() {
            cleared += file.comment_count();
            file.file_comments.clear();
            file.line_comments.clear();
            if scope == ClearScope::CommentsAndReviewed {
                if !file.reviewed_diffs.is_empty() || !file.reviewed_hunks.is_empty() {
                    unreviewed += 1;
                }
                file.reviewed_diffs.clear();
                file.reviewed_hunks.clear();
                file.agent_hunk_marks.clear();
            }
        }
        // The PR description's mark is reset too, but it is not a file, so it
        // stays out of the unreviewed-files count.
        if scope == ClearScope::CommentsAndReviewed {
            self.pr_description_reviewed = false;
        }
        (cleared, unreviewed)
    }

    /// Whether the file's diff view with this review key is marked reviewed.
    /// On-screen code asks `App::is_file_reviewed`, which supplies the key of
    /// the diff being shown.
    pub fn is_file_reviewed_for(&self, path: &PathBuf, review_key: u64) -> bool {
        self.files
            .get(path)
            .is_some_and(|review| review.is_reviewed_for(review_key))
    }

    /// Whether the file is reviewed over the session's full scope (see
    /// [`FileReview::is_scope_reviewed`]).
    pub fn is_file_scope_reviewed(&self, path: &PathBuf) -> bool {
        self.files
            .get(path)
            .is_some_and(FileReview::is_scope_reviewed)
    }

    pub fn is_hunk_reviewed(&self, path: &PathBuf, key: &str) -> bool {
        self.files
            .get(path)
            .is_some_and(|review| review.reviewed_hunks.contains(key))
    }

    /// The agent's mark on a hunk, if an agent marked it.
    pub fn agent_hunk_mark(&self, path: &PathBuf, key: &str) -> Option<&HunkMark> {
        self.files.get(path)?.agent_mark(key)
    }

    /// Mark hunks of `path` reviewed on behalf of an agent (see
    /// [`FileReview::mark_hunks_by_agent`]). `None` when the session has no
    /// such file.
    pub fn mark_hunks_by_agent<I>(
        &mut self,
        path: &PathBuf,
        keys: I,
        by: &str,
        reason: &str,
    ) -> Option<(usize, usize)>
    where
        I: IntoIterator<Item = String>,
    {
        let review = self.files.get_mut(path)?;
        let counts = review.mark_hunks_by_agent(keys, by, reason);
        if counts.0 > 0 {
            self.updated_at = Utc::now();
        }
        Some(counts)
    }

    /// Remove an agent's mark from one hunk (see
    /// [`FileReview::unmark_agent_hunk`]). A file the session lacks reads as
    /// [`AgentUnmark::NotMarked`].
    pub fn unmark_agent_hunk(&mut self, path: &PathBuf, key: &str) -> AgentUnmark {
        let outcome = self
            .files
            .get_mut(path)
            .map_or(AgentUnmark::NotMarked, |review| {
                review.unmark_agent_hunk(key)
            });
        if outcome == AgentUnmark::Removed {
            self.updated_at = Utc::now();
        }
        outcome
    }

    /// Remove the agent marks with exactly this reason across the session
    /// (`None`: all of them). Returns how many were removed.
    pub fn unmark_agent_hunks(&mut self, reason: Option<&str>) -> usize {
        let removed: usize = self
            .files
            .values_mut()
            .map(|review| review.unmark_agent_hunks(reason))
            .sum();
        if removed > 0 {
            self.updated_at = Utc::now();
        }
        removed
    }

    /// Remove one batch of agent marks, every mark of `by` with exactly this
    /// `reason`, across the session. Returns how many were removed.
    pub fn unmark_agent_batch(&mut self, by: &str, reason: &str) -> usize {
        let removed: usize = self
            .files
            .values_mut()
            .map(|review| review.unmark_agent_batch(by, reason))
            .sum();
        if removed > 0 {
            self.updated_at = Utc::now();
        }
        removed
    }

    /// Every agent mark of the session as `(path, hunk key, mark)`, ordered by
    /// path, then key.
    pub fn agent_hunk_marks(&self) -> Vec<(&PathBuf, &String, &HunkMark)> {
        let mut marks: Vec<_> = self
            .files
            .iter()
            .flat_map(|(path, review)| {
                review
                    .agent_hunk_marks
                    .iter()
                    .map(move |(key, mark)| (path, key, mark))
            })
            .collect();
        marks.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        marks
    }

    /// How many hunks agents marked reviewed.
    pub fn agent_marked_hunk_count(&self) -> usize {
        self.files
            .values()
            .map(|review| review.agent_hunk_marks.len())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::comment::{Comment, CommentType};
    use crate::model::{DiffHunk, DiffLine, LineOrigin};

    // Arbitrary hash value for tests that don't care about the specific hash.
    const SOME_HASH: u64 = 0xdeadbeef;

    fn test_session() -> ReviewSession {
        ReviewSession::new(
            PathBuf::from("/repo"),
            "abc123".to_string(),
            None,
            SessionDiffSource::WorkingTree,
        )
    }

    fn test_hunk(new_start: u32, content: &str) -> DiffHunk {
        DiffHunk {
            header: format!("@@ -{new_start},1 +{new_start},1 @@"),
            lines: vec![DiffLine {
                origin: LineOrigin::Context,
                content: content.to_string(),
                old_lineno: Some(new_start),
                new_lineno: Some(new_start),
                raw_content: None,
                highlighted_spans: None,
                stage: None,
            }],
            old_start: new_start,
            old_count: 1,
            new_start,
            new_count: 1,
        }
    }

    fn test_diff_file(path: &str, hunks: Vec<DiffHunk>) -> DiffFile {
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

    #[test]
    fn should_return_zero_when_clearing_empty_session() {
        let mut session = test_session();
        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(cleared, 0);
        assert_eq!(unreviewed, 0);
    }

    #[test]
    fn should_clear_review_level_comments() {
        let mut session = test_session();
        session.review_comments.push(Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        session.review_comments.push(Comment::new(
            "issue".to_string(),
            CommentType::from_id("issue"),
            None,
        ));

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(cleared, 2);
        assert_eq!(unreviewed, 0);
        assert!(session.review_comments.is_empty());
    }

    #[test]
    fn should_clear_file_and_line_comments() {
        let mut session = test_session();
        let path = PathBuf::from("src/main.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let file = session.get_file_mut(&path).unwrap();
        file.add_file_comment(Comment::new(
            "comment".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        file.add_line_comment(
            10,
            Comment::new("line".to_string(), CommentType::from_id("note"), None),
        );

        let (cleared, _) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(cleared, 2);

        let file = session.files.get(&path).unwrap();
        assert!(file.file_comments.is_empty());
        assert!(file.line_comments.is_empty());
    }

    #[test]
    fn should_find_review_level_comment_by_id() {
        let mut session = test_session();
        let first = Comment::new("first".to_string(), CommentType::from_id("note"), None);
        let second = Comment::new("second".to_string(), CommentType::from_id("note"), None);
        let second_id = second.id.clone();
        session.review_comments.push(first);
        session.review_comments.push(second);

        let location = session.find_comment_by_id(&second_id);

        assert!(matches!(
            location,
            Some(CommentLocation::Review { index: 1 })
        ));
    }

    #[test]
    fn should_find_file_level_comment_by_id() {
        let mut session = test_session();
        let path = PathBuf::from("src/main.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let comment = Comment::new("note".to_string(), CommentType::from_id("note"), None);
        let comment_id = comment.id.clone();
        let file = session.get_file_mut(&path).unwrap();
        file.add_file_comment(comment);

        let location = session.find_comment_by_id(&comment_id).unwrap();

        let CommentLocation::File {
            path: found_path,
            index,
        } = location
        else {
            panic!("expected file-level comment location");
        };
        assert_eq!(found_path, path);
        assert_eq!(index, 0);
    }

    #[test]
    fn should_find_line_level_comment_by_id_with_side() {
        let mut session = test_session();
        let path = PathBuf::from("src/main.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let comment = Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            Some(LineSide::Old),
        );
        let comment_id = comment.id.clone();
        let file = session.get_file_mut(&path).unwrap();
        file.add_line_comment(42, comment);

        let location = session.find_comment_by_id(&comment_id).unwrap();

        let CommentLocation::Line {
            path: found_path,
            line,
            side,
            index,
        } = location
        else {
            panic!("expected line-level comment location");
        };
        assert_eq!(found_path, path);
        assert_eq!(line, 42);
        assert_eq!(side, LineSide::Old);
        assert_eq!(index, 0);
    }

    #[test]
    fn should_return_none_for_unknown_comment_id() {
        let mut session = test_session();
        session.review_comments.push(Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        assert!(session.find_comment_by_id("no-such-id").is_none());
    }

    #[test]
    fn should_count_review_level_and_file_and_line_comments() {
        let mut session = test_session();
        assert_eq!(session.comment_count(), 0);

        session.review_comments.push(Comment::new(
            "note".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        let path = PathBuf::from("src/main.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let file = session.get_file_mut(&path).unwrap();
        file.add_file_comment(Comment::new(
            "comment".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        file.add_line_comment(
            10,
            Comment::new("line".to_string(), CommentType::from_id("note"), None),
        );

        assert_eq!(session.comment_count(), 3);
    }

    #[test]
    fn should_reset_reviewed_status_on_all_files() {
        let mut session = test_session();
        let path_a = PathBuf::from("a.rs");
        let path_b = PathBuf::from("b.rs");
        session.add_file(path_a.clone(), FileStatus::Modified, SOME_HASH);
        session.add_file(path_b.clone(), FileStatus::Added, SOME_HASH);

        session.get_file_mut(&path_a).unwrap().mark_scope_reviewed();
        session.get_file_mut(&path_b).unwrap().mark_scope_reviewed();

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(cleared, 0);
        assert_eq!(unreviewed, 2);
        assert!(!session.is_file_scope_reviewed(&path_a));
        assert!(!session.is_file_scope_reviewed(&path_b));
    }

    #[test]
    fn should_only_count_reviewed_files_as_unreviewed() {
        let mut session = test_session();
        let reviewed = PathBuf::from("reviewed.rs");
        let pending = PathBuf::from("pending.rs");
        session.add_file(reviewed.clone(), FileStatus::Modified, SOME_HASH);
        session.add_file(pending.clone(), FileStatus::Modified, SOME_HASH);

        session
            .get_file_mut(&reviewed)
            .unwrap()
            .mark_scope_reviewed();

        let (_, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(unreviewed, 1);
    }

    #[test]
    fn should_clear_both_comments_and_reviewed_status() {
        let mut session = test_session();
        let path = PathBuf::from("src/lib.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let file = session.get_file_mut(&path).unwrap();
        file.mark_scope_reviewed();
        file.add_file_comment(Comment::new(
            "comment".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        session.review_comments.push(Comment::new(
            "review".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(cleared, 2);
        assert_eq!(unreviewed, 1);
        assert!(!session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_clear_hunk_reviewed_status() {
        let mut session = test_session();
        let file = test_diff_file("src/main.rs", vec![test_hunk(10, "same")]);
        let path = file.display_path().clone();
        let key = file.hunk_review_key(0).unwrap();

        session.add_diff_file(&file);
        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(key.clone());

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);

        assert_eq!(cleared, 0);
        assert_eq!(unreviewed, 1);
        assert!(!session.is_hunk_reviewed(&path, &key));
    }

    #[test]
    fn should_preserve_reviewed_status_when_requested() {
        let mut session = test_session();
        let path = PathBuf::from("src/lib.rs");
        session.add_file(path.clone(), FileStatus::Modified, SOME_HASH);
        let file = session.get_file_mut(&path).unwrap();
        file.mark_scope_reviewed();
        file.add_file_comment(Comment::new(
            "comment".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        session.review_comments.push(Comment::new(
            "review".to_string(),
            CommentType::from_id("note"),
            None,
        ));

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsOnly);
        assert_eq!(cleared, 2);
        assert_eq!(unreviewed, 0);
        assert!(session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_store_content_hash_on_new_file() {
        let mut session = test_session();
        let path = PathBuf::from("new.rs");
        session.add_file(path.clone(), FileStatus::Added, 42);

        let file = session.files.get(&path).unwrap();
        assert_eq!(file.content_hash, Some(42));
        assert!(!file.is_scope_reviewed());
    }

    #[test]
    fn should_keep_reviewed_when_hash_unchanged() {
        let mut session = test_session();
        let path = PathBuf::from("stable.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        session.get_file_mut(&path).unwrap().mark_scope_reviewed();

        let invalidated = session.add_file(path.clone(), FileStatus::Modified, 100);
        assert!(!invalidated);
        assert!(session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_reset_reviewed_when_hash_changes() {
        let mut session = test_session();
        let path = PathBuf::from("changed.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        session.get_file_mut(&path).unwrap().mark_scope_reviewed();

        let invalidated = session.add_file(path.clone(), FileStatus::Modified, 200);
        assert!(invalidated);
        assert!(!session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_not_report_invalidated_for_unreviewed_file_with_changed_hash() {
        let mut session = test_session();
        let path = PathBuf::from("pending.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);

        let invalidated = session.add_file(path.clone(), FileStatus::Modified, 200);
        assert!(!invalidated);
        assert!(!session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_update_hash_even_when_not_reviewed() {
        let mut session = test_session();
        let path = PathBuf::from("evolving.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        session.add_file(path.clone(), FileStatus::Modified, 200);

        let file = session.files.get(&path).unwrap();
        assert_eq!(file.content_hash, Some(200));
    }

    /// Snapshot of a session JSON produced before PR 3 landed. New fields
    /// must deserialize with defaults; this guards against accidental
    /// breaking changes to the on-disk format.
    const LEGACY_SESSION_JSON: &str = r##"{
        "id": "abc-uuid",
        "version": "1.2",
        "repo_path": "/tmp/test-repo",
        "branch_name": "main",
        "base_commit": "deadbeef",
        "diff_source": "working_tree",
        "created_at": "2026-05-01T12:00:00Z",
        "updated_at": "2026-05-01T12:00:00Z",
        "review_comments": [],
        "files": {},
        "session_notes": null
    }"##;

    #[test]
    fn should_deserialize_pre_pr3_session_without_breakage() {
        // given a session JSON from before PR 3 landed
        // when
        let session: ReviewSession =
            serde_json::from_str(LEGACY_SESSION_JSON).expect("legacy session should parse");
        // then — new fields default to None / their default and identity is preserved
        assert_eq!(session.id, "abc-uuid");
        assert_eq!(session.base_commit, "deadbeef");
        assert_eq!(session.diff_source, SessionDiffSource::WorkingTree);
        assert!(session.pr_session_key.is_none());
        assert!(session.commit_range.is_none());
        // Per spec: an older session without remote_comments_visibility
        // defaults to `Unresolved` on read so PR-mode behavior stays sane.
        assert_eq!(
            session.remote_comments_visibility,
            PrCommentsVisibility::Unresolved
        );
    }

    #[test]
    fn should_round_trip_remote_comments_visibility_on_session() {
        // given
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/agavra/tuicr"),
            "abcdef0123456789".to_string(),
            Some("reviews".to_string()),
            SessionDiffSource::PullRequest,
        );
        session.remote_comments_visibility = PrCommentsVisibility::All;
        // when
        let json = serde_json::to_string(&session).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        // then
        assert_eq!(
            restored.remote_comments_visibility,
            PrCommentsVisibility::All
        );
    }

    #[test]
    fn should_round_trip_commit_selection_range_on_pr_session() {
        // given a PR session with a strict-subset commit range selection
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/agavra/tuicr"),
            "abcdef0123456789".to_string(),
            Some("reviews".to_string()),
            SessionDiffSource::PullRequest,
        );
        session.commit_selection_range = Some((1, 3));
        // when
        let json = serde_json::to_string(&session).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        // then
        assert_eq!(restored.commit_selection_range, Some((1, 3)));
    }

    #[test]
    fn should_round_trip_comment_commit_id_on_session() {
        // given a session with a file comment and a line comment both scoped
        // to a single commit
        use crate::model::comment::LineSide;
        let mut session = test_session();
        session.add_file(PathBuf::from("src/lib.rs"), FileStatus::Modified, SOME_HASH);
        let file_comment = Comment::new(
            "file note on commit aaa".to_string(),
            CommentType::from_id("note"),
            None,
        )
        .with_commit_id("aaa111");
        let line_comment = Comment::new(
            "line note on commit bbb".to_string(),
            CommentType::from_id("issue"),
            Some(LineSide::New),
        )
        .with_commit_id("bbb222");
        let review = session.get_file_mut(&PathBuf::from("src/lib.rs")).unwrap();
        review.add_file_comment(file_comment.clone());
        review.add_line_comment(42, line_comment.clone());

        // when serialized and restored
        let json = serde_json::to_string(&session).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();

        // then the commit_id survives the round trip
        let r = restored.files.get(&PathBuf::from("src/lib.rs")).unwrap();
        assert_eq!(r.file_comments.len(), 1);
        assert_eq!(
            r.file_comments[0].commit_id,
            Some("aaa111".to_string()),
            "file comment commit_id must round-trip"
        );
        let line = r.line_comments.get(&42).unwrap();
        assert_eq!(line.len(), 1);
        assert_eq!(
            line[0].commit_id,
            Some("bbb222".to_string()),
            "line comment commit_id must round-trip"
        );
    }

    #[test]
    fn should_default_commit_id_to_none_for_legacy_comment_json() {
        // given a comment JSON saved before commit_id existed
        let json = r#"{
            "id": "legacy-id",
            "content": "old note",
            "comment_type": "note",
            "created_at": "2024-01-01T00:00:00Z",
            "line_context": null,
            "side": null,
            "line_range": null,
            "author": "user",
            "lifecycle_state": "local_draft",
            "remote_review_id": null,
            "remote_comment_id": null
        }"#;
        // when
        let comment: Comment = serde_json::from_str(json).unwrap();
        // then
        assert_eq!(
            comment.commit_id, None,
            "comment JSON without commit_id must default to None"
        );
    }

    #[test]
    fn should_default_pr_description_reviewed_to_false_for_legacy_session() {
        // given a session JSON saved before pr_description_reviewed existed
        // when
        let session: ReviewSession =
            serde_json::from_str(LEGACY_SESSION_JSON).expect("legacy session should parse");
        // then
        assert!(!session.pr_description_reviewed);
    }

    #[test]
    fn should_round_trip_pr_description_reviewed_on_pr_session() {
        // given
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/agavra/tuicr"),
            "abcdef0123456789".to_string(),
            Some("reviews".to_string()),
            SessionDiffSource::PullRequest,
        );
        session.pr_description_reviewed = true;
        // when
        let json = serde_json::to_string(&session).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        // then
        assert!(restored.pr_description_reviewed);
        assert!(restored.has_reviewed_state());
    }

    #[test]
    fn should_clear_pr_description_reviewed_only_with_reviewed_marks() {
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/agavra/tuicr"),
            "abcdef0123456789".to_string(),
            None,
            SessionDiffSource::PullRequest,
        );
        session.pr_description_reviewed = true;

        session.clear_comments(ClearScope::CommentsOnly);
        assert!(session.pr_description_reviewed);

        let (cleared, unreviewed) = session.clear_comments(ClearScope::CommentsAndReviewed);
        assert_eq!(
            (cleared, unreviewed),
            (0, 0),
            "the description is not a file"
        );
        assert!(!session.pr_description_reviewed);
    }

    #[test]
    fn should_default_commit_selection_range_to_none_for_legacy_session() {
        // given a session JSON saved before commit_selection_range existed
        // when
        let session: ReviewSession =
            serde_json::from_str(LEGACY_SESSION_JSON).expect("legacy session should parse");
        // then
        assert_eq!(session.commit_selection_range, None);
    }

    #[test]
    fn should_round_trip_pr_session_via_serde() {
        // given
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/agavra/tuicr"),
            "abcdef0123456789".to_string(),
            Some("reviews".to_string()),
            SessionDiffSource::PullRequest,
        );
        let key = PrSessionKey::new(
            crate::forge::traits::ForgeRepository::github("github.com", "agavra", "tuicr"),
            125,
            "abcdef0123456789".to_string(),
        );
        session.pr_session_key = Some(key.clone());
        // when
        let json = serde_json::to_string(&session).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        // then
        assert_eq!(restored.pr_session_key, Some(key));
        assert_eq!(restored.diff_source, SessionDiffSource::PullRequest);
    }

    #[test]
    fn should_default_reviewed_hunks_for_legacy_file_review() {
        let json = r#"{
            "path": "src/main.rs",
            "reviewed": false,
            "status": "modified",
            "file_comments": [],
            "line_comments": {},
            "content_hash": 123
        }"#;

        let review: FileReview = serde_json::from_str(json).unwrap();
        assert!(review.reviewed_hunks.is_empty());
    }

    #[test]
    fn should_roundtrip_reviewed_hunks() {
        let mut session = test_session();
        let file = test_diff_file("src/main.rs", vec![test_hunk(10, "same")]);
        let path = file.display_path().clone();
        let key = file.hunk_review_key(0).unwrap();

        session.add_diff_file(&file);
        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(key.clone());

        let json = serde_json::to_string(&session).unwrap();
        let loaded: ReviewSession = serde_json::from_str(&json).unwrap();
        assert!(loaded.is_hunk_reviewed(&path, &key));
    }

    #[test]
    fn should_preserve_reviewed_hunk_when_only_line_numbers_shift() {
        let mut session = test_session();
        let original = test_diff_file("src/main.rs", vec![test_hunk(10, "same")]);
        let path = original.display_path().clone();
        let key = original.hunk_review_key(0).unwrap();

        session.add_diff_file(&original);
        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(key.clone());

        let shifted = test_diff_file("src/main.rs", vec![test_hunk(30, "same")]);
        let shifted_key = shifted.hunk_review_key(0).unwrap();
        session.add_diff_file(&shifted);

        assert_eq!(key, shifted_key);
        assert!(session.is_hunk_reviewed(&path, &shifted_key));
    }

    #[test]
    fn should_use_line_aware_keys_for_repeated_identical_hunks() {
        let mut session = test_session();
        let original = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "same"), test_hunk(20, "same")],
        );
        let path = original.display_path().clone();
        let first_key = original.hunk_review_key(0).unwrap();
        let second_key = original.hunk_review_key(1).unwrap();

        session.add_diff_file(&original);
        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(first_key.clone());

        let shifted = test_diff_file(
            "src/main.rs",
            vec![test_hunk(30, "same"), test_hunk(40, "same")],
        );
        session.add_diff_file(&shifted);

        assert_ne!(first_key, second_key);
        assert_ne!(first_key, shifted.hunk_review_key(0).unwrap());
        assert_ne!(second_key, shifted.hunk_review_key(1).unwrap());
        assert!(!session.is_hunk_reviewed(&path, &first_key));
        assert!(!session.is_hunk_reviewed(&path, &second_key));
    }

    #[test]
    fn should_not_move_reviewed_status_between_identical_hunks() {
        let mut session = test_session();
        let original = test_diff_file(
            "src/main.rs",
            vec![
                test_hunk(10, "same"),
                test_hunk(20, "same"),
                test_hunk(30, "same"),
            ],
        );
        let path = original.display_path().clone();
        let first_key = original.hunk_review_key(0).unwrap();
        let second_key = original.hunk_review_key(1).unwrap();
        let third_key = original.hunk_review_key(2).unwrap();

        session.add_diff_file(&original);
        let review = session.get_file_mut(&path).unwrap();
        review.toggle_hunk_reviewed(first_key.clone());
        review.toggle_hunk_reviewed(second_key.clone());

        let updated = test_diff_file(
            "src/main.rs",
            vec![
                test_hunk(10, "same"),
                test_hunk(20, "changed"),
                test_hunk(30, "same"),
            ],
        );
        let updated_first_key = updated.hunk_review_key(0).unwrap();
        let updated_third_key = updated.hunk_review_key(2).unwrap();
        session.add_diff_file(&updated);

        assert_eq!(first_key, updated_first_key);
        assert_eq!(third_key, updated_third_key);
        assert!(session.is_hunk_reviewed(&path, &updated_first_key));
        assert!(!session.is_hunk_reviewed(&path, &updated.hunk_review_key(1).unwrap()));
        assert!(!session.is_hunk_reviewed(&path, &updated_third_key));
    }

    #[test]
    fn should_prune_reviewed_hunks_that_no_longer_exist() {
        let mut session = test_session();
        let original = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "kept"), test_hunk(20, "removed")],
        );
        let path = original.display_path().clone();
        let kept_key = original.hunk_review_key(0).unwrap();
        let removed_key = original.hunk_review_key(1).unwrap();

        session.add_diff_file(&original);
        let review = session.get_file_mut(&path).unwrap();
        review.toggle_hunk_reviewed(kept_key.clone());
        review.toggle_hunk_reviewed(removed_key.clone());

        let updated = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "kept"), test_hunk(30, "new")],
        );
        session.add_diff_file(&updated);

        assert!(session.is_hunk_reviewed(&path, &kept_key));
        assert!(!session.is_hunk_reviewed(&path, &removed_key));
    }

    #[test]
    fn should_preserve_reviewed_hunks_for_transient_diff_views() {
        let mut session = test_session();
        let full = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "first"), test_hunk(20, "second")],
        );
        let path = full.display_path().clone();
        let first_key = full.hunk_review_key(0).unwrap();
        let second_key = full.hunk_review_key(1).unwrap();

        session.add_diff_file(&full);
        let review = session.get_file_mut(&path).unwrap();
        review.toggle_hunk_reviewed(first_key.clone());
        review.toggle_hunk_reviewed(second_key.clone());

        let subset = test_diff_file("src/main.rs", vec![test_hunk(10, "first")]);
        session.add_diff_file_preserving_hunks(&subset);

        assert!(session.is_hunk_reviewed(&path, &first_key));
        assert!(session.is_hunk_reviewed(&path, &second_key));
    }

    fn legacy_file_review_json(reviewed: bool, content_hash: Option<u64>) -> String {
        let hash = content_hash.map_or("null".to_string(), |hash| hash.to_string());
        format!(
            r#"{{"path":"legacy.rs","reviewed":{reviewed},"status":"modified","file_comments":[],"line_comments":{{}},"content_hash":{hash}}}"#
        )
    }

    #[test]
    fn should_load_legacy_reviewed_flag_as_reviewed_for_its_stored_hash() {
        let review: FileReview =
            serde_json::from_str(&legacy_file_review_json(true, Some(42))).unwrap();

        assert_eq!(review.reviewed_diffs, BTreeSet::from([42]));
        assert!(review.is_scope_reviewed());
        assert!(review.is_reviewed_for(42));
        assert!(!review.is_reviewed_for(43));
    }

    #[test]
    fn should_load_legacy_reviewed_flag_without_hash_as_unreviewed() {
        let review: FileReview =
            serde_json::from_str(&legacy_file_review_json(true, None)).unwrap();

        assert!(review.reviewed_diffs.is_empty());
        assert!(!review.is_scope_reviewed());
    }

    #[test]
    fn should_load_legacy_unreviewed_file_with_no_reviewed_diffs() {
        let review: FileReview =
            serde_json::from_str(&legacy_file_review_json(false, Some(42))).unwrap();

        assert!(review.reviewed_diffs.is_empty());
    }

    #[test]
    fn should_round_trip_reviewed_diffs_and_write_scope_flag() {
        let mut review = FileReview::new(PathBuf::from("a.rs"), FileStatus::Modified, 7);
        review.toggle_reviewed_for(99);

        let json = serde_json::to_value(&review).unwrap();
        // Reviewed in a narrowed view only: the full scope (hash 7) is not.
        assert_eq!(json["reviewed"], serde_json::json!(false));
        assert_eq!(json["reviewed_diffs"], serde_json::json!([99]));

        let loaded: FileReview = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.reviewed_diffs, BTreeSet::from([99]));
        assert!(!loaded.is_scope_reviewed());

        review.mark_scope_reviewed();
        let json = serde_json::to_value(&review).unwrap();
        assert_eq!(json["reviewed"], serde_json::json!(true));
    }

    #[test]
    fn should_prefer_reviewed_diffs_over_the_legacy_flag_when_both_are_present() {
        let json = r#"{"path":"a.rs","reviewed":true,"status":"modified","file_comments":[],"line_comments":{},"reviewed_diffs":[],"content_hash":7}"#;
        let review: FileReview = serde_json::from_str(json).unwrap();

        assert!(review.reviewed_diffs.is_empty());
    }

    #[test]
    fn should_keep_reviewed_for_each_marked_view_independently() {
        let mut session = test_session();
        let path = PathBuf::from("a.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        let review = session.get_file_mut(&path).unwrap();

        // Commit 1's diff (hash 1) marked; commit 2's (hash 2) and the full
        // scope's (hash 100) were not.
        assert!(review.toggle_reviewed_for(1));

        assert!(session.is_file_reviewed_for(&path, 1));
        assert!(!session.is_file_reviewed_for(&path, 2));
        assert!(!session.is_file_scope_reviewed(&path));
        assert_eq!(session.reviewed_count(), 0);
        assert!(session.has_reviewed_state());
    }

    #[test]
    fn should_mark_reviewed_again_when_the_scope_diff_returns_to_a_marked_one() {
        let mut session = test_session();
        let path = PathBuf::from("a.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        session.get_file_mut(&path).unwrap().mark_scope_reviewed();

        assert!(session.add_file(path.clone(), FileStatus::Modified, 200));
        assert!(!session.is_file_scope_reviewed(&path));

        // The edit is undone: the diff is the one that was reviewed.
        assert!(!session.add_file(path.clone(), FileStatus::Modified, 100));
        assert!(session.is_file_scope_reviewed(&path));
    }

    #[test]
    fn should_not_report_invalidated_when_the_new_scope_diff_was_marked_in_a_view() {
        let mut session = test_session();
        let path = PathBuf::from("a.rs");
        session.add_file(path.clone(), FileStatus::Modified, 100);
        let review = session.get_file_mut(&path).unwrap();
        review.mark_scope_reviewed();
        review.toggle_reviewed_for(200);

        assert!(!session.add_file(path.clone(), FileStatus::Modified, 200));
        assert!(session.is_file_scope_reviewed(&path));
    }

    #[cfg(unix)]
    #[test]
    fn should_round_trip_non_utf8_file_paths() {
        use std::os::unix::ffi::OsStringExt;
        let bad = PathBuf::from(std::ffi::OsString::from_vec(b"caf\xe9.txt".to_vec()));
        let mut session = test_session();
        session.add_file(bad.clone(), FileStatus::Modified, 1);
        session.add_file(PathBuf::from("src/main.rs"), FileStatus::Modified, 2);

        let json = serde_json::to_string(&session).expect("non-UTF-8 path must serialize");
        let loaded: ReviewSession = serde_json::from_str(&json).unwrap();

        assert!(loaded.files.contains_key(&bad));
        assert_eq!(loaded.files[&bad].path, bad);
        assert!(loaded.files.contains_key(&PathBuf::from("src/main.rs")));
        assert!(json.contains("\"src/main.rs\""));
    }

    // ---- agent hunk marks ----------------------------------------------------

    fn session_with_two_hunks() -> (ReviewSession, PathBuf, Vec<String>) {
        let mut session = test_session();
        let file = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "first"), test_hunk(20, "second")],
        );
        session.add_diff_file(&file);
        (
            session,
            file.display_path().clone(),
            file.hunk_review_keys(),
        )
    }

    #[test]
    fn should_mark_hunks_for_an_agent_in_reviewed_hunks_and_the_side_map() {
        let (mut session, path, keys) = session_with_two_hunks();

        let counts = session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");

        assert_eq!(counts, Some((1, 0)));
        assert!(session.is_hunk_reviewed(&path, &keys[0]));
        let mark = session.agent_hunk_mark(&path, &keys[0]).unwrap();
        assert_eq!(
            (mark.by.as_str(), mark.reason.as_str()),
            ("Claude", "Imports")
        );
        assert!(session.agent_hunk_mark(&path, &keys[1]).is_none());
        assert_eq!(session.agent_marked_hunk_count(), 1);
        assert_eq!(session.agent_hunk_marks(), vec![(&path, &keys[0], mark)]);
    }

    #[test]
    fn should_leave_an_already_reviewed_hunk_as_it_was_when_an_agent_marks_it() {
        let (mut session, path, keys) = session_with_two_hunks();
        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(keys[0].clone());

        let counts = session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");

        assert_eq!(counts, Some((0, 1)));
        assert!(session.agent_hunk_mark(&path, &keys[0]).is_none());
        assert!(session.is_hunk_reviewed(&path, &keys[0]));
        assert_eq!(
            session.mark_hunks_by_agent(&PathBuf::from("nope.rs"), [keys[1].clone()], "a", "b"),
            None
        );
    }

    #[test]
    fn should_clear_both_the_mark_and_the_entry_when_the_reviewer_toggles_the_hunk() {
        let (mut session, path, keys) = session_with_two_hunks();
        session.mark_hunks_by_agent(&path, keys.clone(), "Claude", "Imports");

        let now_reviewed = session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(keys[0].clone());

        assert!(!now_reviewed);
        assert!(!session.is_hunk_reviewed(&path, &keys[0]));
        assert!(session.agent_hunk_mark(&path, &keys[0]).is_none());
        assert!(session.agent_hunk_mark(&path, &keys[1]).is_some());
    }

    #[test]
    fn should_never_give_a_reviewer_mark_an_agent_entry() {
        let (mut session, path, keys) = session_with_two_hunks();

        session
            .get_file_mut(&path)
            .unwrap()
            .toggle_hunk_reviewed(keys[0].clone());

        assert!(session.is_hunk_reviewed(&path, &keys[0]));
        assert!(session.agent_hunk_marks().is_empty());
    }

    #[test]
    fn should_unmark_agent_marks_by_key_reason_or_all_and_keep_reviewer_marks() {
        let (mut session, path, keys) = session_with_two_hunks();
        let other = test_diff_file("src/lib.rs", vec![test_hunk(1, "lib")]);
        session.add_diff_file(&other);
        let other_path = other.display_path().clone();
        let other_key = other.hunk_review_key(0).unwrap();
        session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");
        session.mark_hunks_by_agent(&path, [keys[1].clone()], "Claude", "Formatting");
        session.mark_hunks_by_agent(&other_path, [other_key.clone()], "Claude", "Imports");
        session
            .get_file_mut(&other_path)
            .unwrap()
            .reviewed_hunks
            .insert("user-mark".to_string());

        // by key: an agent's mark goes, a reviewer's stays, a stranger is not marked
        assert_eq!(
            session.unmark_agent_hunk(&path, &keys[1]),
            AgentUnmark::Removed
        );
        assert_eq!(
            session.unmark_agent_hunk(&other_path, "user-mark"),
            AgentUnmark::UserMark
        );
        assert_eq!(
            session.unmark_agent_hunk(&other_path, "nothing"),
            AgentUnmark::NotMarked
        );
        assert!(!session.is_hunk_reviewed(&path, &keys[1]));
        assert!(session.is_hunk_reviewed(&other_path, "user-mark"));

        // by reason: an exact match only, across files
        assert_eq!(session.unmark_agent_hunks(Some("Import")), 0);
        assert_eq!(session.unmark_agent_hunks(Some("Imports")), 2);
        assert!(session.agent_hunk_marks().is_empty());
        assert!(!session.is_hunk_reviewed(&path, &keys[0]));
        assert!(!session.is_hunk_reviewed(&other_path, &other_key));
        assert!(session.is_hunk_reviewed(&other_path, "user-mark"));

        // all
        session.mark_hunks_by_agent(&path, keys.clone(), "Claude", "x");
        assert_eq!(session.unmark_agent_hunks(None), 2);
        assert!(session.is_hunk_reviewed(&other_path, "user-mark"));
    }

    #[test]
    fn should_roundtrip_agent_marks_and_omit_the_field_when_empty() {
        let (mut session, path, keys) = session_with_two_hunks();
        let json = serde_json::to_string(&session).unwrap();
        assert!(!json.contains("agent_hunk_marks"), "{json}");

        session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");
        let json = serde_json::to_string(&session).unwrap();
        let loaded: ReviewSession = serde_json::from_str(&json).unwrap();

        assert!(json.contains("agent_hunk_marks"));
        assert_eq!(
            loaded.agent_hunk_mark(&path, &keys[0]),
            Some(&HunkMark {
                by: "Claude".to_string(),
                reason: "Imports".to_string()
            })
        );
        assert!(loaded.is_hunk_reviewed(&path, &keys[0]));
    }

    #[test]
    fn should_load_a_file_review_saved_before_agent_marks_existed() {
        let json = r#"{
            "path": "src/main.rs",
            "reviewed": false,
            "status": "modified",
            "file_comments": [],
            "line_comments": {},
            "reviewed_hunks": ["hunk-content-v1:0000000000000001:0"],
            "content_hash": 123
        }"#;

        let review: FileReview = serde_json::from_str(json).unwrap();

        assert_eq!(review.reviewed_hunks.len(), 1);
        assert!(review.agent_hunk_marks.is_empty());
    }

    #[test]
    fn should_drop_a_stale_agent_entry_when_a_session_file_is_loaded() {
        let json = r#"{
            "path": "src/main.rs",
            "reviewed": false,
            "status": "modified",
            "file_comments": [],
            "line_comments": {},
            "reviewed_hunks": ["kept"],
            "agent_hunk_marks": {
                "kept": {"by": "Claude", "reason": "Imports"},
                "gone": {"by": "Claude", "reason": "Imports"}
            },
            "content_hash": 123
        }"#;

        let review: FileReview = serde_json::from_str(json).unwrap();

        assert_eq!(
            review.agent_hunk_marks.keys().collect::<Vec<_>>(),
            vec!["kept"]
        );
    }

    #[test]
    fn should_prune_the_agent_mark_of_a_hunk_that_disappears() {
        let (mut session, path, keys) = session_with_two_hunks();
        session.mark_hunks_by_agent(&path, keys.clone(), "Claude", "Imports");

        // the second hunk is gone from the new diff
        let updated = test_diff_file(
            "src/main.rs",
            vec![test_hunk(10, "first"), test_hunk(30, "new")],
        );
        session.add_diff_file(&updated);

        assert!(session.agent_hunk_mark(&path, &keys[0]).is_some());
        assert!(session.agent_hunk_mark(&path, &keys[1]).is_none());
        assert_eq!(session.agent_marked_hunk_count(), 1);
    }

    #[test]
    fn should_clear_agent_marks_with_the_review_marks() {
        let (mut session, path, keys) = session_with_two_hunks();
        session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");

        session.clear_comments(ClearScope::CommentsOnly);
        assert_eq!(session.agent_marked_hunk_count(), 1);
        session.clear_comments(ClearScope::CommentsAndReviewed);

        assert_eq!(session.agent_marked_hunk_count(), 0);
        assert!(!session.has_reviewed_state());
    }

    #[test]
    fn should_count_a_session_holding_only_agent_marks_as_reviewed_state() {
        let (mut session, path, keys) = session_with_two_hunks();
        assert!(!session.has_reviewed_state());

        session.mark_hunks_by_agent(&path, [keys[0].clone()], "Claude", "Imports");

        assert!(session.has_reviewed_state());
    }

    #[test]
    fn should_trim_and_validate_a_mark_reason() {
        assert_eq!(
            HunkMark::normalize_reason("  Imports \n").unwrap(),
            "Imports"
        );
        assert!(HunkMark::normalize_reason("   ").is_err());
        let longest = "é".repeat(HunkMark::MAX_REASON_CHARS);
        assert_eq!(HunkMark::normalize_reason(&longest).unwrap(), longest);
        let err =
            HunkMark::normalize_reason(&"x".repeat(HunkMark::MAX_REASON_CHARS + 1)).unwrap_err();
        assert!(err.contains("short label"), "{err}");
    }
}
