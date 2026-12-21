use crate::ui::app_layout::centered_rect;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, MessageType};
use crate::config::HelpPin;
use crate::ui::{help_pinned, styles};

pub fn render_message_details(frame: &mut Frame, app: &mut App) {
    let Some(message) = app.message.as_ref() else {
        return;
    };
    let content = message
        .details
        .clone()
        .unwrap_or_else(|| message.content.clone());
    let fg = match message.message_type {
        MessageType::Error => app.theme.message_error_fg,
        MessageType::Warning => app.theme.message_warning_fg,
        MessageType::Info => app.theme.message_info_fg,
    };
    let theme = &app.theme;
    let area = frame.area();

    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(styles::panel_style(theme))
        .border_style(styles::border_style(theme, true));
    let inner = block.inner(area);

    let paragraph = Paragraph::new(content.as_str())
        .style(Style::default().fg(fg).bg(theme.panel_bg))
        .wrap(Wrap { trim: false });
    app.help_state.total_lines = paragraph.line_count(inner.width);
    app.help_state.viewport_height = inner.height as usize;
    let max_offset = app
        .help_state
        .total_lines
        .saturating_sub(app.help_state.viewport_height);
    app.help_state.scroll_offset = app.help_state.scroll_offset.min(max_offset);
    let scroll_indicator = match (
        app.help_state.scroll_offset > 0,
        app.help_state.scroll_offset < max_offset,
    ) {
        (true, true) => " ↑↓",
        (true, false) => " ↑",
        (false, true) => " ↓",
        (false, false) => "",
    };
    frame.render_widget(
        block.title(format!(
            " Messages (j/k scroll, q/Esc close){scroll_indicator} "
        )),
        area,
    );
    frame.render_widget(
        paragraph.scroll((
            app.help_state.scroll_offset.min(u16::MAX as usize) as u16,
            0,
        )),
        inner,
    );
}

/// Printable stand-in for the configured leader key.
///
/// A whitespace leader (`leader = " "`) is a valid config value but renders as a
/// blank in the help text, so substitute a visible glyph. The substitute must be
/// exactly one display column wide: the help lines pad each chord to a fixed width.
pub(crate) fn leader_display(leader: char) -> char {
    if leader.is_whitespace() {
        '\u{2423}'
    } else {
        leader
    }
}

/// Single-file view help for `j`/`k` at a file's edge. The release-gated walk
/// to the next file only runs where the terminal reports key releases, so the
/// help mentions it only there.
fn single_file_edge_help(supports_keyboard_enhancement: bool) -> &'static str {
    if supports_keyboard_enhancement {
        "  j/k stop at the file's edges. Release and press again to walk on."
    } else {
        "  j/k stop at the file's edges."
    }
}

const COMMENT_MODE_KEY_WIDTH: usize = "Shift-Enter/Alt-Enter/Ctrl-J".len();

fn comment_mode_row(key: &str, description: &str) -> Line<'static> {
    let padding = COMMENT_MODE_KEY_WIDTH.saturating_sub(key.width());
    Line::from(vec![
        Span::styled(
            format!("  {key}{}", " ".repeat(padding + 1)),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(description.to_string()),
    ])
}

/// The whole help panel text without the `Pinned` section, as drawn for
/// this leader and terminal. Pure, so startup can check `help_pinned`
/// against exactly what the panel will show.
pub(crate) fn help_lines(
    leader_key: char,
    supports_keyboard_enhancement: bool,
    comment_vim_enabled: bool,
) -> Vec<Line<'static>> {
    let leader = leader_display(leader_key);
    vec![
        Line::from(Span::styled(
            "Navigation",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Scroll down/up"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Ctrl-e/y  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Scroll view down/up"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Ctrl-d/u  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Half page down/up"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Ctrl-f/b  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Full page down/up (also PageDown/PageUp)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  zz/zt/zb  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Center cursor / scroll it to top / bottom of screen"),
        ]),
        Line::from(vec![
            Span::styled(
                "  za/zo/zc  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle / unfold / fold the bot comment at cursor (PR mode)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  zR/zM     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Unfold / fold all bot comments (PR mode; also zr/zm)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  {N}motion ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Count prefix: repeat j/k/h/l/{/}/[/] N times"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Ctrl-l    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Redraw the whole screen (works in every mode)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Ctrl-c x2 ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Quit from any mode (second press within 2 seconds)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  g/G       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Go to first/last file"),
        ]),
        Line::from(vec![
            Span::styled(
                "  {N}G      ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Go to source line N in current file"),
        ]),
        Line::from(vec![
            Span::styled(
                "  {/}       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to prev/next file"),
        ]),
        Line::from(vec![
            Span::styled(
                "  [/]       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to prev/next unreviewed hunk"),
        ]),
        Line::from(vec![
            Span::styled(
                "  m/M       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to next/previous comment"),
        ]),
        Line::from(vec![
            Span::styled(
                "  u/U       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to next/previous comment not marked seen"),
        ]),
        Line::from(vec![
            Span::styled(
                "  /         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Search within diff (case-insensitive regex)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  n/N       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Next/prev search match (wraps)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Clear search highlighting"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Expand/collapse context (20 lines)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  S-Enter   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Expand/collapse all hidden context"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Tab/S-Tab ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle focus next/previous panel"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}h/{leader}l     "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Move focus left/right (side-by-side: between the two sides)"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}k/{leader}j     "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Move focus up/down between panes"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}e        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle file list visibility"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}s        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle commit selector visibility (also `:set commits!`)"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}f        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle single-file view (also `:focus` / `:f`)"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}p        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Pick a file from a popup and jump to it (`/` filters)"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}n        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle relative line numbers (also `:set relativenumber!`)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  h/l       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Scroll diff left/right (or ←/→)"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Review Guide (an agent's reading order)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  t/T       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to next/prev unreviewed guide hunk, in the guide's order across files"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}g        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the guide popup (also `:guide`)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :guide    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Overview, one row per stop with its progress, and the selected stop's note"),
        ]),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("In the popup: select a stop"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("In the popup: jump to the stop's first unreviewed hunk"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc/q     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("In the popup: close it"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            format!("Single-file view (`:focus`, `:f`, {leader}f)"),
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(Span::raw(
            "  One file at a time. }/{ switch files, ]/[ walk across unreviewed hunks. Default in `--all-files`.",
        )),
        Line::from(Span::raw(single_file_edge_help(
            supports_keyboard_enhancement,
        ))),
        Line::from(""),
        Line::from(Span::styled(
            "Commit Selector (multi-commit reviews)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(Span::raw(
            "  ✓ marks commits covered by your latest submitted review.",
        )),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Navigate commits"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Space     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle commit selection (updates diff)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Select only this commit (updates diff)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  (/)       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Cycle through individual commits"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Return focus to diff"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Review Target Selector",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  Tab/S-Tab ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Switch tabs"),
        ]),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Move row"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Space     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle commit selection (Local tab only)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open selected target or load more"),
        ]),
        Line::from(vec![
            Span::styled(
                "  /         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Filter loaded PR rows (Pull Requests tab)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  r         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Cycle PR scope: all / requested (search with pr_search) / requested (me)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  a         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Show/hide empty saved reviews (Sessions tab)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  dd        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Delete saved review, with confirm (Sessions tab)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Return to the diff"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Submit Action Picker (PR mode)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Navigate review events"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Submit the selected event"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Cancel"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Submit Resolver and Confirm (PR mode)",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Resolver: move between comments that cannot post inline"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter/Spc ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Resolver: toggle Move to summary / Omit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  s         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Resolver: continue to the submit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  y/Enter   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Confirm: submit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  r         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Confirm: reload the PR when its head moved"),
        ]),
        Line::from(vec![
            Span::styled(
                "  n/Esc     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Cancel the submit"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "File Tree",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  Space     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle directory / fold file, stay in tree"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle directory / open file (marks kept)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  o         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Expand all directories"),
        ]),
        Line::from(vec![
            Span::styled(
                "  O         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Collapse all directories"),
        ]),
        Line::from(vec![
            Span::styled(
                "  i         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Filter to files matching a regex (hides others from tree + diff)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  e         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Filter out files matching a regex"),
        ]),
        Line::from(vec![
            Span::styled(
                "  I/E       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Clear the include/exclude filter"),
        ]),
        Line::from(vec![
            Span::styled(
                "  /         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Search file paths; n/N step matches (selection only)"),
        ]),
        Line::from(Span::raw(
            "  Patterns are case-insensitive and match the whole relative path.",
        )),
        Line::from(Span::raw(
            "  :set noreviewed hides files already marked reviewed.",
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Comment Navigator",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Navigate comments"),
        ]),
        Line::from(vec![
            Span::styled(
                "  h/l       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Scroll comment rows left/right"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Enter     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to selected comment"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Review Actions",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  r         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle file reviewed (PR description: collapse)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  R         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle hunk reviewed (on an agent-marked hunk: unmark it)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  s         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Mark the remote or agent comment at cursor seen, or new again"),
        ]),
        Line::from(vec![
            Span::styled(
                "  x         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Dismiss the agent thread at cursor, or restore it (:summary all lists them)",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  Space     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Expand / collapse the current file"),
        ]),
        Line::from(vec![
            Span::styled(
                "  c         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Add line comment"),
        ]),
        Line::from(vec![
            Span::styled(
                "  C         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Add file comment"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}c        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Add review comment"),
        ]),
        Line::from(vec![
            Span::styled(
                "  i         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Edit comment at cursor"),
        ]),
        Line::from(vec![
            Span::styled(
                "  A         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Edit comment at cursor, text cursor at end (vim mode only)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  dd        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Delete comment at cursor"),
        ]),
        Line::from(vec![
            Span::styled(
                "  y         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Yank: mouse selection if any, else review to clipboard"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Y         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Copy comment at cursor to clipboard"),
        ]),
        Line::from(vec![
            Span::styled(
                "  e         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in editor config / $EDITOR"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}v        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in a Zellij pane to the right"),
        ]),
        Line::from(vec![
            Span::styled(
                format!("  {leader}x        "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in a Zellij pane below"),
        ]),
        Line::from(vec![
            Span::styled(
                "  v/V       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Enter visual mode for range comments"),
        ]),
        Line::from(vec![
            Span::styled(
                "  paste     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Comment on cursor line/selection with the pasted text"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Visual Mode",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  j/k       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Extend selection down/up"),
        ]),
        Line::from(vec![
            Span::styled(
                "  C-d/C-u   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Extend selection half page down/up"),
        ]),
        Line::from(vec![
            Span::styled(
                "  C-f/C-b   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Extend selection a page down/up (PgDn/PgUp)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  c/Enter   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Create comment for selected range"),
        ]),
        Line::from(vec![
            Span::styled(
                "  s         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Suggest changes to selected code"),
        ]),
        Line::from(vec![
            Span::styled(
                "  y         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Copy selected source lines to clipboard"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Esc/v/V   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Cancel visual selection"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Comment Mode",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        comment_mode_row("Tab/S-Tab", "Cycle comment type next/previous"),
        comment_mode_row("Enter/Ctrl-Enter", "Save comment"),
        comment_mode_row("Ctrl-S", "Save comment"),
        comment_mode_row("Shift-Enter/Alt-Enter/Ctrl-J", "Insert newline"),
        comment_mode_row("Ctrl-K", "Insert newline"),
        comment_mode_row("Up/Down", "Previous/next displayed row (default editor)"),
        comment_mode_row("Ctrl-A/E, Home/End", "Line start/end"),
        comment_mode_row("Ctrl/Alt-Left/Right, Alt-B/F", "Word left/right"),
        comment_mode_row("Cmd-Left/Right", "Line start/end (macOS)"),
        comment_mode_row("Ctrl-W/Alt-Bksp/Cmd-Bksp", "Delete word"),
        comment_mode_row("Ctrl-U", "Clear the whole comment"),
        comment_mode_row("Esc/Ctrl-C", "Cancel"),
        comment_mode_row(
            "comment_vim",
            if comment_vim_enabled {
                "Vim ON (i/a:insert Esc:normal hjkl dd/ciw/x u; A-Enter:save A-Esc:discard :w/:q)"
            } else {
                "Set comment_vim=true (or :vim) for vim modal editing"
            },
        ),
        Line::from(""),
        Line::from(Span::styled(
            "Commands",
            Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  :{N}      ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to new-side line N in current file"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :o{N}     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Jump to old-side line N in current file (matches deletions)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  Tab       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Complete or cycle command names in the : prompt"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :w        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Save review session"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :e        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Reload diff files and comments (in PR mode: refetch PR; may switch session)",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  :edit     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in editor config / $EDITOR"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :vsplit   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in a Zellij pane to the right (also :vs)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :split    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open focused file in a Zellij pane below (also :sp)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :clip     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Copy review to clipboard"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :clipq    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Copy review to clipboard and quit without saving"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :file <p> ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Write review to file <p>"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :copy-url ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Copy the open PR URL to clipboard (PR mode)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :wrap     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle line wrap in diff view (also `:set wrap!`)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set wrap ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Enable line wrap in diff view"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :vim      ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle vim comment editing (:novim disables, :set vim enables)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :help     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open this help screen"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :messages ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open full details for the current error or [:messages] warning"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :summary  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Pending comments; a all/new, s seen, x dismiss, j/k select, dd delete, Enter jumps",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  :marks    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Hunks agents marked reviewed, in batches; Enter jumps, x unmarks, j/k select",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  :stage    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Stage reviewed files"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :diff     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle unified/side-by-side diff view"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :theme    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the theme picker; :theme <name> applies directly"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :focus    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("Toggle single-file view (alias `:f`, {leader}f)")),
        ]),
        Line::from(vec![
            Span::styled(
                "  :next-hunk",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" Next hunk shown, R-marked or not (also :prev-hunk)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :targets  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the review target selector"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :commits  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the selector on Local (commits, staged/unstaged)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :prs      ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the selector on Pull Requests"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :sessions ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Open the selector on Sessions (alias `:reviews`)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :comments unresolved",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show unresolved remote comments (PR mode, default)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :comments all",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show all remote comments incl. resolved/outdated"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :comments hide",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Hide remote comments in PR mode"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set hiddenauthors[!]",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show (or toggle) comments by hidden authors (comment_authors)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set nohiddenauthors",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Hide them again; :comments showhidden also shows them"),
        ]),
        Line::from(vec![
            Span::styled("  :seen all", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw("  Mark every remote and agent comment seen"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :submit       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Pick a review event from a menu (Comment / Approve / Request changes / Draft)",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  :submit comment",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Submit a COMMENT review (skips the picker, shows confirm modal)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :submit approve",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Submit an APPROVE review to the forge"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :submit request-changes",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Submit a REQUEST_CHANGES review to the forge"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :submit draft",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Push a pending (draft) review to the forge"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set relativenumber[!]",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Enable/toggle relative rendered-row numbers"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set norelativenumber",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Disable relative rendered-row numbers"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set worddiff[!]",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Enable/toggle word-level emphasis of changed words"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set noworddiff",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Disable word-level emphasis of changed words"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set commits",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show inline commit selector"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set nocommits",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Hide inline commit selector"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set commits!",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Toggle inline commit selector"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set reviewed",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "  Show files marked reviewed (noreviewed hides, reviewed! or :reviewed toggles)",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set minimal",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Minimal UI (nominimal turns it off, minimal! toggles)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set generated",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Collapse files marked generated in .gitattributes"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set nogenerated",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Show generated files"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :set generated!",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("  Toggle generated file collapse (alias :generated)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :clear    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Clear all comments and reviewed marks"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :clearc   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Clear comments only"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :q        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Quit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :q!       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Force quit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :wq/:x    ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Save and quit (asks to copy the review if comments exist)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  ZZ        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Save, copy the review if comments exist, and quit"),
        ]),
        Line::from(vec![
            Span::styled(
                "  ZQ        ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Quit without saving"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :version  ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Show tuicr version"),
        ]),
        Line::from(vec![
            Span::styled(
                "  :update   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Check for updates"),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  /         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Search within this help (case-insensitive)"),
        ]),
        Line::from(vec![
            Span::styled(
                "  n/N       ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Next/previous help search match"),
        ]),
        Line::from(vec![
            Span::styled(
                "  ?         ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw("Toggle this help"),
        ]),
    ]
}

/// `help` with the `Pinned` section for `pins` above it. With no pin that
/// applies, `help` comes back unchanged.
fn with_pinned(
    help: Vec<Line<'static>>,
    pins: &[HelpPin],
    leader_key: char,
    source_style: Style,
) -> Vec<Line<'static>> {
    let mut lines = help_pinned::pinned_section(pins, &help, leader_key, source_style);
    if lines.is_empty() {
        return help;
    }
    lines.extend(help);
    lines
}

/// Every line the help panel draws for `app`, the `Pinned` section first.
fn help_text_for(app: &App) -> Vec<Line<'static>> {
    let help = help_lines(
        app.leader_key,
        app.supports_keyboard_enhancement,
        app.comment_vim_enabled,
    );
    with_pinned(
        help,
        &app.help_pinned,
        app.leader_key,
        styles::dim_style(&app.theme),
    )
}

/// Startup warnings for `help_pinned` entries that match no help row, one
/// per entry. Such entries are skipped when the help is drawn.
pub fn help_pinned_warnings(app: &App) -> Vec<String> {
    let help = help_lines(
        app.leader_key,
        app.supports_keyboard_enhancement,
        app.comment_vim_enabled,
    );
    help_pinned::unmatched_pins(&app.help_pinned, &help, app.leader_key)
        .into_iter()
        .map(|pin| {
            let section = pin
                .section
                .as_deref()
                .map(|section| format!(" in section \"{section}\""))
                .unwrap_or_default();
            format!(
                "Warning: Config key 'help_pinned' entry \"{}\"{section} matches no help row; ignoring",
                pin.key
            )
        })
        .collect()
}

pub fn render_help(frame: &mut Frame, app: &mut App) {
    let theme = &app.theme;
    // Center over the diff pane (matches the submit-modal anchoring) so the
    // file list doesn't tug the popup's visual centre off to one side. Fall
    // back to the full frame when no diff area is laid out yet.
    let anchor = app.diff_area.unwrap_or(frame.area());
    let area = centered_rect(80, 90, anchor);

    // Clear the area behind the popup
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(" Help (j/k scroll, h/l pan, / search) - Press ? or Esc to close ")
        .borders(Borders::ALL)
        .style(styles::popup_style(theme))
        .border_style(styles::border_style(theme, true));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let help_text = help_text_for(app);

    // Update help state with total lines and viewport height
    let total_lines = help_text.len();
    let viewport_height = inner.height as usize;
    app.help_state.total_lines = total_lines;
    app.help_state.viewport_height = viewport_height;
    app.help_state.viewport_width = inner.width as usize;
    app.help_state.max_line_width = help_text.iter().map(Line::width).max().unwrap_or(0);
    let max_horizontal_offset = app.help_state.max_horizontal_offset();
    app.help_state.horizontal_offset = app.help_state.horizontal_offset.min(max_horizontal_offset);
    app.help_state.searchable_lines = help_text
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();

    // A resize can grow the viewport past the old offset; clamp so the
    // popup doesn't end in a blank tail.
    let max_offset = total_lines.saturating_sub(viewport_height);
    app.help_state.scroll_offset = app.help_state.scroll_offset.min(max_offset);

    // Calculate if we can scroll
    let can_scroll_up = app.help_state.scroll_offset > 0;
    let can_scroll_down = app.help_state.scroll_offset + viewport_height < total_lines;

    // Apply scroll offset
    let visible_lines: Vec<Line> = help_text
        .into_iter()
        .enumerate()
        .skip(app.help_state.scroll_offset)
        .take(viewport_height)
        .map(|(line_idx, line)| {
            if app.help_state.current_match_line == Some(line_idx) {
                line.style(styles::selected_style(theme))
            } else {
                line
            }
        })
        .collect();

    let paragraph = Paragraph::new(visible_lines)
        .style(styles::popup_style(theme))
        .scroll((
            0,
            app.help_state.horizontal_offset.min(u16::MAX as usize) as u16,
        ));
    frame.render_widget(paragraph, inner);

    // Render scroll indicators
    let indicator_style = styles::help_indicator_style(theme);

    if can_scroll_up {
        let up_indicator = Paragraph::new(Line::from(Span::styled("▲ more", indicator_style)));
        let up_area = Rect {
            x: inner.x + inner.width.saturating_sub(8),
            y: inner.y,
            width: 7,
            height: 1,
        };
        frame.render_widget(up_indicator, up_area);
    }

    if can_scroll_down {
        let down_indicator = Paragraph::new(Line::from(Span::styled("▼ more", indicator_style)));
        let down_area = Rect {
            x: inner.x + inner.width.saturating_sub(8),
            y: inner.y + inner.height.saturating_sub(1),
            width: 7,
            height: 1,
        };
        frame.render_widget(down_indicator, down_area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthChar;

    #[test]
    fn should_substitute_a_visible_glyph_for_a_whitespace_leader() {
        // given
        let leader = ' ';
        // when
        let displayed = leader_display(leader);
        // then
        assert_eq!(displayed, '\u{2423}');
    }

    #[test]
    fn should_leave_an_ordinary_leader_unchanged() {
        // given
        let leader = ',';
        // when
        let displayed = leader_display(leader);
        // then
        assert_eq!(displayed, ',');
    }

    #[test]
    fn should_keep_the_substitute_one_display_column_wide() {
        // given
        let leader = '\t';
        // when
        let displayed = leader_display(leader);
        // then
        assert_eq!(displayed.width(), Some(1));
    }

    #[test]
    fn should_mention_the_walk_to_the_next_file_when_key_releases_are_reported() {
        // given
        let supports_keyboard_enhancement = true;
        // when
        let help = single_file_edge_help(supports_keyboard_enhancement);
        // then
        assert_eq!(
            help,
            "  j/k stop at the file's edges. Release and press again to walk on."
        );
    }

    #[test]
    fn should_not_mention_the_walk_when_key_releases_are_not_reported() {
        // given
        let supports_keyboard_enhancement = false;
        // when
        let help = single_file_edge_help(supports_keyboard_enhancement);
        // then
        assert_eq!(help, "  j/k stop at the file's edges.");
    }

    #[test]
    fn should_align_comment_mode_descriptions_after_the_key_column() {
        let keys = [
            "Tab/S-Tab",
            "Enter/Ctrl-Enter",
            "Ctrl-S",
            "Shift-Enter/Alt-Enter/Ctrl-J",
            "Ctrl-K",
            "Ctrl-A/E, Home/End",
            "Ctrl/Alt-Left/Right, Alt-B/F",
            "Cmd-Left/Right",
            "Ctrl-W/Alt-Bksp/Cmd-Bksp",
            "Ctrl-U",
            "Esc/Ctrl-C",
            "comment_vim",
        ];

        let description_columns: Vec<usize> = keys
            .iter()
            .map(|key| {
                comment_mode_row(key, "description").spans[0]
                    .content
                    .width()
            })
            .collect();

        assert!(description_columns.iter().all(|&column| column == 31));
    }

    /// An App on an empty working tree with the help open.
    fn help_app() -> App {
        use crate::app::{DiffSource, InputMode};
        use crate::error::{Result, TuicrError};
        use crate::model::{DiffFile, DiffLine, FileStatus, ReviewSession, SessionDiffSource};
        use crate::syntax::SyntaxHighlighter;
        use crate::vcs::traits::{VcsBackend, VcsChangeStatus, VcsInfo, VcsType};
        use std::path::{Path, PathBuf};

        struct Stub(VcsInfo);
        impl VcsBackend for Stub {
            fn info(&self) -> &VcsInfo {
                &self.0
            }
            fn get_working_tree_diff(&self, _h: &SyntaxHighlighter) -> Result<Vec<DiffFile>> {
                Err(TuicrError::NoChanges)
            }
            fn fetch_context_lines(
                &self,
                _p: &Path,
                _s: FileStatus,
                _r: Option<&str>,
                _a: u32,
                _b: u32,
            ) -> Result<Vec<DiffLine>> {
                Ok(Vec::new())
            }
            fn get_change_status(&self) -> Result<VcsChangeStatus> {
                Ok(VcsChangeStatus {
                    staged: false,
                    unstaged: false,
                })
            }
            fn file_line_count(&self, _p: &Path, _s: FileStatus, _r: Option<&str>) -> Result<u32> {
                Ok(0)
            }
        }

        let info = VcsInfo {
            root_path: PathBuf::from("/tmp"),
            head_commit: "abcdef0123".to_string(),
            branch_name: Some("main".to_string()),
            vcs_type: VcsType::File,
        };
        let session = ReviewSession::new(
            info.root_path.clone(),
            info.head_commit.clone(),
            info.branch_name.clone(),
            SessionDiffSource::WorkingTree,
        );
        App::build(
            Box::new(Stub(info.clone())),
            info,
            crate::theme::Theme::dark(),
            None,
            false,
            Vec::new(),
            session,
            DiffSource::WorkingTree,
            InputMode::Help,
            Vec::new(),
            None,
            None,
        )
        .expect("build app")
    }

    #[test]
    fn should_clamp_scroll_offset_when_a_resize_grows_the_viewport() {
        use ratatui::{Terminal, backend::TestBackend};

        // given a help popup scrolled to the bottom of a short terminal
        let mut app = help_app();
        let mut small = Terminal::new(TestBackend::new(120, 24)).unwrap();
        small.draw(|f| render_help(f, &mut app)).unwrap();
        app.help_state.scroll_offset = usize::MAX / 2;
        small.draw(|f| render_help(f, &mut app)).unwrap();

        // when the terminal grows
        let mut tall = Terminal::new(TestBackend::new(120, 60)).unwrap();
        tall.draw(|f| render_help(f, &mut app)).unwrap();

        // then the offset is at most the new maximum
        let max = app.help_state.total_lines - app.help_state.viewport_height;
        assert_eq!(app.help_state.scroll_offset, max);
    }

    fn line_text(line: &Line) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    fn unpinned_help(app: &App) -> Vec<Line<'static>> {
        help_lines(
            app.leader_key,
            app.supports_keyboard_enhancement,
            app.comment_vim_enabled,
        )
    }

    fn section_pin(key: &str, section: &str) -> HelpPin {
        HelpPin {
            key: key.to_string(),
            section: Some(section.to_string()),
            desc: None,
        }
    }

    /// The header of the section line `index` of `lines` sits in.
    fn section_of(lines: &[Line], index: usize) -> String {
        lines[..index]
            .iter()
            .rev()
            .find(|line| {
                line.spans.len() == 1
                    && line.spans[0]
                        .style
                        .add_modifier
                        .contains(Modifier::UNDERLINED)
            })
            .map(line_text)
            .unwrap_or_default()
    }

    #[test]
    fn should_open_the_help_with_pinned_copies_and_leave_the_rest_unchanged() {
        // given pins in every form, in an order unlike the help's
        let mut app = help_app();
        app.help_pinned = vec![
            HelpPin::key(":summary"),
            HelpPin::key("za"),
            section_pin("Space", "File Tree"),
            HelpPin::key("<leader>v"),
            HelpPin {
                key: "gx".to_string(),
                section: None,
                desc: Some("my note".to_string()),
            },
        ];

        // when the help text is built
        let lines = help_text_for(&app);

        // then it opens with the Pinned section, rows in config order
        let texts: Vec<String> = lines.iter().map(line_text).collect();
        assert_eq!(texts[0], "Pinned");
        assert_eq!(texts[1], "");
        assert!(texts[2].starts_with("  :summary  "), "{}", texts[2]);
        assert!(texts[2].ends_with("  · Commands"), "{}", texts[2]);
        assert!(texts[3].starts_with("  za/zo/zc  Toggle / unfold / fold"));
        assert!(texts[3].ends_with("  · Navigation"), "{}", texts[3]);
        assert!(texts[4].starts_with("  Space     "), "{}", texts[4]);
        assert!(texts[4].ends_with("  · File Tree"), "{}", texts[4]);
        assert!(texts[5].starts_with("  ;v        "), "{}", texts[5]);
        assert_eq!(texts[6], "  gx        my note");
        assert_eq!(texts[7], "");
        // and the rest is the unpinned help, line for line
        let unpinned = unpinned_help(&app);
        assert_eq!(&lines[8..], unpinned.as_slice());
    }

    #[test]
    fn should_list_the_guide_keys_once_in_their_own_section() {
        // given the unpinned help
        let app = help_app();
        let lines = unpinned_help(&app);
        let leader = leader_display(app.leader_key);

        // when the rows of the guide keys are looked up
        let find = |prefix: &str| -> Vec<usize> {
            lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line_text(line).trim_start().starts_with(prefix))
                .map(|(index, _)| index)
                .collect()
        };
        let walk = find("t/T");
        let open = find(&format!("{leader}g "));
        let command = find(":guide");

        // then each is listed once, all under the Review Guide section
        for hits in [&walk, &open, &command] {
            assert_eq!(hits.len(), 1, "{hits:?}");
            assert_eq!(
                section_of(&lines, hits[0]),
                "Review Guide (an agent's reading order)"
            );
        }
    }

    #[test]
    fn should_keep_a_pinned_row_in_its_original_section_too() {
        // given the bot comment fold row pinned
        let mut app = help_app();
        app.help_pinned = vec![HelpPin::key("za")];

        // when the help text is built
        let lines = help_text_for(&app);

        // then the row is both in Pinned and, unchanged, under Navigation
        let hits: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line_text(line).trim_start().starts_with("za/zo/zc"))
            .map(|(index, _)| index)
            .collect();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert_eq!(section_of(&lines, hits[0]), "Pinned");
        assert_eq!(section_of(&lines, hits[1]), "Navigation");
        let unpinned = unpinned_help(&app);
        let original = unpinned
            .iter()
            .find(|line| line_text(line).trim_start().starts_with("za/zo/zc"))
            .expect("original row");
        assert_eq!(&lines[hits[1]], original);
        // and the copy reuses the original description span
        assert_eq!(lines[hits[0]].spans[1], original.spans[1]);
    }

    #[test]
    fn should_draw_the_help_unchanged_without_pins() {
        // given no pins, and pins that match nothing
        let mut app = help_app();
        let unpinned = unpinned_help(&app);

        // when the help text is built
        let without = help_text_for(&app);
        app.help_pinned = vec![HelpPin::key("no-such-key")];
        let unmatched = help_text_for(&app);

        // then both are the plain help
        assert_eq!(without, unpinned);
        assert_eq!(unmatched, unpinned);
    }

    #[test]
    fn should_find_both_the_pinned_copy_and_the_original_when_searching() {
        use ratatui::{Terminal, backend::TestBackend};

        // given the help drawn with the bot comment fold row pinned
        let mut app = help_app();
        app.help_pinned = vec![HelpPin::key("za")];
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|f| render_help(f, &mut app)).unwrap();

        // when its description is searched, then searched again
        app.search_buffer = "unfold / fold the bot comment".to_string();
        assert!(app.search_in_help_from_scroll());
        let first = app.help_state.current_match_line.expect("first match");
        assert!(app.search_next_in_help());
        let second = app.help_state.current_match_line.expect("second match");

        // then the first hit is the pinned copy, the next the original
        let lines = help_text_for(&app);
        assert_eq!(app.help_state.total_lines, lines.len());
        assert_eq!(section_of(&lines, first), "Pinned");
        assert_eq!(section_of(&lines, second), "Navigation");
    }

    #[test]
    fn should_accept_the_documented_pin_examples_without_warnings() {
        // given the pins the docs show
        let mut app = help_app();
        app.help_pinned = vec![
            HelpPin::key("za"),
            HelpPin::key("zR/zM"),
            HelpPin::key("m/M"),
            HelpPin::key("<leader>v"),
            HelpPin::key("Y"),
            HelpPin::key(":summary"),
            section_pin("Space", "File Tree"),
            HelpPin {
                key: "gx".to_string(),
                section: None,
                desc: Some("my note".to_string()),
            },
        ];

        // when they are checked against the help
        let warnings = help_pinned_warnings(&app);

        // then every one matches
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn should_warn_about_each_pin_that_matches_no_help_row() {
        // given pins that match nothing, one of them only for its section
        let mut app = help_app();
        app.help_pinned = vec![
            HelpPin::key("za"),
            HelpPin::key("zq"),
            section_pin("za", "Commands"),
        ];

        // when they are checked against the help
        let warnings = help_pinned_warnings(&app);

        // then each unmatched entry is named
        assert_eq!(
            warnings,
            vec![
                "Warning: Config key 'help_pinned' entry \"zq\" matches no help row; ignoring"
                    .to_string(),
                "Warning: Config key 'help_pinned' entry \"za\" in section \"Commands\" matches no help row; ignoring"
                    .to_string(),
            ]
        );
    }

    #[test]
    fn should_match_pins_against_the_configured_leader() {
        // given a custom leader and a pin written with the placeholder
        let mut app = help_app();
        app.leader_key = ',';
        app.help_pinned = vec![HelpPin::key("<leader>v")];

        // when the help text is built
        let lines = help_text_for(&app);

        // then the leader row is pinned with the configured leader
        assert!(help_pinned_warnings(&app).is_empty());
        assert!(line_text(&lines[2]).starts_with("  ,v        "));
    }

    #[test]
    fn should_pin_the_leader_row_for_a_literal_space_leader() {
        // given a space leader and a pin written with the literal space
        let mut app = help_app();
        app.leader_key = ' ';
        app.help_pinned = vec![HelpPin::key(" v")];

        // when the help text is built
        let lines = help_text_for(&app);

        // then the leader v row is pinned, not the plain v/V row, with no warning
        assert!(help_pinned_warnings(&app).is_empty());
        let pinned = line_text(&lines[2]);
        assert!(pinned.starts_with("  \u{2423}v        "), "{pinned:?}");
        assert!(!pinned.contains("visual"), "{pinned:?}");
    }
}
