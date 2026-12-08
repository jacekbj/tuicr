//! OSC 8 terminal hyperlinks on rendered text.
//!
//! ratatui has no hyperlink type, and a span cannot carry the escape sequence
//! itself: `Buffer::set_stringn` drops every grapheme that holds a control
//! character. So a linked span carries a marker in its style instead:
//! [`link_style`] sets `underline_color` to a `Color::Rgb` that encodes the
//! URL's index in a process-wide registry. Nothing else in tuicr sets an
//! underline colour, and the style survives everything between building a
//! span and drawing it: wrapping, horizontal scroll, clipping by `Paragraph`,
//! and the cursor-line and selection overlays (they patch fg/bg only).
//!
//! After the whole frame is rendered, [`paint`] finds the marked cells, takes
//! the marker off, and wraps each cell's grapheme in a complete link:
//! `ESC ]8;id=tuicr-N;URL ESC \ <grapheme> ESC ]8;; ESC \`, with
//! `CellDiffOption::ForcedWidth` set to the grapheme's real width so the
//! buffer diff does not count the escape bytes as columns.
//!
//! One complete link per cell, rather than an open in the first cell and a
//! close in the last, because ratatui redraws only the cells that changed: a
//! partial redraw would print a link that never closes, or a hole in it.
//! Every cell of one URL shares the `id=`, so terminals (iTerm2, tmux,
//! Zellij) hover and underline it as one link, across wrapped rows too.
//!
//! Text measurement never sees any of this: span contents are unchanged, so
//! row counts and widths stay as they were. Unit tests that render through
//! `ui::render` see the plain symbols (and the marker colour); only
//! [`crate::ui::draw`], the production draw, calls [`paint`].

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::sync::{LazyLock, Mutex};

use ratatui::buffer::{Buffer, Cell, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use unicode_width::UnicodeWidthStr;

/// Markers are 24-bit RGB values, so at most this many distinct URLs get a
/// link in one session. A URL past the cap renders as plain text.
const MAX_LINKS: usize = 1 << 24;

#[derive(Default)]
struct Registry {
    urls: Vec<String>,
    index: HashMap<String, u32>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    // A panic while holding the lock leaves the registry consistent (it only
    // ever appends), so a poisoned lock is still safe to use.
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// `style` with a hyperlink to `url`, or `style` unchanged when `url` cannot
/// be linked (empty, or not `http(s)://`).
pub fn link_style(style: Style, url: &str) -> Style {
    match register(url) {
        Some(idx) => style.underline_color(marker_color(idx)),
        None => style,
    }
}

/// [`link_style`] for an optional URL.
pub fn maybe_link_style(style: Style, url: Option<&str>) -> Style {
    url.map_or(style, |url| link_style(style, url))
}

/// The registry index of `url`, adding it on first use.
fn register(url: &str) -> Option<u32> {
    let url = sanitize(url)?;
    let mut reg = registry();
    if let Some(&idx) = reg.index.get(&url) {
        return Some(idx);
    }
    if reg.urls.len() >= MAX_LINKS {
        return None;
    }
    let idx = reg.urls.len() as u32;
    reg.urls.push(url.clone());
    reg.index.insert(url, idx);
    Some(idx)
}

/// The URL as it goes into the escape sequence, or `None` when it is not a
/// web URL. Forge URLs are remote input: every byte outside printable ASCII
/// (spaces, non-ASCII project names, and above all ESC and BEL, which could
/// end the sequence early and inject others) is percent-encoded.
fn sanitize(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return None;
    }
    let mut out = String::with_capacity(url.len());
    for byte in url.bytes() {
        if (0x21..=0x7e).contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    Some(out)
}

fn marker_color(idx: u32) -> Color {
    let [_, r, g, b] = idx.to_be_bytes();
    Color::Rgb(r, g, b)
}

fn marker_index(color: Color, link_count: usize) -> Option<u32> {
    let Color::Rgb(r, g, b) = color else {
        return None;
    };
    let idx = u32::from_be_bytes([0, r, g, b]);
    ((idx as usize) < link_count).then_some(idx)
}

/// Takes the link marker off `cell`, returning its registry index.
fn take_marker(cell: &mut Cell, link_count: usize) -> Option<u32> {
    let idx = marker_index(cell.underline_color, link_count)?;
    cell.underline_color = Color::Reset;
    Some(idx)
}

/// Removes any link marker from `cell`. Per-cell overlays that stamp a glyph
/// over rendered text (box borders, carets) call it, because `set_char` and
/// `set_fg` keep the underline colour of the text they cover.
pub fn unlink(cell: &mut Cell) {
    cell.underline_color = Color::Reset;
}

/// Removes link markers from every cell in `area`. A renderer that draws over
/// its own earlier output in the same frame (the diff view, when its first
/// pass moved the scroll offset) calls this first, because `Cell::set_style`
/// leaves the underline colour of a cell whose new style has none.
pub fn clear_markers(buf: &mut Buffer, area: Rect) {
    let link_count = registry().urls.len();
    if link_count == 0 {
        return;
    }
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            take_marker(&mut buf[(x, y)], link_count);
        }
    }
}

/// Turns every marked cell of the finished frame into an OSC 8 link. Blank
/// cells at either end of a run of one link stay plain, so a badge span's
/// trailing space is not underlined.
pub fn paint(buf: &mut Buffer) {
    let urls: Vec<String> = {
        let reg = registry();
        if reg.urls.is_empty() {
            return;
        }
        reg.urls.clone()
    };
    let area = buf.area;
    for y in area.top()..area.bottom() {
        // Cells (x, width) of the current run of one link.
        let mut run: Vec<(u16, u16)> = Vec::new();
        let mut run_idx: Option<u32> = None;
        let mut x = area.left();
        while x < area.right() {
            let marker = take_marker(&mut buf[(x, y)], urls.len());
            let width = (buf[(x, y)].symbol().width().max(1) as u16).min(area.right() - x);
            // A wide grapheme hides the cells after it; they never print.
            for hidden in x + 1..x + width {
                take_marker(&mut buf[(hidden, y)], urls.len());
            }
            if marker != run_idx {
                if let Some(idx) = run_idx {
                    link_run(buf, y, &run, idx, &urls[idx as usize]);
                }
                run.clear();
                run_idx = marker;
            }
            if marker.is_some() {
                run.push((x, width));
            }
            x += width;
        }
        if let Some(idx) = run_idx {
            link_run(buf, y, &run, idx, &urls[idx as usize]);
        }
    }
}

fn link_run(buf: &mut Buffer, y: u16, run: &[(u16, u16)], idx: u32, url: &str) {
    let blank = |buf: &Buffer, x: u16| buf[(x, y)].symbol().trim().is_empty();
    // An emoji presentation sequence (VS16) stays plain: ratatui's diff
    // rewrites the column after it only for cells without `ForcedWidth`,
    // working around terminals that draw it one column wide.
    let vs16 =
        |buf: &Buffer, x: u16, width: u16| width > 1 && buf[(x, y)].symbol().contains('\u{FE0F}');
    let Some(first) = run.iter().position(|&(x, _)| !blank(buf, x)) else {
        return;
    };
    let last = run
        .iter()
        .rposition(|&(x, _)| !blank(buf, x))
        .unwrap_or(first);
    for &(x, width) in &run[first..=last] {
        if vs16(buf, x, width) {
            continue;
        }
        let cell = &mut buf[(x, y)];
        let symbol = format!(
            "\x1b]8;id=tuicr-{idx};{url}\x1b\\{}\x1b]8;;\x1b\\",
            cell.symbol()
        );
        cell.set_symbol(&symbol);
        if let Some(width) = NonZeroU16::new(width) {
            cell.set_diff_option(CellDiffOption::ForcedWidth(width));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ratatui::text::{Line, Span};
    use ratatui::widgets::{Paragraph, Widget};

    /// The URL a painted cell links to, if any.
    pub(crate) fn cell_link(cell: &Cell) -> Option<&str> {
        let rest = cell.symbol().strip_prefix("\x1b]8;id=")?;
        let (_, rest) = rest.split_once(';')?;
        rest.split_once("\x1b\\").map(|(url, _)| url)
    }

    /// The grapheme a cell shows, with any link escape removed.
    fn shown(cell: &Cell) -> &str {
        let symbol = cell.symbol();
        match symbol.strip_prefix("\x1b]8;") {
            Some(rest) => {
                let (_, rest) = rest.split_once("\x1b\\").unwrap();
                rest.strip_suffix("\x1b]8;;\x1b\\").unwrap()
            }
            None => symbol,
        }
    }

    fn render(lines: Vec<Line<'static>>, width: u16, height: u16) -> Buffer {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        Paragraph::new(lines).render(area, &mut buf);
        buf
    }

    fn row(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| shown(&buf[(x, y)])).collect()
    }

    fn linked_columns(buf: &Buffer, y: u16, url: &str) -> Vec<u16> {
        (0..buf.area.width)
            .filter(|&x| cell_link(&buf[(x, y)]) == Some(url))
            .collect()
    }

    #[test]
    fn links_the_marked_text_and_nothing_else() {
        let url = "https://github.com/o/r/pull/1#discussion_r1";
        let mut buf = render(
            vec![Line::from(vec![
                Span::raw("├── "),
                Span::styled("[github @alice] ", link_style(Style::default(), url)),
                Span::raw("L7 ──"),
            ])],
            30,
            1,
        );
        paint(&mut buf);

        assert_eq!(row(&buf, 0).trim_end(), "├── [github @alice] L7 ──");
        // The badge's trailing space stays plain.
        assert_eq!(linked_columns(&buf, 0, url), (4..19).collect::<Vec<_>>());
        for x in 4..19 {
            let cell = &buf[(x, 0)];
            assert_eq!(cell.underline_color, Color::Reset, "marker removed at {x}");
            assert_eq!(
                cell.diff_option,
                CellDiffOption::ForcedWidth(NonZeroU16::MIN)
            );
            assert!(
                cell.symbol().ends_with("\x1b]8;;\x1b\\"),
                "each cell closes its link"
            );
        }
        assert_eq!(buf[(3, 0)].diff_option, CellDiffOption::None);
        assert_eq!(buf[(19, 0)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn every_cell_of_one_url_shares_one_id() {
        let url = "https://example.com/c/1";
        let mut buf = render(
            vec![
                Line::from(Span::styled("ab", link_style(Style::default(), url))),
                Line::from(Span::styled("cd", link_style(Style::default(), url))),
            ],
            4,
            2,
        );
        paint(&mut buf);
        let ids: std::collections::HashSet<_> = [(0u16, 0u16), (1, 0), (0, 1), (1, 1)]
            .iter()
            .map(|&pos| buf[pos].symbol().split(';').nth(1).unwrap().to_string())
            .collect();
        assert_eq!(ids.len(), 1, "{ids:?}");
    }

    #[test]
    fn wide_graphemes_keep_their_width() {
        let url = "https://example.com/wide";
        let mut buf = render(
            vec![Line::from(vec![
                Span::styled("@日本", link_style(Style::default(), url)),
                Span::raw("x"),
            ])],
            8,
            1,
        );
        paint(&mut buf);
        assert_eq!(linked_columns(&buf, 0, url), vec![0, 1, 3]);
        let width = |x| match buf[(x, 0)].diff_option {
            CellDiffOption::ForcedWidth(w) => w.get(),
            _ => 0,
        };
        assert_eq!((width(0), width(1), width(3)), (1, 2, 2));
        assert_eq!(shown(&buf[(5, 0)]), "x");
        assert_eq!(cell_link(&buf[(5, 0)]), None);
    }

    #[test]
    fn leading_blanks_and_vs16_emoji_stay_plain() {
        let url = "https://example.com/lead";
        let mut buf = render(
            vec![Line::from(Span::styled(
                "  ↳ @a\u{2764}\u{FE0F}b",
                link_style(Style::default(), url),
            ))],
            12,
            1,
        );
        paint(&mut buf);
        // `❤️` (columns 6-7) keeps ratatui's VS16 handling, so it is not linked.
        assert_eq!(linked_columns(&buf, 0, url), vec![2, 3, 4, 5, 8]);
        assert_eq!(buf[(6, 0)].diff_option, CellDiffOption::None);
    }

    #[test]
    fn unlink_drops_the_marker_of_a_stamped_cell() {
        let url = "https://example.com/stamp";
        let mut buf = render(
            vec![Line::from(Span::styled(
                "abc",
                link_style(Style::default(), url),
            ))],
            3,
            1,
        );
        let cell = &mut buf[(2u16, 0u16)];
        cell.set_char('╮');
        unlink(cell);
        paint(&mut buf);
        assert_eq!(linked_columns(&buf, 0, url), vec![0, 1]);
    }

    #[test]
    fn adjacent_links_stay_separate() {
        let (a, b) = ("https://example.com/a", "https://example.com/b");
        let mut buf = render(
            vec![Line::from(vec![
                Span::styled("aa", link_style(Style::default(), a)),
                Span::styled("bb", link_style(Style::default(), b)),
            ])],
            4,
            1,
        );
        paint(&mut buf);
        assert_eq!(linked_columns(&buf, 0, a), vec![0, 1]);
        assert_eq!(linked_columns(&buf, 0, b), vec![2, 3]);
    }

    #[test]
    fn only_web_urls_are_linked() {
        let style = Style::default();
        assert_eq!(link_style(style, ""), style);
        assert_eq!(link_style(style, "u1"), style);
        assert_eq!(link_style(style, "/c/x/comment/1/"), style);
        assert_eq!(link_style(style, "javascript:alert(1)"), style);
        assert_eq!(maybe_link_style(style, None), style);
        assert_ne!(link_style(style, "HTTPS://example.com/x"), style);
        assert_ne!(
            maybe_link_style(style, Some("http://127.0.0.1:8080/c/p/+/1")),
            style
        );
    }

    #[test]
    fn urls_cannot_inject_escape_sequences() {
        assert_eq!(
            sanitize("https://x.test/a b\x1b]8;;evil\x07ü").as_deref(),
            Some("https://x.test/a%20b%1B]8;;evil%07%C3%BC")
        );
    }

    #[test]
    fn clear_markers_drops_links_drawn_over_without_one() {
        let url = "https://example.com/stale";
        let area = Rect::new(0, 0, 4, 1);
        let mut buf = Buffer::empty(area);
        Paragraph::new(Line::from(Span::styled(
            "link",
            link_style(Style::default(), url),
        )))
        .render(area, &mut buf);
        clear_markers(&mut buf, area);
        Paragraph::new("text").render(area, &mut buf);
        paint(&mut buf);
        assert_eq!(linked_columns(&buf, 0, url), Vec::<u16>::new());
    }
}
