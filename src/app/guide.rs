//! The review guide (`tuicr review guide set`): the label on each guide
//! hunk's header, `t` / `T` walking the unreviewed guide hunks in the guide's
//! order, the `:guide` popup, and the message when a guide arrives.
//!
//! The guide never reorders the diff. Its position under the cursor is read
//! from the hunk the cursor is on, so `t` keeps no state of its own.

use super::agent_marks::truncate_chars;
use super::*;
use crate::model::ReviewGuide;

/// Longest stop title drawn after a hunk header, in characters.
const LABEL_TITLE_MAX_CHARS: usize = 40;

/// One hunk of the guide, flattened in reading order.
struct GuideEntry {
    stop: usize,
    path: PathBuf,
    key: String,
}

fn stops_phrase(count: usize) -> String {
    if count == 1 {
        "1 stop".to_string()
    } else {
        format!("{count} stops")
    }
}

impl App {
    // ---- label ---------------------------------------------------------

    /// The stop index and the position in that stop, both 0-based, of a hunk
    /// of the loaded diff.
    pub fn guide_hit_at(&self, file_idx: usize, hunk_idx: usize) -> Option<(usize, usize)> {
        let guide = self.session.guide.as_ref()?;
        let file = self.diff_files.get(file_idx)?;
        let path = file.display_path();
        // Files the guide does not name skip the key hashing.
        if !guide.has_path(path) {
            return None;
        }
        let keys = self.hunk_review_keys_of(file);
        guide.locate(path, keys.get(hunk_idx)?)
    }

    /// ` · 2/6 Round state machine`, drawn dimmed after the header of a hunk
    /// the guide names. Long titles are cut.
    pub fn guide_hunk_label(&self, file_idx: usize, hunk_idx: usize) -> Option<String> {
        let (stop, _) = self.guide_hit_at(file_idx, hunk_idx)?;
        let guide = self.session.guide.as_ref()?;
        Some(format!(
            " \u{00b7} {}/{} {}",
            stop + 1,
            guide.stops().len(),
            truncate_chars(&guide.stops()[stop].title, LABEL_TITLE_MAX_CHARS)
        ))
    }

    // ---- `t` / `T` -------------------------------------------------------

    /// `Stop 2/6 · Round state machine · hunk 1/3`.
    fn guide_stop_message(&self, stop: usize, pos: usize) -> Option<String> {
        let guide = self.session.guide.as_ref()?;
        let entry = guide.stops().get(stop)?;
        Some(format!(
            "Stop {}/{} \u{00b7} {} \u{00b7} hunk {}/{}",
            stop + 1,
            guide.stops().len(),
            entry.title,
            pos + 1,
            entry.hunks.len()
        ))
    }

    /// Whether a hunk of the loaded diff reads reviewed, by its file or itself.
    fn guide_hunk_reads_reviewed(&self, file_idx: usize, hunk_idx: usize) -> bool {
        self.is_file_idx_reviewed(file_idx) || self.is_hunk_reviewed(file_idx, hunk_idx)
    }

    /// `t`: the next unreviewed hunk in the guide's order, across files.
    pub fn next_guide_hunk(&mut self) {
        self.walk_guide(true);
    }

    /// `T`: the previous unreviewed hunk in the guide's order.
    pub fn prev_guide_hunk(&mut self) {
        self.walk_guide(false);
    }

    fn walk_guide(&mut self, forward: bool) {
        if self.session.guide.is_none() {
            self.set_message("No guide in this review");
            return;
        }
        self.disarm_cursor_walk();
        let Some(guide) = self.session.guide.as_ref() else {
            return;
        };
        let entries: Vec<GuideEntry> = guide
            .stops()
            .iter()
            .enumerate()
            .flat_map(|(stop, entry)| {
                entry.hunks.iter().map(move |hunk| GuideEntry {
                    stop,
                    path: hunk.path.clone(),
                    key: hunk.key.clone(),
                })
            })
            .collect();
        // The flattened index of the guide hunk under the cursor.
        let current = self
            .hunk_at_cursor()
            .and_then(|(file_idx, hunk_idx)| self.guide_hit_at(file_idx, hunk_idx))
            .map(|(stop, pos)| {
                guide.stops()[..stop]
                    .iter()
                    .map(|entry| entry.hunks.len())
                    .sum::<usize>()
                    + pos
            });
        let order: Vec<usize> = match (forward, current) {
            (true, Some(at)) => (at + 1..entries.len()).collect(),
            (true, None) => (0..entries.len()).collect(),
            (false, Some(at)) => (0..at).rev().collect(),
            (false, None) => (0..entries.len()).rev().collect(),
        };
        for idx in order {
            let entry = &entries[idx];
            let Some((file_idx, hunk_idx)) = self.locate_hunk(&entry.path, &entry.key) else {
                continue;
            };
            if self.guide_hunk_reads_reviewed(file_idx, hunk_idx) {
                continue;
            }
            if !self.jump_to_hunk_revealing(file_idx, hunk_idx) {
                continue;
            }
            let pos = idx
                - entries
                    .iter()
                    .position(|other| other.stop == entry.stop)
                    .unwrap_or(idx);
            if let Some(message) = self.guide_stop_message(entry.stop, pos) {
                self.set_message(message);
            }
            return;
        }
        self.set_message(if forward {
            "No unreviewed guide hunks after this one"
        } else {
            "No unreviewed guide hunks before this one"
        });
    }

    // ---- `:guide` popup --------------------------------------------------

    /// Rows of the popup: one per stop, in the guide's order, then one for the
    /// hunks of the loaded diff that no stop names, when there are any.
    pub fn build_guide_rows(&self) -> Vec<GuideRow> {
        let Some(guide) = self.session.guide.as_ref() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for (index, stop) in guide.stops().iter().enumerate() {
            let mut in_view = 0;
            let mut reviewed = 0;
            let mut first_in_view = None;
            let mut first_unreviewed = None;
            for hunk in &stop.hunks {
                let Some((file_idx, hunk_idx)) = self.locate_hunk(&hunk.path, &hunk.key) else {
                    continue;
                };
                in_view += 1;
                let target = (hunk.path.clone(), hunk.key.clone());
                if self.guide_hunk_reads_reviewed(file_idx, hunk_idx) {
                    reviewed += 1;
                } else if first_unreviewed.is_none() {
                    first_unreviewed = Some(target.clone());
                }
                first_in_view.get_or_insert(target);
            }
            rows.push(GuideRow::Stop {
                index,
                title: stop.title.clone(),
                note: stop.note.clone(),
                hunks: stop.hunks.len(),
                in_view,
                reviewed,
                target: first_unreviewed.or(first_in_view),
            });
        }

        let mut hunks = 0;
        let mut reviewed = 0;
        let mut first = None;
        let mut first_unreviewed = None;
        for (file_idx, file) in self.diff_files.iter().enumerate() {
            if file.is_commit_message {
                continue;
            }
            for hunk_idx in 0..file.hunks.len() {
                if self.guide_hit_at(file_idx, hunk_idx).is_some() {
                    continue;
                }
                hunks += 1;
                let target = || {
                    let key = self.hunk_review_keys_of(file).get(hunk_idx).cloned();
                    key.map(|key| (file.display_path().clone(), key))
                };
                if self.guide_hunk_reads_reviewed(file_idx, hunk_idx) {
                    reviewed += 1;
                } else if first_unreviewed.is_none() {
                    first_unreviewed = target();
                }
                if first.is_none() {
                    first = target();
                }
            }
        }
        if hunks > 0 {
            rows.push(GuideRow::Rest {
                hunks,
                reviewed,
                target: first_unreviewed.or(first),
            });
        }
        rows
    }

    /// `:guide`: open the popup on the stop under the cursor, else the first
    /// stop with hunks still to review, else the first row.
    pub fn enter_guide_mode(&mut self) {
        if self.session.guide.is_none() {
            self.set_message("No guide in this review");
            return;
        }
        let rows = self.build_guide_rows();
        let at_cursor = self
            .hunk_at_cursor()
            .and_then(|(file_idx, hunk_idx)| self.guide_hit_at(file_idx, hunk_idx))
            .map(|(stop, _)| stop);
        let selected = at_cursor
            .or_else(|| {
                rows.iter().position(|row| {
                    matches!(row, GuideRow::Stop { in_view, reviewed, .. } if reviewed < in_view)
                })
            })
            .unwrap_or(0);
        self.guide.rows = rows;
        self.guide.list_state = ratatui::widgets::ListState::default();
        self.guide.select(selected);
        self.input_mode = InputMode::Guide;
    }

    pub fn exit_guide_mode(&mut self) {
        self.input_mode = InputMode::Normal;
        self.guide = GuideState::default();
    }

    /// Move the highlighted row. Clamps rather than wraps.
    pub fn move_guide_selection(&mut self, delta: isize) {
        let len = self.guide.rows.len();
        if len == 0 {
            return;
        }
        let next = (self.guide.selected() as isize + delta).clamp(0, len as isize - 1);
        self.guide.select(next as usize);
    }

    /// `Enter`: jump to the selected row's target and close the popup.
    pub fn confirm_guide(&mut self) {
        let (target, rest_hunks) = match self.guide.rows.get(self.guide.selected()) {
            Some(GuideRow::Stop { target, .. }) => (target.clone(), None),
            Some(GuideRow::Rest { target, hunks, .. }) => (target.clone(), Some(*hunks)),
            None => return,
        };
        let Some((file_idx, hunk_idx)) = target
            .as_ref()
            .and_then(|(path, key)| self.locate_hunk(path, key))
        else {
            self.set_warning("None of that stop's hunks are in this view");
            return;
        };
        if !self.jump_to_hunk_revealing(file_idx, hunk_idx) {
            return;
        }
        self.exit_guide_mode();
        let message = match rest_hunks {
            Some(hunks) => Some(format!(
                "Not in the guide \u{00b7} {hunks} {}",
                if hunks == 1 { "hunk" } else { "hunks" }
            )),
            None => self
                .guide_hit_at(file_idx, hunk_idx)
                .and_then(|(stop, pos)| self.guide_stop_message(stop, pos)),
        };
        if let Some(message) = message {
            self.set_message(message);
        }
    }

    // ---- a guide arriving from outside -----------------------------------

    /// After an external merge (whose call site rebuilt the rows, as the
    /// labels change the header widths): refresh the popup and say that the
    /// guide arrived, changed or went. `before` is the guide held ahead of
    /// the merge.
    pub(in crate::app) fn note_guide_change(&mut self, before: Option<&ReviewGuide>) {
        if self.session.guide.as_ref() == before {
            return;
        }
        if self.input_mode == InputMode::Guide {
            if self.session.guide.is_none() {
                self.exit_guide_mode();
            } else {
                self.guide.rows = self.build_guide_rows();
                let last = self.guide.rows.len().saturating_sub(1);
                let selected = self.guide.selected().min(last);
                self.guide.select(selected);
            }
        }
        let message = match self.session.guide.as_ref() {
            Some(guide) => format!(
                "{} wrote a guide: {} \u{00b7} :guide opens it",
                guide.by(),
                stops_phrase(guide.stops().len())
            ),
            None => "The guide was removed".to_string(),
        };
        self.set_message(message);
    }
}
