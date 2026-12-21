//! `:marks` popup (`InputMode::AgentMarks`): the hunks agents marked
//! reviewed, grouped into batches. Laid out like the file picker
//! (`ui/file_picker.rs`); this module only renders `AgentMarksState`.

use crate::ui::app_layout::centered_rect;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};

use crate::app::{AgentMarksRow, App};
use crate::ui::styles;

/// Diff-area width below which the popup spans the whole diff.
const NARROW_WIDTH: u16 = 80;

/// `1 hunk` / `14 hunks`, `1 file` / `9 files`.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// The text of a row, as drawn after the highlight gutter.
pub fn row_text(row: &AgentMarksRow) -> String {
    match row {
        AgentMarksRow::Batch {
            by,
            reason,
            hunks,
            files,
        } => format!(
            "{by} \u{00b7} {reason}   {} \u{00b7} {}",
            counted(*hunks, "hunk"),
            counted(*files, "file")
        ),
        AgentMarksRow::Hunk { path, line, .. } => format!("  {}:{line}", path.display()),
        AgentMarksRow::NotInView { count } => format!("  {count} more not in this view"),
    }
}

pub fn render_agent_marks(frame: &mut Frame, app: &mut App) {
    let theme = &app.theme;
    let diff_area = app.diff_area.unwrap_or(frame.area());
    let percent_x = if diff_area.width < NARROW_WIDTH {
        100
    } else {
        70
    };
    let area = centered_rect(percent_x, 60, diff_area);
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(format!(
            " Agent marks: {} ",
            counted(app.session.agent_marked_hunk_count(), "hunk")
        ))
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .style(styles::popup_style(theme))
        .border_style(styles::border_style(theme, true));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [list_area, footer_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);

    if app.agent_marks.rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "No hunks marked by an agent",
                styles::dim_style(theme),
            ))),
            list_area,
        );
    } else {
        let items: Vec<ListItem> = app
            .agent_marks
            .rows
            .iter()
            .map(|row| {
                let style = match row {
                    AgentMarksRow::Batch { .. } => Style::default()
                        .fg(theme.fg_primary)
                        .add_modifier(Modifier::BOLD),
                    AgentMarksRow::Hunk { .. } => Style::default().fg(theme.fg_primary),
                    AgentMarksRow::NotInView { .. } => styles::dim_style(theme),
                };
                ListItem::new(Span::styled(row_text(row), style))
            })
            .collect();
        // `ListState` keeps the selection on screen, so a long list scrolls.
        let list = List::new(items)
            .style(styles::panel_style(theme))
            .highlight_style(styles::selected_style(theme));
        frame.render_stateful_widget(list, list_area, &mut app.agent_marks.list_state);
    }

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "j/k move \u{00b7} \u{21b5} jump \u{00b7} x unmark \u{00b7} esc close",
            Style::default()
                .fg(theme.fg_secondary)
                .add_modifier(Modifier::DIM),
        ))),
        footer_area,
    );
}
