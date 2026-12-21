use crate::editor::{EditorError, LaunchState};
use crate::forge::local_git::{head_commit, path_modified, read_blob};
use crate::forge::traits::ForgeFileLinesRequest;

use super::editor_target::{
    SnapshotNotice, SnapshotReason, materialize, short_sha, snapshot_path, snapshot_root,
};
use super::*;

/// The parts of a `DiffFile` that editor-target resolution needs.
///
/// Copied out before resolving so the `&mut self` message setters stay usable
/// with `self.diff_files` no longer borrowed.
struct ReviewedFile {
    display_path: PathBuf,
    old_path: Option<PathBuf>,
    new_path: Option<PathBuf>,
    status: FileStatus,
    is_binary: bool,
}

impl App {
    pub fn can_stage(&self) -> bool {
        matches!(
            self.diff_source,
            DiffSource::Unstaged | DiffSource::StagedAndUnstaged
        )
    }

    pub fn stage_reviewed_files(&mut self) {
        if !self.can_stage() {
            self.set_error("Staging only available when viewing unstaged diffs");
            return;
        }
        let reviewed_paths: Vec<_> = self
            .diff_files
            .iter()
            .filter(|file| !file.is_commit_message && self.is_file_reviewed(file))
            .map(|file| file.display_path().clone())
            .collect();
        if reviewed_paths.is_empty() {
            self.set_warning("No reviewed files to stage");
            return;
        }
        let mut staged = 0;
        for path in &reviewed_paths {
            let old_path = self
                .diff_files
                .iter()
                .find(|file| file.display_path() == path && file.status == FileStatus::Renamed)
                .and_then(|file| file.old_path.clone())
                .filter(|old_path| old_path != path);
            for stage_path in std::iter::once(path).chain(old_path.as_ref()) {
                if let Err(e) = self.vcs.stage_file(stage_path) {
                    self.set_error(format!("Failed to stage {}: {e}", stage_path.display()));
                    return;
                }
            }
            staged += 1;
        }
        self.set_message(format!("Staged {} reviewed file(s)", staged));
        match self.reload_diff_files() {
            Err(TuicrError::NoChanges) => {
                self.diff_files.clear();
                self.reset_diff_state();
                self.file_list_state = FileListState::default();
                self.clear_expanded_gaps();
                self.rebuild_annotations();
            }
            Err(error) => self.set_error(format!("Reload after staging failed: {error}")),
            Ok(_) => {}
        }
    }

    pub fn current_file(&self) -> Option<&DiffFile> {
        self.diff_files.get(self.diff_state.current_file_idx)
    }

    pub fn current_file_path(&self) -> Option<&PathBuf> {
        if self.is_cursor_in_overview() {
            return None;
        }
        self.current_file().map(|f| f.display_path())
    }

    /// Takes the queued editor target after action dispatch.
    ///
    /// The main event loop consumes this after leaving raw mode and the
    /// alternate screen,
    /// because `App` does not own terminal state.
    pub fn take_pending_editor_target(&mut self) -> Option<EditorTarget> {
        self.pending_editor_target.take()
    }

    /// Tracks a launched windowed editor so it gets cleaned up once it exits
    /// and a failed launch gets reported.
    pub fn track_editor_launch(&mut self, launch: EditorLaunch) {
        self.editor_launches.push(launch);
    }

    /// Cleans up exited windowed editors and reports the ones that never
    /// started.
    ///
    /// Returns whether a message was set.
    pub fn poll_editor_launches(&mut self) -> bool {
        let mut failures = Vec::new();
        self.editor_launches
            .retain_mut(|launch| match launch.poll() {
                LaunchState::Running => true,
                LaunchState::Exited => false,
                LaunchState::FailedToLaunch(status) => {
                    failures.push(status);
                    false
                }
            });
        let reported = !failures.is_empty();
        for status in failures {
            self.set_error(EditorError::Exit(status).to_string());
        }
        reported
    }

    /// Resolves the currently focused UI item into an editor target.
    ///
    /// The resolved target is queued on `pending_editor_target` so the main
    /// event loop can perform the terminal handoff.
    /// Invalid focus states are reported through the status bar instead.
    pub fn queue_editor_for_focused_item(&mut self) {
        self.queue_editor_in(None);
    }

    /// Like [`Self::queue_editor_for_focused_item`], but the editor opens in
    /// a new pane beside tuicr's instead of taking over its terminal.
    pub fn queue_editor_in_split(&mut self, split: PaneSplit) {
        self.queue_editor_in(Some(split));
    }

    fn queue_editor_in(&mut self, split: Option<PaneSplit>) {
        self.pending_editor_split = split;
        match self.focused_panel {
            FocusedPanel::FileList => match self.get_selected_tree_item() {
                Some(FileTreeItem::File { file_idx, .. }) => {
                    self.queue_editor_for_file_idx(file_idx, None)
                }
                Some(FileTreeItem::Directory { .. }) => {
                    self.set_warning("Select a file to open in editor");
                }
                None => self.set_warning("No file selected"),
            },
            FocusedPanel::Diff => {
                let annotation = self.line_annotations.get(self.diff_state.cursor_line);
                let file_idx = match annotation {
                    Some(
                        AnnotatedLine::Expander { gap_id, .. }
                        | AnnotatedLine::HiddenLines { gap_id, .. }
                        | AnnotatedLine::ExpandedContext { gap_id, .. },
                    ) => gap_id.file_idx,
                    Some(annotation) => {
                        annotation_file_idx(annotation).unwrap_or(self.diff_state.current_file_idx)
                    }
                    None => self.diff_state.current_file_idx,
                };
                let line = match annotation {
                    Some(AnnotatedLine::ExpandedContext { gap_id, line_idx }) => self
                        .get_expanded_line(gap_id, *line_idx)
                        .and_then(|line| line.new_lineno.or(line.old_lineno)),
                    _ => self.get_line_at_cursor().map(|(line, _side)| line),
                };
                self.queue_editor_for_file_idx(file_idx, line);
            }
            FocusedPanel::Comments | FocusedPanel::CommitSelector => {
                self.set_warning("Focus a file or diff line to open in editor");
            }
        }
    }

    fn queue_editor_for_file_idx(&mut self, file_idx: usize, line: Option<u32>) {
        self.pending_editor_notice = None;
        let Some(file) = self.diff_files.get(file_idx) else {
            self.set_warning("No file selected");
            return;
        };
        if file.is_commit_message {
            self.set_warning("Commit message has no local file to open");
            return;
        }

        let reviewed_file = ReviewedFile {
            display_path: file.display_path().clone(),
            old_path: file.old_path.clone(),
            new_path: file.new_path.clone(),
            status: file.status,
            is_binary: file.is_binary,
        };
        // PR mode's root_path is the synthetic forge:host/owner/repo
        // identity, never a real directory.
        let checkout = if self.vcs_info.root_path.is_absolute() {
            Some(self.vcs_info.root_path.clone())
        } else {
            self.forge_backend
                .as_deref()
                .and_then(|backend| backend.local_checkout_path())
        };

        // A PR diff describes the PR's revision, which the checkout may not
        // hold — resolving against the working tree would open the wrong text,
        // at a line number computed for other content.
        if let DiffSource::PullRequest(pr) = self.diff_source.clone() {
            match self.pr_editor_target(&pr, &reviewed_file, checkout.as_deref(), line) {
                Ok((target, notice)) => {
                    self.pending_editor_target = Some(target);
                    self.pending_editor_notice = notice;
                }
                Err(warning) => self.set_warning(warning),
            }
            return;
        }

        let Some(root) = checkout else {
            self.set_warning(format!(
                "Cannot open {}: no local checkout",
                reviewed_file.display_path.display()
            ));
            return;
        };

        let path = root.join(&reviewed_file.display_path);
        // Deleted files have diff rows, but no worktree file the external
        // editor can open.
        if !path.exists() {
            self.set_warning(format!(
                "Cannot open {}: file does not exist",
                path.display()
            ));
            return;
        }

        self.pending_editor_target = Some(EditorTarget {
            label: reviewed_file.display_path.display().to_string(),
            path,
            line,
        });
    }

    /// Resolve a PR file to something `$EDITOR` can open at the revision under
    /// review.
    ///
    /// The worktree copy wins when it *is* that revision, because it is the only
    /// file the user can edit. Otherwise the reviewed content goes to a
    /// read-only snapshot, so the text and the line the cursor sits on match the
    /// diff. A snapshot of the PR head comes with the warning to show once
    /// the editor is open, unless it was already shown for this head. `Err`
    /// carries the status-bar warning: nothing here is worth stopping the
    /// review for.
    fn pr_editor_target(
        &self,
        pr: &PullRequestDiffSource,
        file: &ReviewedFile,
        checkout: Option<&Path>,
        line: Option<u32>,
    ) -> std::result::Result<(EditorTarget, Option<SnapshotNotice>), String> {
        let display_path = file.display_path.display().to_string();
        let Some(request) = ForgeFileLinesRequest::for_file(
            pr.key.repository.clone(),
            pr.base_sha.clone(),
            pr.key.head_sha.clone(),
            file.status,
            file.old_path.as_ref(),
            file.new_path.as_ref(),
            (0, 0),
        ) else {
            return Err(format!("Cannot open {display_path}: the diff has no path"));
        };
        let revision_path = request.path.clone();
        let sha = request.sha().to_string();
        let short = short_sha(&sha).to_string();
        let worktree = checkout.map(|root| root.join(&revision_path));

        // Blob reads and forge responses are lossy UTF-8, so snapshotting a
        // binary file would corrupt it; the worktree copy is the only one safe
        // to hand over.
        if file.is_binary {
            return match worktree.filter(|path| path.exists()) {
                Some(path) => Ok((
                    EditorTarget {
                        path,
                        line,
                        label: display_path,
                    },
                    None,
                )),
                None => Err(format!(
                    "Cannot open {display_path}: binary file is not in the local checkout"
                )),
            };
        }

        let content = match checkout.and_then(|root| read_blob(root, &sha, &revision_path)) {
            Some(content) => content,
            None => match self.forge_backend.as_deref() {
                Some(backend) => backend
                    .fetch_file_content(request)
                    .map_err(|err| format!("Cannot read {display_path} at {short}: {err}"))?,
                None => {
                    return Err(format!(
                        "Cannot open {display_path}: no local checkout and no forge backend"
                    ));
                }
            },
        };

        if let Some(path) = worktree
            && std::fs::read_to_string(&path).is_ok_and(|on_disk| on_disk == content)
        {
            return Ok((
                EditorTarget {
                    path,
                    line,
                    label: display_path,
                },
                None,
            ));
        }

        let root = snapshot_root(&pr.key, &sha)
            .map_err(|err| format!("Cannot write a {short} copy of {display_path}: {err}"))?;
        let Some(path) = snapshot_path(&root, &revision_path) else {
            return Err(format!(
                "Cannot open {display_path}: the path escapes the snapshot directory"
            ));
        };
        materialize(&root, &path, &content)
            .map_err(|err| format!("Cannot write a {short} copy of {display_path}: {err}"))?;
        // A file the PR deletes exists only at the base: no checkout can hold
        // it, so there is nothing to tell the user to do.
        let notice =
            (sha == pr.key.head_sha && !self.snapshot_warned_heads.contains(&sha)).then(|| {
                let local_head = checkout.and_then(head_commit);
                let reason = SnapshotReason::classify(checkout, local_head, &sha, || {
                    checkout.and_then(|root| path_modified(root, &revision_path))
                });
                SnapshotNotice::new(&pr.key, &display_path, &path, &reason)
            });
        Ok((
            EditorTarget {
                path,
                line,
                label: format!("{display_path} @ {short} (read-only PR copy)"),
            },
            notice,
        ))
    }

    /// Call once the queued editor has opened: shows the snapshot warning
    /// queued with it, if any, in place of the `Opened …` message, and
    /// remembers its head so it is not repeated. An open that fails before
    /// this is called drops it, since queueing the next editor clears it. A
    /// windowed editor that starts and then exits with an error still counts
    /// as shown: telling that apart is not worth tracking per launch.
    pub fn show_pending_editor_notice(&mut self) {
        let Some(notice) = self.pending_editor_notice.take() else {
            return;
        };
        if self.snapshot_warned_heads.insert(notice.head_sha) {
            self.set_sticky_warning_with_details(notice.summary, notice.details);
        }
    }

    pub fn toggle_reviewed(&mut self) {
        if self.is_cursor_on_pr_description() {
            self.toggle_pr_description_reviewed();
            return;
        }
        let file_idx = self.diff_state.current_file_idx;
        self.toggle_reviewed_for_file_idx(file_idx, true);
    }

    fn is_cursor_on_pr_description(&self) -> bool {
        matches!(
            self.line_annotations.get(self.diff_state.cursor_line),
            Some(AnnotatedLine::PrInfoLine { .. })
        )
    }

    /// Mark the PR description reviewed (collapsing it to its title row) or
    /// unreviewed (expanding it again). The cursor parks on the title row,
    /// which is the only row left when collapsing.
    pub fn toggle_pr_description_reviewed(&mut self) {
        if self.pr_info.is_none() {
            return;
        }
        self.session.pr_description_reviewed = !self.session.pr_description_reviewed;
        self.dirty = true;
        self.rebuild_annotations();
        self.diff_state.cursor_line = 0;
        self.ensure_cursor_visible();
    }

    pub fn toggle_reviewed_for_file_idx(&mut self, file_idx: usize, adjust_cursor: bool) {
        let Some(file) = self.diff_files.get(file_idx) else {
            return;
        };
        let path = file.display_path().clone();
        let review_key = self.file_review_key(file);
        // A file reads reviewed through its own mark or through every hunk
        // being marked with `R`. Reopening it has to clear whichever holds it,
        // or the row would stay checked; the hunk marks of a partly marked
        // file are kept.
        let hunk_marks_to_clear = self
            .session
            .files
            .get(&path)
            .filter(|review| self.all_hunks_marked(review, file))
            .map(|_| self.hunk_review_keys_of(file));
        let reads_reviewed = self.is_file_reviewed(file);

        // Only this file's reveal ends: a file opened from the tree stays
        // open while `r` toggles another file from the tree.
        if self.revealed_reviewed_file.as_ref() == Some(&path) {
            self.revealed_reviewed_file = None;
        }
        // Marking a file reviewed (or unreviewed) restates how it should look,
        // so a `Space` override from before must not keep it open or shut.
        self.collapse_override.remove(&path);
        if let Some(review) = self.session.get_file_mut(&path) {
            if reads_reviewed {
                review.reviewed_diffs.remove(&review_key);
                for key in hunk_marks_to_clear.iter().flat_map(|keys| keys.iter()) {
                    review.unmark_hunk(key);
                }
            } else {
                review.reviewed_diffs.insert(review_key);
            }
            self.dirty = true;

            // Update current_file_idx before rebuilding annotations:
            // single-file view filters annotations against it.
            if adjust_cursor {
                self.diff_state.current_file_idx = file_idx;
                self.rebuild_annotations();
            } else {
                // From the tree the diff cursor stays where it was, so it has
                // to keep its row as this file folds or opens above it.
                let tree_item = self.get_selected_tree_item();
                self.rebuild_annotations_keeping_cursor(None);
                self.restore_tree_selection(tree_item);
            }

            // With reviewed files hidden, the row just marked is gone: there is
            // no header line left to park on, and the tree selection would be
            // pointing at whatever shifted up into its place. Move to the next
            // file still in the queue instead. Runs regardless of
            // `adjust_cursor`, because the tree selection has to move either
            // way once the row it names disappears.
            if !self.file_idx_passes_filter(file_idx) {
                self.advance_past_hidden_file(file_idx);
                return;
            }

            if adjust_cursor {
                let header_line = self.calculate_file_scroll_offset(file_idx);
                self.diff_state.cursor_line = header_line;
                self.ensure_cursor_visible();
            }
        }
    }

    /// Land somewhere sensible after marking `file_idx` reviewed hid it: the
    /// next file still visible after it, wrapping to the first, or the overview
    /// when the queue is empty.
    fn advance_past_hidden_file(&mut self, file_idx: usize) {
        let visible = self.filtered_file_indices();
        let target = visible
            .iter()
            .find(|&&idx| idx > file_idx)
            .or_else(|| visible.first())
            .copied();

        match target {
            Some(idx) => self.jump_to_file(idx),
            None => {
                // Nothing left to review. Park at the overview so the diff
                // pane shows its empty state rather than a stale offset, and
                // name the command that brings the rows back.
                self.diff_state.current_file_idx = 0;
                self.diff_state.cursor_line = 0;
                self.diff_state.scroll_offset = 0;
                self.file_list_state.select(0);
                self.set_message("All files reviewed \u{00b7} :set reviewed shows them again");
            }
        }
    }

    pub(in crate::app) fn hunk_at_cursor(&self) -> Option<(usize, usize)> {
        match self.line_annotations.get(self.diff_state.cursor_line)? {
            AnnotatedLine::HunkHeader { file_idx, hunk_idx }
            | AnnotatedLine::DiffLine {
                file_idx, hunk_idx, ..
            }
            | AnnotatedLine::SideBySideLine {
                file_idx, hunk_idx, ..
            } => Some((*file_idx, *hunk_idx)),
            _ => None,
        }
    }

    fn hunk_review_target(&self, file_idx: usize, hunk_idx: usize) -> Option<(PathBuf, String)> {
        let file = self.diff_files.get(file_idx)?;
        let key = self.hunk_review_keys_of(file).get(hunk_idx)?.clone();
        Some((file.display_path().clone(), key))
    }

    /// [`DiffFile::hunk_review_keys`], cached per path in `hunk_keys_cache`.
    ///
    /// Computing the keys hashes every line of the file, and the reviewed
    /// predicates ask for them several times per file each frame. An entry
    /// is reused only while the file's hunks have the fingerprint they had
    /// when it was made, so a reloaded or rebuilt diff misses the cache.
    pub(in crate::app) fn hunk_review_keys_of(&self, file: &DiffFile) -> Arc<[String]> {
        let fingerprint = hunk_keys_fingerprint(file);
        let path = file.display_path();
        if let Some((cached, keys)) = self.hunk_keys_cache.borrow().get(path)
            && *cached == fingerprint
        {
            return Arc::clone(keys);
        }
        let keys: Arc<[String]> = file.hunk_review_keys().into();
        self.hunk_keys_cache
            .borrow_mut()
            .insert(path.clone(), (fingerprint, Arc::clone(&keys)));
        keys
    }

    pub(in crate::app) fn hunk_header_line(
        &self,
        file_idx: usize,
        hunk_idx: usize,
    ) -> Option<usize> {
        self.line_annotations.iter().position(|line| {
            matches!(
                line,
                AnnotatedLine::HunkHeader {
                    file_idx: candidate_file_idx,
                    hunk_idx: candidate_hunk_idx
                } if *candidate_file_idx == file_idx && *candidate_hunk_idx == hunk_idx
            )
        })
    }

    /// Key naming the diff of `file` as the current view shows it, the unit a
    /// file-level reviewed mark (`r`) covers.
    ///
    /// Normally the diff's own `content_hash`, so a commit, a narrowed range
    /// and the whole range each have their own mark, and a mark comes back on
    /// any view showing the same diff. A file without hunks (binary, too
    /// large, rename-only) hashes the same in every commit, so under a strict
    /// commit selection its key also names the selected commits; otherwise a
    /// mark from one commit would carry over to every other.
    pub fn file_review_key(&self, file: &DiffFile) -> u64 {
        if !file.hunks.is_empty()
            || !Self::is_strict_commit_selection(
                self.commit_selection_range,
                self.review_commits.len(),
            )
        {
            return file.content_hash;
        }
        let Some((start, end)) = self.commit_selection_range else {
            return file.content_hash;
        };
        let mut hasher = crate::hash::Fnv1aHasher::new();
        hasher.write(&file.content_hash.to_le_bytes());
        for commit in self.review_commits.iter().take(end + 1).skip(start) {
            hasher.write(commit.id.as_bytes());
            hasher.write(&[0]);
        }
        hasher.finish()
    }

    /// The single on-screen predicate for a file reading as reviewed: the diff
    /// of `file` that the current view shows was marked reviewed with `r`, or
    /// every one of its hunks is marked with `R`.
    ///
    /// Only the screen reads hunk marks this way. The session's scope answer
    /// ([`FileReview::is_scope_reviewed`]: the sessions list, the exit summary
    /// and the persisted `reviewed` flag) still counts `r` alone.
    pub fn is_file_reviewed(&self, file: &DiffFile) -> bool {
        self.session
            .files
            .get(file.display_path())
            .is_some_and(|review| {
                review.is_reviewed_for(self.file_review_key(file))
                    || self.all_hunks_marked(review, file)
            })
    }

    /// Whether `file` has hunks and every one of them is marked with `R`.
    ///
    /// Hunk keys are distinct within a file, so a file with fewer marks than
    /// hunks cannot have them all marked: that check comes first and spares
    /// the key lookup, the common case for a file with no or a few marks.
    /// Marks left over from other views (kept for narrowed selections) only
    /// get a file past that check, never through the key comparison.
    fn all_hunks_marked(&self, review: &FileReview, file: &DiffFile) -> bool {
        !file.hunks.is_empty()
            && review.reviewed_hunks.len() >= file.hunks.len()
            && self
                .hunk_review_keys_of(file)
                .iter()
                .all(|key| review.reviewed_hunks.contains(key))
    }

    /// [`Self::is_file_reviewed`] by index into `diff_files`.
    pub fn is_file_idx_reviewed(&self, file_idx: usize) -> bool {
        self.diff_files
            .get(file_idx)
            .is_some_and(|file| self.is_file_reviewed(file))
    }

    pub fn is_hunk_reviewed(&self, file_idx: usize, hunk_idx: usize) -> bool {
        // Skip key computation (which hashes every hunk in the file) when this
        // file has no reviewed hunks — the common case for users not using `R`.
        let Some(file) = self.diff_files.get(file_idx) else {
            return false;
        };
        match self.session.files.get(file.display_path()) {
            Some(review) if !review.reviewed_hunks.is_empty() => {}
            _ => return false,
        }

        let Some((path, key)) = self.hunk_review_target(file_idx, hunk_idx) else {
            return false;
        };
        self.session.is_hunk_reviewed(&path, &key)
    }

    /// Whether a file should currently hide its body, leaving only its header
    /// row.
    ///
    /// Checked in override order. `Space` sets an explicit per-file entry in
    /// `collapse_override` that always wins, because it is what lets a
    /// reviewed or generated file be peeked at (or re-hidden) without
    /// touching either status. Failing that, reviewed files collapse so a
    /// long review stream shrinks as it is worked through. Failing that,
    /// files `.gitattributes` marks as code-generated collapse when collapse
    /// is on. A summary jump reveals its target file ahead of all of these,
    /// without changing any persisted marker.
    ///
    /// The checks are ordered so a session with no overrides and no generated
    /// files costs what it did before: `collapse_override` is empty unless the
    /// user has pressed `Space`, and `collapse_generated` is a bare bool.
    pub fn should_collapse_file(&self, file_idx: usize) -> bool {
        if self.is_single_file_view {
            return false;
        }

        let Some(file) = self.diff_files.get(file_idx) else {
            return false;
        };
        let path = file.display_path();
        // A summary jump has to land on a drawn row, so its target beats
        // every other reason to collapse, including a `Space` override.
        if self.revealed_reviewed_file.as_ref() == Some(path) {
            return false;
        }
        if let Some(entry) = self.collapse_override.get(path)
            && entry.content_hash == file.content_hash
        {
            return entry.collapsed;
        }
        self.is_file_reviewed(file)
            || (self.collapse_generated && self.generated_files.contains(path))
    }

    /// Toggle whether the file under the cursor shows its diff body,
    /// independent of its reviewed or generated status — those only decide
    /// the default before `Space` is pressed.
    ///
    /// Keyed by path rather than index so the override survives the reloads
    /// and commit-selection changes that replace `diff_files` wholesale.
    pub fn toggle_file_collapse(&mut self) -> bool {
        // Above the first file (PR description, review or issue comments)
        // `current_file_idx` still reads 0, but no file is under the cursor.
        if self.is_cursor_in_overview() {
            return false;
        }
        self.toggle_file_collapse_for(self.diff_state.current_file_idx)
    }

    /// Expand or collapse `file_idx`'s body with a sticky `Space` override,
    /// park the diff cursor on its header and make it the current file.
    /// Shared by `Space` in the diff and `Space` on a file row in the tree.
    pub fn toggle_file_collapse_for(&mut self, file_idx: usize) -> bool {
        // Single-file view never collapses, so an override would report a
        // change that never reaches the screen.
        if self.is_single_file_view {
            return false;
        }
        let Some((path, content_hash)) = self
            .diff_files
            .get(file_idx)
            .map(|file| (file.display_path().clone(), file.content_hash))
        else {
            return false;
        };
        let currently_collapsed = self.should_collapse_file(file_idx);
        // An explicit `Space` replaces a summary or comment reveal, which
        // would otherwise outrank the override and swallow the keypress.
        if self.revealed_reviewed_file.as_ref() == Some(&path) {
            self.revealed_reviewed_file = None;
        }
        self.collapse_override.insert(
            path,
            CollapseOverride {
                collapsed: !currently_collapsed,
                content_hash,
            },
        );
        self.rebuild_annotations();
        self.set_message(if currently_collapsed {
            "File expanded"
        } else {
            "File collapsed"
        });
        // Under `:set noreviewed` a reviewed file shows only while revealed,
        // so collapsing it drops its rows. Parking on it would leave
        // `current_file_idx` naming a file with no rows and, for the last
        // file, the cursor past the end.
        if !self.file_idx_passes_filter(file_idx) {
            self.advance_past_hidden_file(file_idx);
            return true;
        }
        self.diff_state.current_file_idx = file_idx;
        self.diff_state.cursor_line = self.calculate_file_scroll_offset(file_idx);
        self.ensure_cursor_visible();
        true
    }

    /// Local comments plus visible remote threads on a file whose body is
    /// collapsed, for the count on its header. Zero for an expanded file,
    /// whose comments render inline.
    pub fn collapsed_file_comment_count(&self, file_idx: usize) -> usize {
        if !self.should_collapse_file(file_idx) {
            return 0;
        }
        let Some(file) = self.diff_files.get(file_idx) else {
            return 0;
        };
        let path = file.display_path();
        let mut count = 0;
        if let Some(review) = self.session.files.get(path)
            && (!review.file_comments.is_empty() || !review.line_comments.is_empty())
        {
            let commit_set = self.selected_commit_set();
            count += review
                .file_comments
                .iter()
                .chain(review.line_comments.values().flatten())
                .filter(|comment| Self::comment_visible_with(comment, commit_set.as_ref()))
                .count();
        }
        if !self.forge_review_threads.is_empty() {
            let path = path.to_string_lossy();
            count += self
                .forge_review_threads
                .iter()
                .filter(|thread| thread.path == *path)
                .filter(|thread| self.remote_thread_render_decision(thread).is_some())
                .count();
        }
        count
    }

    /// Of the comments `collapsed_file_comment_count` counts, those the
    /// reviewer has not marked seen: local comments by another author, and
    /// remote threads with a new comment. A reviewed file stays collapsed
    /// when one arrives; its header says so instead.
    pub fn collapsed_file_new_thread_count(&self, file_idx: usize) -> usize {
        if !self.should_collapse_file(file_idx) {
            return 0;
        }
        let Some(file) = self.diff_files.get(file_idx) else {
            return 0;
        };
        let path = file.display_path();
        let commit_set = self.selected_commit_set();
        let local = self.session.files.get(path).map_or(0, |review| {
            review
                .file_comments
                .iter()
                .chain(review.line_comments.values().flatten())
                .filter(|comment| Self::comment_visible_with(comment, commit_set.as_ref()))
                .filter(|comment| self.local_comment_is_new(comment))
                .count()
        });
        let path = path.to_string_lossy();
        let remote = self
            .forge_review_threads
            .iter()
            .filter(|thread| thread.path == *path)
            .filter(|thread| self.remote_thread_render_decision(thread).is_some())
            .filter(|thread| self.remote_thread_is_new(thread))
            .count();
        local + remote
    }

    /// Show the body of a collapsed file without touching its reviewed mark
    /// or `Space` override, so a jump or a new comment lands on drawn rows.
    /// Returns whether anything changed; the caller rebuilds annotations.
    pub(in crate::app) fn reveal_file_if_collapsed(&mut self, file_idx: usize) -> bool {
        if !self.should_collapse_file(file_idx) {
            return false;
        }
        self.reveal_reviewed_file(file_idx);
        true
    }

    pub(in crate::app) fn reveal_reviewed_file(&mut self, file_idx: usize) {
        self.revealed_reviewed_file = self
            .diff_files
            .get(file_idx)
            .map(|file| file.display_path().clone());
    }

    /// A reviewed file whose body is drawn: revealed by a jump (tree
    /// `Enter`, the file picker, a summary or comment jump), expanded with
    /// `Space`, or shown in single-file view. Its `R`-marked hunks show their
    /// code, dimmed, instead of folding to the `✓ @@` header.
    ///
    /// Defined through [`Self::should_collapse_file`] so the two cannot drift
    /// apart; a collapsed reviewed file still reports its `R` hunks folded.
    pub fn is_reviewed_file_opened(&self, file_idx: usize) -> bool {
        !self.should_collapse_file(file_idx) && self.is_file_idx_reviewed(file_idx)
    }

    /// Whether a reviewed hunk should currently hide its body. Summary jumps
    /// may temporarily reveal one reviewed hunk without changing the persisted
    /// reviewed marker used by [`Self::is_hunk_reviewed`]. In an opened
    /// reviewed file ([`Self::is_reviewed_file_opened`]) no hunk folds, so a
    /// file reviewed hunk by hunk can still be read.
    ///
    /// Annotations, row heights, both renderers and gap hit-testing all ask
    /// this, so their row counts stay in step.
    pub fn should_collapse_hunk(&self, file_idx: usize, hunk_idx: usize) -> bool {
        if !self.is_hunk_reviewed(file_idx, hunk_idx) {
            return false;
        }
        if self.is_reviewed_file_opened(file_idx) {
            return false;
        }

        self.hunk_review_target(file_idx, hunk_idx)
            .is_none_or(|target| self.revealed_reviewed_hunk.as_ref() != Some(&target))
    }

    /// Fold a revealed file (and a revealed reviewed hunk) back once the
    /// cursor's file is another one. Reveals come from tree `Enter`, a click
    /// on a tree file row, the file picker, summary and comment jumps,
    /// starting a comment on a collapsed header, and `:N` / `--line`; they
    /// never change a mark, so folding back only redraws.
    ///
    /// Called by `handler::dispatch_once` after each key action and by
    /// `handler::handle_mouse_event` after each mouse event, never from inside
    /// a motion: callers such as the summary jump still hold row indices
    /// while they move the cursor. Keys that skip `dispatch_once` (vim keys
    /// in the comment editor, global keys) are fine: Comment mode is exempt
    /// below, and the fold waits for the next key.
    ///
    /// Rows above the cursor may disappear, so the cursor keeps its row by
    /// identity, at the same screen row.
    pub fn fold_back_revealed_file(&mut self) {
        if self.revealed_reviewed_file.is_none() && self.revealed_reviewed_hunk.is_none() {
            return;
        }
        // Single-file view never collapses. The overview reports file 0, so
        // entering it must not fold a reveal of another file. A comment being
        // written stays where it is. A visual selection (or a mouse press
        // that may become one) holds row indices the rebuild would not move.
        if self.is_single_file_view
            || self.input_mode == InputMode::Comment
            || self.input_mode == InputMode::VisualSelect
            || self.visual_selection.is_some()
            || self.mouse_drag_active
            || self.is_cursor_in_overview()
        {
            return;
        }
        let Some(here) = self
            .diff_files
            .get(self.diff_state.current_file_idx)
            .map(|file| file.display_path().clone())
        else {
            return;
        };
        let mut changed = false;
        if self
            .revealed_reviewed_file
            .as_ref()
            .is_some_and(|path| *path != here)
        {
            self.revealed_reviewed_file = None;
            changed = true;
        }
        if self
            .revealed_reviewed_hunk
            .as_ref()
            .is_some_and(|(path, _)| *path != here)
        {
            self.revealed_reviewed_hunk = None;
            changed = true;
        }
        if !changed {
            return;
        }
        // A file revealed past `:set noreviewed` or `i`/`e` leaves the tree as
        // it folds, so tree rows shift; keep the tree and the comments
        // navigator on the same items.
        let tree_item = self.get_selected_tree_item();
        let navigator_key = self
            .build_comment_navigator_items()
            .get(self.comment_navigator_state.selected())
            .map(|item| item.key.clone());
        self.rebuild_annotations_keeping_cursor(None);
        self.restore_tree_selection(tree_item);
        if let Some(key) = navigator_key
            && let Some(idx) = self
                .build_comment_navigator_items()
                .iter()
                .position(|item| item.key == key)
        {
            self.comment_navigator_state.select(idx);
        }
    }

    pub(in crate::app) fn reveal_reviewed_hunk(&mut self, file_idx: usize, hunk_idx: usize) {
        self.revealed_reviewed_hunk = self.hunk_review_target(file_idx, hunk_idx);
    }

    pub fn should_render_gap_before_hunk(&self, file_idx: usize, hunk_idx: usize) -> bool {
        // Reviewed hunks collapse as a complete review unit: their body and
        // adjoining hidden-context controls disappear with the header.
        !self.should_collapse_hunk(file_idx, hunk_idx)
            && (hunk_idx == 0 || !self.should_collapse_hunk(file_idx, hunk_idx - 1))
    }

    pub fn toggle_hunk_reviewed(&mut self) {
        let Some((file_idx, hunk_idx)) = self.hunk_at_cursor() else {
            self.set_warning("Move cursor to a hunk to toggle reviewed");
            return;
        };
        self.revealed_reviewed_hunk = None;

        let Some((path, key)) = self.hunk_review_target(file_idx, hunk_idx) else {
            self.set_warning("Move cursor to a hunk to toggle reviewed");
            return;
        };

        // A file already reviewed with `r` can show its hunks (single-file
        // view, `Space`, a summary jump); marking one of them changes nothing
        // about the file, so only a change to reviewed moves the view.
        let was_file_reviewed = self.is_file_idx_reviewed(file_idx);
        let Some(review) = self.session.get_file_mut(&path) else {
            return;
        };

        let reviewed = review.toggle_hunk_reviewed(key);
        self.dirty = true;
        // Marking the last open hunk makes the file read reviewed, so it now
        // collapses or hides the way `r` would make it: a `Space` override
        // from before must not keep it open, as with `r`.
        let file_reviewed = reviewed && !was_file_reviewed && self.is_file_idx_reviewed(file_idx);
        if file_reviewed {
            if self.revealed_reviewed_file.as_ref() == Some(&path) {
                self.revealed_reviewed_file = None;
            }
            self.collapse_override.remove(&path);
            self.rebuild_annotations();
        } else {
            // Unmarking one hunk of an opened file reviewed hunk by hunk
            // folds its other `R` hunks, some of them above the cursor, so
            // the toggled header keeps its screen row.
            self.rebuild_annotations_keeping_cursor(Some(AnnotatedLine::HunkHeader {
                file_idx,
                hunk_idx,
            }));
        }
        self.diff_state.current_file_idx = file_idx;

        if file_reviewed {
            self.set_message("Hunk marked reviewed \u{00b7} file reviewed");
            // Land where `r` lands: the next file still queued when reviewed
            // files are hidden, the file's own header otherwise, since its
            // hunks are gone from a collapsed file.
            if !self.file_idx_passes_filter(file_idx) {
                self.advance_past_hidden_file(file_idx);
                return;
            }
            if let Some(tree_idx) = self.file_idx_to_tree_idx(file_idx) {
                self.file_list_state.select(tree_idx);
            }
            self.diff_state.cursor_line = self.calculate_file_scroll_offset(file_idx);
            self.ensure_cursor_visible();
            return;
        }

        if let Some(tree_idx) = self.file_idx_to_tree_idx(file_idx) {
            self.file_list_state.select(tree_idx);
        }
        if let Some(header_line) = self.hunk_header_line(file_idx, hunk_idx) {
            self.diff_state.cursor_line = header_line;
        }
        self.ensure_cursor_visible();

        if reviewed {
            self.set_message("Hunk marked reviewed");
        } else {
            self.set_message("Hunk marked unreviewed");
        }
    }

    /// Files in the review population: everything surviving the `i`/`e`
    /// patterns, whether or not it is currently reviewed.
    ///
    /// Deliberately *not* scoped by the reviewed-files toggle. This is the
    /// denominator of the tree title's `reviewed/total` fraction, which has to
    /// keep reporting progress while reviewed rows are hidden.
    pub fn file_count(&self) -> usize {
        if !self.file_filter_active() {
            return self.diff_files.len();
        }
        self.diff_files
            .iter()
            .filter(|file| self.file_matches_patterns(file))
            .count()
    }

    /// Total files in the diff, ignoring filters. Used to report how much a
    /// filter is hiding.
    pub fn unfiltered_file_count(&self) -> usize {
        self.diff_files.len()
    }

    /// Reviewed files within the population `file_count()` reports, so the two
    /// always form a coherent fraction.
    pub fn reviewed_count(&self) -> usize {
        // Counting the whole session would include files outside `diff_files`
        // (e.g. a narrowed commit selection), so count only reviewed files
        // that survive the patterns. Hiding them does not remove them from
        // the count.
        self.diff_files
            .iter()
            .filter(|file| self.file_matches_patterns(file) && self.is_file_reviewed(file))
            .count()
    }

    /// Returns `(total_files, total_additions, total_deletions)` across the
    /// files currently shown (filters applied).
    pub fn diff_stat(&self) -> (usize, usize, usize) {
        let mut additions = 0;
        let mut deletions = 0;
        let mut files = 0;
        for file in &self.diff_files {
            if !self.file_passes_filter(file) {
                continue;
            }
            files += 1;
            let (a, d) = file.stat();
            additions += a;
            deletions += d;
        }
        (files, additions, deletions)
    }

    /// Returns true when the cursor is in the review comments area above all files.
    ///
    /// Minimal mode opens on the first file via [`Self::apply_minimal_ui_start`],
    /// so this is false at startup even when review-level rows still sit above it.
    pub fn is_cursor_in_overview(&self) -> bool {
        self.diff_state.cursor_line < self.review_comments_render_height()
    }

    /// Drop the diff panel's outer border and title.
    ///
    /// A sole diff pane already does this. Minimal mode does it even when the
    /// file list or commit selector is open, so those panes keep their own chrome.
    pub(crate) fn hide_diff_frame(&self) -> bool {
        self.minimal_ui || self.is_diff_sole_pane()
    }

    /// Whether the bottom status row should draw its contents.
    ///
    /// The row itself is always reserved, so the diff never shifts when a
    /// message comes or goes. Minimal mode leaves it blank while review
    /// input is idle. Commands, search, comment entry, confirmation, help,
    /// and every other non-review mode still draw it, as do in-flight forge
    /// work, a dirty session, and transient messages.
    pub(crate) fn shows_status_bar(&self) -> bool {
        if !self.minimal_ui {
            return true;
        }
        if self.message.is_some()
            || self.dirty
            || self.pending_count.is_some()
            || self.forge_review_threads_loading
            || self.pr_submit_state.is_some()
            || self.pr_reload_state.is_some()
            || self.pr_range_reload_state.is_some()
            || self.file_tree_prompt_editing()
        {
            return true;
        }
        !matches!(self.input_mode, InputMode::Normal)
    }

    /// Open on the first file instead of the overview landing.
    ///
    /// Review-level and inline comment rows stay in the document. The cursor
    /// and scroll begin at the first file so an empty landing is not what
    /// the review opens on.
    ///
    /// Before a render has measured the diff viewport, row heights such as a
    /// wrapped PR description are not yet known, so the landing is deferred
    /// to [`Self::apply_pending_minimal_ui_start`].
    pub fn apply_minimal_ui_start(&mut self) {
        self.pending_minimal_ui_start = false;
        if !self.minimal_ui || self.diff_files.is_empty() {
            return;
        }
        if self.diff_state.viewport_width == 0 {
            self.pending_minimal_ui_start = true;
            return;
        }
        let Some(file_idx) = self
            .diff_files
            .iter()
            .position(|file| self.file_passes_filter(file))
        else {
            return;
        };
        let start = self.calculate_file_scroll_offset(file_idx);
        self.diff_state.current_file_idx = file_idx;
        self.diff_state.cursor_line = start;
        self.diff_state.scroll_offset = start;
    }

    /// Land a deferred minimal-mode start once a render has measured the
    /// diff viewport. Returns true when it moved the cursor.
    pub fn apply_pending_minimal_ui_start(&mut self) -> bool {
        if !self.pending_minimal_ui_start || self.diff_state.viewport_width == 0 {
            return false;
        }
        self.apply_minimal_ui_start();
        true
    }

    /// Switch minimal mode mid-review (`:set minimal` / `:set nominimal` /
    /// `:set minimal!`). Only the chrome changes; the cursor stays put.
    pub fn set_minimal_ui(&mut self, enabled: bool) {
        self.minimal_ui = enabled;
        if !enabled {
            self.pending_minimal_ui_start = false;
        }
    }

    pub fn toggle_minimal_ui(&mut self) {
        self.set_minimal_ui(!self.minimal_ui);
    }
}

/// Identifies the hunks a cached set of review keys was computed from: the
/// diff's content hash with the address and shape of every hunk. A diff that
/// is reloaded or rebuilt gets new vectors, so it never reuses stale keys;
/// `content_hash` alone would not do, as some diffs leave it at zero.
fn hunk_keys_fingerprint(file: &DiffFile) -> u64 {
    let mut hasher = crate::hash::Fnv1aHasher::new();
    hasher.write(&file.content_hash.to_le_bytes());
    hasher.write(&(file.hunks.as_ptr() as usize).to_le_bytes());
    hasher.write(&file.hunks.len().to_le_bytes());
    for hunk in &file.hunks {
        hasher.write(&(hunk.lines.as_ptr() as usize).to_le_bytes());
        hasher.write(&hunk.lines.len().to_le_bytes());
        for bound in [
            hunk.old_start,
            hunk.old_count,
            hunk.new_start,
            hunk.new_count,
        ] {
            hasher.write(&bound.to_le_bytes());
        }
    }
    hasher.finish()
}
