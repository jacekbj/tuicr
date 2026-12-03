use super::*;

impl App {
    /// Apply `[generated]` and rebuild the annotations made with startup defaults
    /// when settings or detected files change.
    pub fn apply_generated_config(&mut self, config: &GeneratedConfig) {
        let previous = (self.collapse_generated, self.count_generated);
        self.collapse_generated = config.collapse();
        self.count_generated = config.count();
        let settings_changed = previous != (self.collapse_generated, self.count_generated);
        if self.detect_generated_files() || settings_changed {
            self.rebuild_annotations();
        }
    }

    /// Whether `.gitattributes` has to be consulted at all.
    ///
    /// Skip attribute lookup when neither setting needs generated-file metadata.
    fn generated_detection_enabled(&self) -> bool {
        self.collapse_generated || !self.count_generated
    }

    /// Resolve attributes in the checkout, or the forge's verified local clone in PR mode.
    fn generated_attributes_root(&self) -> Option<PathBuf> {
        if self.vcs_info.root_path.is_absolute() {
            return Some(self.vcs_info.root_path.clone());
        }
        self.forge_backend
            .as_deref()
            .and_then(|backend| backend.local_checkout_path())
    }

    /// Probe newly loaded paths once. Annotation rebuilds cover every diff assignment
    /// without repeating VCS work for unchanged file sets.
    pub(in crate::app) fn detect_generated_files(&mut self) -> bool {
        if !self.generated_detection_enabled() {
            return false;
        }
        let root = self.generated_attributes_root();
        let root_changed = self.generated_root != root;
        if root_changed {
            self.invalidate_generated_detection();
            self.generated_root = root.clone();
        }
        if self
            .diff_files
            .iter()
            .all(|file| self.generated_probed.contains(file.display_path()))
        {
            return root_changed;
        }
        let Some(root) = root else {
            return root_changed;
        };

        let unprobed: Vec<PathBuf> = self
            .diff_files
            .iter()
            .map(|file| file.display_path())
            .filter(|path| !self.generated_probed.contains(*path))
            .cloned()
            .collect();

        let detected = crate::profile::time("generated.detect", || {
            crate::generated::detect_generated(&root, &unprobed)
        });

        self.generated_probed.extend(unprobed);
        let changed = root_changed || !detected.is_empty();
        self.generated_files.extend(detected);
        changed
    }

    /// Forget which paths were probed so the next detection re-reads
    /// `.gitattributes`. Called on explicit reload, so editing the attributes
    /// file takes effect without restarting tuicr.
    pub(in crate::app) fn invalidate_generated_detection(&mut self) {
        self.generated_probed.clear();
        self.generated_files.clear();
    }

    /// Gate cached detection on current settings. Retain the cache while disabled
    /// so re-enabling needs no VCS lookup.
    #[inline]
    pub fn is_generated_file(&self, path: &Path) -> bool {
        self.generated_detection_enabled() && self.generated_files.contains(path)
    }

    /// Number of diff files surfaced as code-generated.
    pub fn generated_file_count(&self) -> usize {
        if !self.generated_detection_enabled() {
            return 0;
        }
        let filtered = self.file_filter_active();
        self.diff_files
            .iter()
            .filter(|file| {
                (!filtered || self.file_matches_patterns(file))
                    && self.generated_files.contains(file.display_path())
            })
            .count()
    }

    /// `(reviewed, total)` file counts for the review progress indicator.
    ///
    /// Generated files drop out of both halves when `[generated] count` is
    /// off — out of the numerator too, or marking one reviewed would push the
    /// count past its own total.
    pub fn review_progress(&self) -> (usize, usize) {
        if self.count_generated || self.generated_files.is_empty() {
            return (self.reviewed_count(), self.file_count());
        }
        let mut reviewed = 0;
        let mut total = 0;
        for file in self.progress_population() {
            total += 1;
            if self.session.is_file_reviewed(file.display_path()) {
                reviewed += 1;
            }
        }
        (reviewed, total)
    }

    /// Reviewed share of the hunks and changed lines, over the same files
    /// `review_progress` counts.
    ///
    /// A hunk counts as reviewed when its file is reviewed or the hunk itself
    /// is marked (`R`). Lines are the added and removed lines of those hunks;
    /// context lines are left out, as they are not under review.
    pub fn change_progress(&self) -> ChangeProgress {
        let mut progress = ChangeProgress::default();
        for file in self.progress_population() {
            let review = self.session.files.get(file.display_path());
            let file_reviewed = review.is_some_and(|review| review.reviewed);
            // Hunk keys hash every hunk, so compute them only for files that
            // have marked hunks and are not reviewed as a whole.
            let marked_keys = review
                .filter(|review| !file_reviewed && !review.reviewed_hunks.is_empty())
                .map(|_| file.hunk_review_keys());
            for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
                let changed = hunk
                    .lines
                    .iter()
                    .filter(|line| line.origin != LineOrigin::Context)
                    .count();
                let hunk_reviewed = file_reviewed
                    || marked_keys.as_ref().is_some_and(|keys| {
                        review.is_some_and(|review| review.reviewed_hunks.contains(&keys[hunk_idx]))
                    });
                progress.hunks_total += 1;
                progress.lines_total += changed;
                if hunk_reviewed {
                    progress.hunks_reviewed += 1;
                    progress.lines_reviewed += changed;
                }
            }
        }
        progress
    }

    /// Files the progress indicator counts: those surviving the `i`/`e`
    /// patterns, so the fraction stays coherent while a filter is active,
    /// minus generated files when `[generated] count` is off.
    fn progress_population(&self) -> impl Iterator<Item = &DiffFile> {
        let filtered = self.file_filter_active();
        let skip_generated = !self.count_generated;
        self.diff_files.iter().filter(move |file| {
            !(skip_generated && self.generated_files.contains(file.display_path()))
                && (!filtered || self.file_matches_patterns(file))
        })
    }

    /// Set the runtime collapse toggle, running detection if it was skipped
    /// while both features were off.
    pub fn set_collapse_generated(&mut self, collapse: bool) {
        self.collapse_generated = collapse;
        self.detect_generated_files();
        self.rebuild_annotations();

        self.diff_state.cursor_line = self.diff_state.cursor_line.min(self.max_cursor_line());
        let max_scroll = self
            .total_lines()
            .saturating_sub(self.diff_state.effective_visible_lines());
        self.diff_state.scroll_offset = self.diff_state.scroll_offset.min(max_scroll);
        self.ensure_cursor_visible();
        self.update_current_file_from_cursor();

        let count = self.generated_file_count();
        if !collapse {
            self.set_message("Showing generated files");
        } else if count == 0 {
            self.set_warning("No files marked generated in .gitattributes");
        } else {
            self.set_message(format!("Collapsing {count} generated file(s)"));
        }
    }

    pub fn toggle_collapse_generated(&mut self) {
        self.set_collapse_generated(!self.collapse_generated);
    }
}

/// Reviewed and total hunks and changed lines, from `App::change_progress`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ChangeProgress {
    pub hunks_reviewed: usize,
    pub hunks_total: usize,
    pub lines_reviewed: usize,
    pub lines_total: usize,
}

impl ChangeProgress {
    /// Whole percent of hunks reviewed, rounded down so 100% means done.
    /// `None` when there are no hunks (only binary files, say).
    pub fn hunk_percent(&self) -> Option<usize> {
        floor_percent(self.hunks_reviewed, self.hunks_total)
    }

    /// Whole percent of changed lines reviewed, rounded down.
    pub fn line_percent(&self) -> Option<usize> {
        floor_percent(self.lines_reviewed, self.lines_total)
    }
}

fn floor_percent(part: usize, whole: usize) -> Option<usize> {
    (whole > 0).then(|| part * 100 / whole)
}
