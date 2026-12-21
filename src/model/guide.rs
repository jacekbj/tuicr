//! A review guide: an agent's reading order for the hunks of a review.
//!
//! An agent writes it with `tuicr review guide set`. It is an overview plus
//! an ordered list of stops; each stop names hunks by the ids
//! `tuicr review hunks` prints (`<path>@<hunk key>`). tuicr only stores it,
//! labels the hunks and walks them in this order: it never reorders the diff.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One hunk a stop names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GuideHunk {
    pub path: PathBuf,
    pub key: String,
}

impl GuideHunk {
    /// Split a hunk id, `<path>@<hunk key>`, on its last `@`: a path may hold
    /// `@`, a hunk key never does. Both parts must be non-empty.
    pub fn parse(id: &str) -> Option<GuideHunk> {
        match id.rsplit_once('@') {
            Some((path, key)) if !path.is_empty() && !key.is_empty() => Some(GuideHunk {
                path: PathBuf::from(path),
                key: key.to_string(),
            }),
            _ => None,
        }
    }

    /// The id this hunk was parsed from: `<path>@<hunk key>`.
    pub fn id(&self) -> String {
        format!("{}@{}", self.path.to_string_lossy(), self.key)
    }
}

/// One stop of a guide: a titled group of hunks to read together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideStop {
    pub title: String,
    pub note: String,
    pub hunks: Vec<GuideHunk>,
}

/// A guide as stored in the session. Its fields are private so the index
/// always matches the stops.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ReviewGuideRecord", into = "ReviewGuideRecord")]
pub struct ReviewGuide {
    by: String,
    overview: String,
    stops: Vec<GuideStop>,
    /// Path, then hunk key, to (stop index, position in the stop). Built
    /// once: the TUI asks for every hunk header on every frame.
    index: HashMap<PathBuf, HashMap<String, (usize, usize)>>,
}

impl PartialEq for ReviewGuide {
    fn eq(&self, other: &Self) -> bool {
        self.by == other.by && self.overview == other.overview && self.stops == other.stops
    }
}

impl Eq for ReviewGuide {}

impl ReviewGuide {
    /// Longest overview, in characters.
    pub const MAX_OVERVIEW_CHARS: usize = 2000;
    /// Most stops in one guide.
    pub const MAX_STOPS: usize = 50;
    /// Longest stop title, in characters: it is a label on the hunk header.
    pub const MAX_TITLE_CHARS: usize = 80;
    /// Longest stop note, in characters.
    pub const MAX_NOTE_CHARS: usize = 1000;

    /// Build a guide, trimming its texts. Refuses, naming the offender, an
    /// empty `by`, texts over the limits, a guide without stops or with too
    /// many, an empty or multi-line title, a stop without hunks, and a hunk
    /// named twice.
    pub fn new(by: &str, overview: &str, stops: Vec<GuideStop>) -> Result<Self, String> {
        let by = by.trim();
        if by.is_empty() {
            return Err("the guide's author cannot be empty".into());
        }
        let overview = overview.trim();
        let chars = overview.chars().count();
        if chars > Self::MAX_OVERVIEW_CHARS {
            return Err(format!(
                "the overview is {chars} characters (at most {})",
                Self::MAX_OVERVIEW_CHARS
            ));
        }
        if stops.is_empty() {
            return Err("a guide needs at least one stop".into());
        }
        if stops.len() > Self::MAX_STOPS {
            return Err(format!(
                "the guide has {} stops (at most {})",
                stops.len(),
                Self::MAX_STOPS
            ));
        }
        let mut seen: HashMap<GuideHunk, usize> = HashMap::new();
        let mut trimmed = Vec::with_capacity(stops.len());
        for (i, stop) in stops.into_iter().enumerate() {
            let number = i + 1;
            let title = stop.title.trim();
            if title.is_empty() {
                return Err(format!("stop {number} has no title"));
            }
            if title.contains(['\n', '\r']) {
                return Err(format!("stop {number}'s title has a line break"));
            }
            let chars = title.chars().count();
            if chars > Self::MAX_TITLE_CHARS {
                return Err(format!(
                    "stop {number}'s title is {chars} characters (at most {})",
                    Self::MAX_TITLE_CHARS
                ));
            }
            let note = stop.note.trim();
            let chars = note.chars().count();
            if chars > Self::MAX_NOTE_CHARS {
                return Err(format!(
                    "stop {number}'s note is {chars} characters (at most {})",
                    Self::MAX_NOTE_CHARS
                ));
            }
            if stop.hunks.is_empty() {
                return Err(format!("stop {number} names no hunks"));
            }
            for hunk in &stop.hunks {
                if let Some(first) = seen.insert(hunk.clone(), number) {
                    return Err(if first == number {
                        format!("hunk {} is twice in stop {number}", hunk.id())
                    } else {
                        format!("hunk {} is in stops {first} and {number}", hunk.id())
                    });
                }
            }
            trimmed.push(GuideStop {
                title: title.to_string(),
                note: note.to_string(),
                hunks: stop.hunks,
            });
        }
        Ok(Self::indexed(by.to_string(), overview.to_string(), trimmed))
    }

    /// Build the index. When a hunk repeats, its first occurrence wins.
    fn indexed(by: String, overview: String, stops: Vec<GuideStop>) -> Self {
        let mut index: HashMap<PathBuf, HashMap<String, (usize, usize)>> = HashMap::new();
        for (stop_idx, stop) in stops.iter().enumerate() {
            for (pos, hunk) in stop.hunks.iter().enumerate() {
                index
                    .entry(hunk.path.clone())
                    .or_default()
                    .entry(hunk.key.clone())
                    .or_insert((stop_idx, pos));
            }
        }
        Self {
            by,
            overview,
            stops,
            index,
        }
    }

    /// Who wrote the guide, as `--username` gave it.
    pub fn by(&self) -> &str {
        &self.by
    }

    /// The overview; empty when there is none.
    pub fn overview(&self) -> &str {
        &self.overview
    }

    pub fn stops(&self) -> &[GuideStop] {
        &self.stops
    }

    /// How many hunks the stops name, together.
    pub fn hunk_count(&self) -> usize {
        self.stops.iter().map(|stop| stop.hunks.len()).sum()
    }

    /// Whether any stop names a hunk of this file.
    pub fn has_path(&self, path: &Path) -> bool {
        self.index.contains_key(path)
    }

    /// The stop index and the position in that stop of the hunk, both 0-based.
    pub fn locate(&self, path: &Path, key: &str) -> Option<(usize, usize)> {
        self.index.get(path)?.get(key).copied()
    }
}

/// On-disk shape of [`ReviewGuide`]: hunks as ids.
#[derive(Serialize, Deserialize)]
struct ReviewGuideRecord {
    by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    overview: String,
    #[serde(default)]
    stops: Vec<GuideStopRecord>,
}

#[derive(Serialize, Deserialize)]
struct GuideStopRecord {
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
    #[serde(default)]
    hunks: Vec<String>,
}

impl From<ReviewGuideRecord> for ReviewGuide {
    /// Lenient: an id that does not parse is dropped, so a hand-edited
    /// session still loads.
    fn from(record: ReviewGuideRecord) -> Self {
        let stops = record
            .stops
            .into_iter()
            .map(|stop| GuideStop {
                title: stop.title,
                note: stop.note,
                hunks: stop
                    .hunks
                    .iter()
                    .filter_map(|id| GuideHunk::parse(id))
                    .collect(),
            })
            .collect();
        Self::indexed(record.by, record.overview, stops)
    }
}

impl From<ReviewGuide> for ReviewGuideRecord {
    fn from(guide: ReviewGuide) -> Self {
        Self {
            by: guide.by,
            overview: guide.overview,
            stops: guide
                .stops
                .into_iter()
                .map(|stop| GuideStopRecord {
                    hunks: stop.hunks.iter().map(GuideHunk::id).collect(),
                    title: stop.title,
                    note: stop.note,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ReviewSession, SessionDiffSource};

    fn hunk(id: &str) -> GuideHunk {
        GuideHunk::parse(id).expect("valid id")
    }

    fn stop(title: &str, ids: &[&str]) -> GuideStop {
        GuideStop {
            title: title.to_string(),
            note: String::new(),
            hunks: ids.iter().map(|id| hunk(id)).collect(),
        }
    }

    fn guide() -> ReviewGuide {
        ReviewGuide::new(
            "Claude",
            "  An overview.  ",
            vec![
                stop("Schema", &["src/db.rs@k1", "src/db.rs@k2"]),
                stop("Logic", &["src/main.rs@k3"]),
            ],
        )
        .expect("valid guide")
    }

    fn refusal(by: &str, overview: &str, stops: Vec<GuideStop>) -> String {
        ReviewGuide::new(by, overview, stops).expect_err("should be refused")
    }

    #[test]
    fn should_parse_hunk_id_on_last_at() {
        let parsed = hunk("a@b/c.rs@key");
        assert_eq!(parsed.path, PathBuf::from("a@b/c.rs"));
        assert_eq!(parsed.key, "key");
        assert_eq!(parsed.id(), "a@b/c.rs@key");
        assert!(GuideHunk::parse("no-at").is_none());
        assert!(GuideHunk::parse("@key").is_none());
        assert!(GuideHunk::parse("path@").is_none());
    }

    #[test]
    fn should_trim_texts() {
        let guide = guide();
        assert_eq!(guide.by(), "Claude");
        assert_eq!(guide.overview(), "An overview.");
        assert_eq!(guide.hunk_count(), 3);
    }

    #[test]
    fn should_refuse_empty_author() {
        let err = refusal("  ", "", vec![stop("A", &["a@k"])]);
        assert!(err.contains("author"), "{err}");
    }

    #[test]
    fn should_refuse_long_overview() {
        let overview = "é".repeat(ReviewGuide::MAX_OVERVIEW_CHARS + 1);
        let err = refusal("Claude", &overview, vec![stop("A", &["a@k"])]);
        assert!(err.contains("overview is 2001 characters"), "{err}");
        // characters, not bytes
        let overview = "é".repeat(ReviewGuide::MAX_OVERVIEW_CHARS);
        assert!(ReviewGuide::new("Claude", &overview, vec![stop("A", &["a@k"])]).is_ok());
    }

    #[test]
    fn should_refuse_no_stops() {
        let err = refusal("Claude", "", vec![]);
        assert!(err.contains("at least one stop"), "{err}");
    }

    #[test]
    fn should_refuse_too_many_stops() {
        let ids: Vec<String> = (0..=ReviewGuide::MAX_STOPS)
            .map(|i| format!("a@k{i}"))
            .collect();
        let stops = ids.iter().map(|id| stop("S", &[id])).collect();
        let err = refusal("Claude", "", stops);
        assert!(err.contains("51 stops"), "{err}");
    }

    #[test]
    fn should_refuse_empty_title() {
        let err = refusal("Claude", "", vec![stop("A", &["a@k"]), stop(" ", &["b@k"])]);
        assert!(err.contains("stop 2 has no title"), "{err}");
    }

    #[test]
    fn should_refuse_long_title() {
        let title = "x".repeat(ReviewGuide::MAX_TITLE_CHARS + 1);
        let err = refusal("Claude", "", vec![stop(&title, &["a@k"])]);
        assert!(err.contains("stop 1's title is 81 characters"), "{err}");
    }

    #[test]
    fn should_refuse_multi_line_title() {
        let err = refusal("Claude", "", vec![stop("A\nB", &["a@k"])]);
        assert!(err.contains("line break"), "{err}");
    }

    #[test]
    fn should_refuse_long_note() {
        let mut long = stop("A", &["a@k"]);
        long.note = "x".repeat(ReviewGuide::MAX_NOTE_CHARS + 1);
        let err = refusal("Claude", "", vec![long]);
        assert!(err.contains("stop 1's note is 1001 characters"), "{err}");
    }

    #[test]
    fn should_refuse_stop_without_hunks() {
        let err = refusal("Claude", "", vec![stop("A", &[])]);
        assert!(err.contains("stop 1 names no hunks"), "{err}");
    }

    #[test]
    fn should_refuse_hunk_in_two_stops() {
        let err = refusal(
            "Claude",
            "",
            vec![
                stop("A", &["a@k"]),
                stop("B", &["b@k"]),
                stop("C", &["c@k"]),
                stop("D", &["b@k"]),
            ],
        );
        assert_eq!(err, "hunk b@k is in stops 2 and 4");
    }

    #[test]
    fn should_refuse_hunk_twice_in_one_stop() {
        let err = refusal("Claude", "", vec![stop("A", &["a@k", "a@k"])]);
        assert!(err.contains("hunk a@k is twice in stop 1"), "{err}");
    }

    #[test]
    fn should_locate_each_hunk() {
        let guide = guide();
        assert_eq!(guide.locate(Path::new("src/db.rs"), "k1"), Some((0, 0)));
        assert_eq!(guide.locate(Path::new("src/db.rs"), "k2"), Some((0, 1)));
        assert_eq!(guide.locate(Path::new("src/main.rs"), "k3"), Some((1, 0)));
        assert_eq!(guide.locate(Path::new("src/main.rs"), "k1"), None);
        assert_eq!(guide.locate(Path::new("src/other.rs"), "k1"), None);
        assert!(guide.has_path(Path::new("src/db.rs")));
        assert!(!guide.has_path(Path::new("src/other.rs")));
    }

    fn session() -> ReviewSession {
        ReviewSession::new(
            PathBuf::from("/repo"),
            "abc123".to_string(),
            None,
            SessionDiffSource::WorkingTree,
        )
    }

    #[test]
    fn should_omit_guide_from_session_json_when_none() {
        let json = serde_json::to_string(&session()).unwrap();
        assert!(!json.contains("\"guide\""), "{json}");
    }

    #[test]
    fn should_round_trip_guide_in_session_json() {
        let mut session = session();
        session.guide = Some(guide());
        let json = serde_json::to_string(&session).unwrap();
        assert!(json.contains("\"src/db.rs@k1\""), "{json}");
        assert!(
            !json.contains("\"note\""),
            "an empty note is omitted: {json}"
        );
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.guide, session.guide);
        let guide = restored.guide.as_ref().unwrap();
        assert_eq!(guide.locate(Path::new("src/main.rs"), "k3"), Some((1, 0)));
        assert!(restored.has_reviewed_state());
    }

    #[test]
    fn should_load_session_saved_before_guide_existed() {
        let json = serde_json::to_string(&session()).unwrap();
        let restored: ReviewSession = serde_json::from_str(&json).unwrap();
        assert!(restored.guide.is_none());
    }

    #[test]
    fn should_drop_stored_id_without_at_on_load() {
        let json = r#"{"by":"Claude","stops":[{"title":"A","hunks":["bad","a.rs@k","a.rs@k"]}]}"#;
        let guide: ReviewGuide = serde_json::from_str(json).unwrap();
        assert_eq!(guide.stops()[0].hunks, vec![hunk("a.rs@k"), hunk("a.rs@k")]);
        assert_eq!(guide.locate(Path::new("a.rs"), "k"), Some((0, 0)));
    }
}
