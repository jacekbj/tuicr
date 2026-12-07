//! The `Pinned` section at the top of the `?` help panel (`help_pinned`).
//!
//! A pin names a help row by its key. The row is copied, not moved: the
//! original stays in its own section, and the copy reuses the original's
//! description spans so the two never drift apart. Matching runs against the
//! help as drawn ([`super::help_popup::help_lines`]), so the leader character
//! and the terminal-dependent wording are the ones the user sees.

use std::collections::HashSet;

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr;

use super::help_popup::leader_display;
use crate::config::HelpPin;

/// Title of the section the pinned rows open the help with.
pub(crate) const PINNED_HEADER: &str = "Pinned";

/// Width of the help's standard key column (key plus its trailing gap), so
/// pinned rows with short keys line up like the rest of the help.
const STANDARD_KEY_COLUMN: usize = 10;

/// What a pin draws: a copy of a help row, or a custom row from its `desc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PinTarget<'a> {
    Row(usize),
    Custom { key: &'a str, desc: &'a str },
}

/// A help row a pin can copy.
struct HelpRow<'a> {
    index: usize,
    key: &'a str,
    section: &'a str,
}

fn is_section_header(line: &Line) -> bool {
    line.spans.len() == 1
        && line.spans[0]
            .style
            .add_modifier
            .contains(Modifier::UNDERLINED)
}

/// The key of a help row: the trimmed text of a bold first span followed by
/// the description. Headers, blank lines and prose lines have none.
fn row_key<'a>(line: &'a Line) -> Option<&'a str> {
    let first = line.spans.first()?;
    let modifiers = first.style.add_modifier;
    if line.spans.len() < 2
        || !modifiers.contains(Modifier::BOLD)
        || modifiers.contains(Modifier::UNDERLINED)
    {
        return None;
    }
    Some(first.content.trim()).filter(|key| !key.is_empty())
}

fn help_rows<'a>(lines: &'a [Line]) -> Vec<HelpRow<'a>> {
    let mut section = "";
    let mut rows = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if is_section_header(line) {
            section = line.spans[0].content.trim();
        } else if let Some(key) = row_key(line) {
            rows.push(HelpRow {
                index,
                key,
                section,
            });
        }
    }
    rows
}

/// `<leader>` (any case) in a configured key stands for the leader as the
/// help draws it.
fn expand_leader(key: &str, leader: char) -> String {
    const TOKEN: &str = "<leader>";
    let mut expanded = String::with_capacity(key.len());
    let mut rest = key;
    // ASCII lowercasing keeps byte offsets, so positions found in the
    // lowered copy index `rest` directly.
    while let Some(pos) = rest.to_ascii_lowercase().find(TOKEN) {
        expanded.push_str(&rest[..pos]);
        expanded.push(leader);
        rest = &rest[pos + TOKEN.len()..];
    }
    expanded.push_str(rest);
    expanded
}

/// A whitespace leader written literally (`" v"` for `leader = " "`) stands
/// for the leader too, but the help draws it as `glyph`. The leader counts
/// only at the start of a `/`-separated key and right before a printable
/// character, so a stray run of spaces (`"  za"`) or a key with an inner
/// space (`":comments all"`) is left alone.
fn expand_whitespace_leader(key: &str, leader_key: char, glyph: char) -> String {
    key.split('/')
        .map(|part| {
            let mut chars = part.chars();
            let leads = chars.next() == Some(leader_key);
            match chars.next() {
                Some(next) if leads && !next.is_whitespace() => {
                    format!("{glyph}{}", &part[leader_key.len_utf8()..])
                }
                _ => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The key `pin` names, spelled as the help draws it: `<leader>` and a
/// literal leader become the drawn leader, then the ends are trimmed.
fn pin_key(pin: &HelpPin, leader_key: char) -> String {
    let leader = leader_display(leader_key);
    let mut key = expand_leader(&pin.key, leader);
    if leader != leader_key {
        key = expand_whitespace_leader(&key, leader_key, leader);
    }
    key.trim().to_string()
}

fn section_matches(header: &str, wanted: &str) -> bool {
    let header = header.to_lowercase();
    let wanted = wanted.trim().to_lowercase();
    header.starts_with(&wanted)
}

/// The section name a pinned copy is tagged with: the header without its
/// trailing parenthetical (`Commit Selector (multi-commit reviews)` gives
/// `Commit Selector`).
fn section_label(header: &str) -> &str {
    header
        .split_once(" (")
        .map_or(header, |(name, _)| name)
        .trim()
}

/// Index of the help row `pin` copies, if any. An exact, case-sensitive match
/// on the whole key wins anywhere in the help; failing that, the first row
/// one of whose `/`-separated keys matches. `section` limits both to rows
/// under a matching header. `leader_key` is the configured leader, not its
/// drawn form.
fn resolve_row(pin: &HelpPin, rows: &[HelpRow], leader_key: char) -> Option<usize> {
    let key = pin_key(pin, leader_key);
    let in_section = |row: &&HelpRow| {
        pin.section
            .as_deref()
            .is_none_or(|wanted| section_matches(row.section, wanted))
    };
    rows.iter()
        .filter(in_section)
        .find(|row| row.key == key)
        .or_else(|| {
            rows.iter()
                .filter(in_section)
                .find(|row| row.key.split('/').any(|part| part == key))
        })
        .map(|row| row.index)
}

fn resolve<'a>(pin: &'a HelpPin, rows: &[HelpRow], leader_key: char) -> Option<PinTarget<'a>> {
    match pin.desc.as_deref() {
        Some(desc) => Some(PinTarget::Custom {
            key: pin.key.trim(),
            desc,
        }),
        None => resolve_row(pin, rows, leader_key).map(PinTarget::Row),
    }
}

/// Pins that match no row of `help`, in config order. Custom rows always
/// apply. `leader_key` is the configured leader.
pub(crate) fn unmatched_pins<'a>(
    pins: &'a [HelpPin],
    help: &[Line],
    leader_key: char,
) -> Vec<&'a HelpPin> {
    let rows = help_rows(help);
    pins.iter()
        .filter(|pin| resolve(pin, &rows, leader_key).is_none())
        .collect()
}

fn target_key<'a>(target: PinTarget<'a>, help: &'a [Line]) -> &'a str {
    match target {
        PinTarget::Row(index) => row_key(&help[index]).unwrap_or_default(),
        PinTarget::Custom { key, .. } => key,
    }
}

/// The `Pinned` section to draw above `help`: the header, a blank line, one
/// row per pin in config order (unmatched pins skipped, a row pinned twice
/// drawn once), and a closing blank line. Empty when no pin applies, so the
/// help is then drawn exactly as without pins. `leader_key` is the
/// configured leader.
pub(crate) fn pinned_section(
    pins: &[HelpPin],
    help: &[Line<'static>],
    leader_key: char,
    source_style: Style,
) -> Vec<Line<'static>> {
    let rows = help_rows(help);
    let mut seen = HashSet::new();
    let targets: Vec<PinTarget> = pins
        .iter()
        .filter_map(|pin| resolve(pin, &rows, leader_key))
        .filter(|target| seen.insert(*target))
        .collect();
    if targets.is_empty() {
        return Vec::new();
    }

    let column = targets
        .iter()
        .map(|target| target_key(*target, help).width() + 1)
        .max()
        .unwrap_or(0)
        .max(STANDARD_KEY_COLUMN);

    let mut section = vec![
        Line::from(Span::styled(
            PINNED_HEADER,
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
    ];
    for target in &targets {
        let key = target_key(*target, help);
        let key_span = |style: Style| {
            let padding = column.saturating_sub(key.width());
            Span::styled(format!("  {key}{}", " ".repeat(padding)), style)
        };
        let line = match *target {
            PinTarget::Row(index) => {
                let original = &help[index];
                let mut spans = vec![key_span(original.spans[0].style)];
                for (position, span) in original.spans.iter().skip(1).enumerate() {
                    // A key wider than the help's column pushes its
                    // description right with leading spaces; the pinned
                    // column already fits it.
                    if position == 0 {
                        let content = span.content.trim_start().to_string();
                        spans.push(Span::styled(content, span.style));
                    } else {
                        spans.push(span.clone());
                    }
                }
                let source = rows
                    .iter()
                    .find(|row| row.index == index)
                    .map_or("", |row| section_label(row.section));
                if !source.is_empty() {
                    spans.push(Span::styled(format!("  · {source}"), source_style));
                }
                Line {
                    spans,
                    style: original.style,
                    alignment: original.alignment,
                }
            }
            PinTarget::Custom { desc, .. } => Line::from(vec![
                key_span(Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(desc.to_string()),
            ]),
        };
        section.push(line);
    }
    section.push(Line::from(""));
    section
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(text: &str) -> Line<'static> {
        Line::from(Span::styled(
            text.to_string(),
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        ))
    }

    fn row(key: &str, desc: &str) -> Line<'static> {
        Line::from(vec![
            Span::styled(
                format!("  {key:<10}"),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(desc.to_string()),
        ])
    }

    /// A small help shaped like the real one: two sections sharing keys,
    /// slash-joined keys, case-differing keys and leader rows.
    fn sample_help() -> Vec<Line<'static>> {
        vec![
            header("Navigation"),
            Line::from(""),
            row("j/k", "Scroll down/up"),
            row("Ctrl-e/y", "Scroll view down/up"),
            row("za/zo/zc", "Toggle / unfold / fold"),
            row("zR/zM", "Unfold / fold all"),
            row("zr", "Lowercase zr"),
            row(";h/;l", "Move focus left/right"),
            row(";v", "Leader v"),
            row("Space", "Navigation space"),
            Line::from(""),
            header("File Tree (left panel)"),
            Line::from(""),
            Line::from(Span::raw("  A prose line, not a row.")),
            row("Space", "Tree space"),
            row("y", "Copy"),
            Line::from(""),
            header("Commands"),
            Line::from(""),
            row(":summary", "Open the summary"),
        ]
    }

    fn text(line: &Line) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn pin_in(key: &str, section: &str) -> HelpPin {
        HelpPin {
            key: key.to_string(),
            section: Some(section.to_string()),
            desc: None,
        }
    }

    fn pinned_texts(pins: &[HelpPin]) -> Vec<String> {
        pinned_section(pins, &sample_help(), ';', Style::default())
            .iter()
            .map(text)
            .collect()
    }

    fn resolved_text(pin: HelpPin) -> Option<String> {
        let help = sample_help();
        let rows = help_rows(&help);
        resolve_row(&pin, &rows, ';').map(|index| text(&help[index]).trim().to_string())
    }

    #[test]
    fn should_match_the_whole_key_exactly() {
        // given a pin naming a whole key
        let pin = HelpPin::key("zR/zM");
        // when it is resolved
        let found = resolved_text(pin);
        // then the row with that key is found
        assert_eq!(found.as_deref(), Some("zR/zM     Unfold / fold all"));
    }

    #[test]
    fn should_match_one_slash_separated_component() {
        // given pins naming one key of a slash-joined row
        // when they are resolved
        let za = resolved_text(HelpPin::key("za"));
        let zm = resolved_text(HelpPin::key("zM"));
        // then the joined rows are found
        assert_eq!(za.as_deref(), Some("za/zo/zc  Toggle / unfold / fold"));
        assert_eq!(zm.as_deref(), Some("zR/zM     Unfold / fold all"));
    }

    #[test]
    fn should_match_case_sensitively() {
        // given pins differing only in case
        // when they are resolved
        let lower = resolved_text(HelpPin::key("zr"));
        let upper = resolved_text(HelpPin::key("zR"));
        let none = resolved_text(HelpPin::key("ZA"));
        // then each finds only its own row
        assert_eq!(lower.as_deref(), Some("zr        Lowercase zr"));
        assert_eq!(upper.as_deref(), Some("zR/zM     Unfold / fold all"));
        assert_eq!(none, None);
    }

    #[test]
    fn should_prefer_an_exact_match_anywhere_over_an_earlier_component_match() {
        // given "y", a component of the earlier "Ctrl-e/y" and the whole key
        // of a later row, and "k", only ever a component ("j/k")
        // when they are resolved
        let y = resolved_text(HelpPin::key("y"));
        let k = resolved_text(HelpPin::key("k"));
        // then the exact row wins, and a component falls back to the first
        assert_eq!(y.as_deref(), Some("y         Copy"));
        assert_eq!(k.as_deref(), Some("j/k       Scroll down/up"));
    }

    #[test]
    fn should_expand_the_leader_placeholder_and_accept_the_literal_leader() {
        // given pins written with <leader>, <Leader> and the literal leader
        // when they are resolved
        let placeholder = resolved_text(HelpPin::key("<leader>v"));
        let capitalized = resolved_text(HelpPin::key("<Leader>l"));
        let literal = resolved_text(HelpPin::key(";v"));
        // then all find the leader rows
        assert_eq!(placeholder.as_deref(), Some(";v        Leader v"));
        assert_eq!(
            capitalized.as_deref(),
            Some(";h/;l     Move focus left/right")
        );
        assert_eq!(literal, placeholder);
    }

    /// The sample help as drawn for a whitespace leader: leader rows show
    /// the glyph, and a plain `v` row and a key with an inner space exist.
    fn whitespace_leader_help() -> Vec<Line<'static>> {
        vec![
            header("Navigation"),
            Line::from(""),
            row("za/zo/zc", "Toggle / unfold / fold"),
            row("\u{2423}h/\u{2423}l", "Move focus left/right"),
            Line::from(""),
            header("Review Actions"),
            Line::from(""),
            row("v/V", "Enter visual mode"),
            row("\u{2423}v", "Leader v"),
            Line::from(""),
            header("Commands"),
            Line::from(""),
            row(":comments all", "Show all"),
        ]
    }

    fn resolved_with_leader(key: &str, leader_key: char) -> Option<String> {
        let help = whitespace_leader_help();
        let rows = help_rows(&help);
        resolve_row(&HelpPin::key(key), &rows, leader_key)
            .map(|index| text(&help[index]).trim().to_string())
    }

    #[test]
    fn should_read_a_literal_whitespace_leader_as_the_leader() {
        // given a space leader and pins written with a literal space or tab
        // when they are resolved
        let space = resolved_with_leader(" v", ' ');
        let tab = resolved_with_leader("\tv", '\t');
        let both = resolved_with_leader(" h/ l", ' ');
        let one = resolved_with_leader(" l", ' ');
        // then the leader rows are found, never the plain v/V row
        assert_eq!(space.as_deref(), Some("\u{2423}v        Leader v"));
        assert_eq!(tab, space);
        assert_eq!(
            both.as_deref(),
            Some("\u{2423}h/\u{2423}l     Move focus left/right")
        );
        assert_eq!(one, both);
    }

    #[test]
    fn should_not_fall_back_to_a_plain_key_for_a_literal_whitespace_leader() {
        // given a space leader and a literal leader key with no leader row
        // when it is resolved
        let found = resolved_with_leader(" V", ' ');
        // then nothing matches, rather than the plain v/V row
        assert_eq!(found, None);
    }

    #[test]
    fn should_leave_other_whitespace_alone_with_a_whitespace_leader() {
        // given a space leader, a padded key and a key with an inner space
        // when they are resolved
        let padded = resolved_with_leader("  za ", ' ');
        let inner = resolved_with_leader(":comments all", ' ');
        let other_leader = resolved_with_leader(" v", ';');
        // then they match as written, trimmed at the ends
        assert_eq!(padded.as_deref(), Some("za/zo/zc  Toggle / unfold / fold"));
        assert_eq!(inner.as_deref(), Some(":comments allShow all"));
        assert_eq!(other_leader.as_deref(), Some("v/V       Enter visual mode"));
    }

    #[test]
    fn should_pick_the_row_from_the_given_section() {
        // given the same key pinned with and without a section
        // when they are resolved
        let first = resolved_text(HelpPin::key("Space"));
        let in_tree = resolved_text(pin_in("Space", "file tree"));
        let full_header = resolved_text(pin_in("Space", "File Tree (left panel)"));
        // then without a section the first row wins, with one the section's row
        assert_eq!(first.as_deref(), Some("Space     Navigation space"));
        assert_eq!(in_tree.as_deref(), Some("Space     Tree space"));
        assert_eq!(full_header, in_tree);
    }

    #[test]
    fn should_not_match_a_key_outside_the_given_section() {
        // given a key pinned to a section that lacks it
        let pin = pin_in("j", "Commands");
        // when it is resolved
        let found = resolved_text(pin);
        // then nothing matches
        assert_eq!(found, None);
    }

    #[test]
    fn should_report_pins_that_match_no_row() {
        // given matching, unmatched and custom pins
        let pins = vec![
            HelpPin::key("za"),
            HelpPin::key("nope"),
            pin_in("Space", "Nowhere"),
            HelpPin {
                key: "gx".to_string(),
                section: None,
                desc: Some("my note".to_string()),
            },
        ];
        // when the unmatched ones are listed
        let unmatched = unmatched_pins(&pins, &sample_help(), ';');
        // then only the two that match nothing are
        assert_eq!(unmatched, vec![&pins[1], &pins[2]]);
    }

    #[test]
    fn should_draw_pins_in_config_order_with_an_aligned_key_column_and_source() {
        // given pins in a non-help order, including a custom row
        let pins = vec![
            HelpPin::key(":summary"),
            HelpPin::key("za"),
            HelpPin {
                key: "gx".to_string(),
                section: None,
                desc: Some("my note".to_string()),
            },
        ];
        // when the section is built
        let lines = pinned_texts(&pins);
        // then header, blank, rows in config order tagged with their source, blank
        assert_eq!(
            lines,
            vec![
                "Pinned".to_string(),
                String::new(),
                "  :summary  Open the summary  · Commands".to_string(),
                "  za/zo/zc  Toggle / unfold / fold  · Navigation".to_string(),
                "  gx        my note".to_string(),
                String::new(),
            ]
        );
    }

    #[test]
    fn should_widen_the_key_column_for_a_long_key_and_strip_overflow_gap() {
        // given a row whose key overflows the help's column
        let mut help = sample_help();
        help.push(Line::from(vec![
            Span::styled(
                "  :comments all",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show all"),
        ]));
        let pins = vec![HelpPin::key(":comments all"), HelpPin::key("y")];
        // when the section is built
        let lines: Vec<String> = pinned_section(&pins, &help, ';', Style::default())
            .iter()
            .map(text)
            .collect();
        // then both descriptions start in the same column
        assert_eq!(lines[2], "  :comments all Show all  · Commands");
        assert_eq!(lines[3], "  y             Copy  · File Tree");
    }

    #[test]
    fn should_draw_a_row_pinned_twice_once() {
        // given two entries resolving to the same row
        let pins = vec![HelpPin::key("za"), HelpPin::key("zc"), HelpPin::key("za")];
        // when the section is built
        let lines = pinned_texts(&pins);
        // then the row appears once
        assert_eq!(lines.len(), 2 + 1 + 1);
        assert_eq!(lines[2], "  za/zo/zc  Toggle / unfold / fold  · Navigation");
    }

    #[test]
    fn should_build_no_section_when_no_pin_applies() {
        // given only unmatched pins, or none
        // when the section is built
        let unmatched = pinned_texts(&[HelpPin::key("nope")]);
        let empty = pinned_texts(&[]);
        // then there is no section at all
        assert!(unmatched.is_empty());
        assert!(empty.is_empty());
    }

    #[test]
    fn should_keep_the_original_description_spans_and_tag_the_source_dimmed() {
        // given a pinned row and a source style
        let source_style = Style::default().add_modifier(Modifier::DIM);
        let help = sample_help();
        let original = help
            .iter()
            .find(|line| row_key(line) == Some("y"))
            .expect("y row");
        // when the section is built
        let lines = pinned_section(&[HelpPin::key("y")], &help, ';', source_style);
        // then the description span is the original and the tag uses the style
        let pinned = &lines[2];
        assert_eq!(pinned.spans[0].style, original.spans[0].style);
        assert_eq!(pinned.spans[1], original.spans[1]);
        assert_eq!(pinned.spans[2].content, "  · File Tree");
        assert_eq!(pinned.spans[2].style, source_style);
    }
}
