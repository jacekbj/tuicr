//! `:guide` popup (`InputMode::Guide`): the review guide's overview, one row
//! per stop with its progress, and the selected stop's note. Laid out like
//! the `:marks` popup (`ui/agent_marks_popup.rs`); this module only renders
//! `GuideState`.

use crate::ui::app_layout::centered_rect;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
};

use crate::app::{App, GuideRow};
use crate::ui::styles;

/// Diff-area width below which the popup spans the whole diff.
const NARROW_WIDTH: u16 = 80;
/// Most rows the overview takes.
const OVERVIEW_MAX_ROWS: u16 = 4;
/// Rows of the note area, its top border included.
const NOTE_ROWS: u16 = 6;

/// The text of a row, as drawn after the highlight gutter.
pub fn row_text(row: &GuideRow) -> String {
    match row {
        GuideRow::Stop {
            index,
            title,
            hunks,
            in_view,
            reviewed,
            ..
        } => {
            let done = *in_view > 0 && reviewed == in_view;
            let mut text = format!(
                "{}{}. {title}   {reviewed}/{in_view} reviewed",
                if done { "\u{2713} " } else { "  " },
                index + 1
            );
            if in_view < hunks {
                text.push_str(&format!(" \u{00b7} {} not in this view", hunks - in_view));
            }
            text
        }
        GuideRow::Rest {
            hunks, reviewed, ..
        } => format!(
            "{}Not in the guide   {reviewed}/{hunks} reviewed",
            if reviewed == hunks { "\u{2713} " } else { "  " }
        ),
    }
}

pub fn render_guide(frame: &mut Frame, app: &mut App) {
    let theme = &app.theme;
    let Some(guide) = app.session.guide.as_ref() else {
        return;
    };
    let diff_area = app.diff_area.unwrap_or(frame.area());
    let percent_x = if diff_area.width < NARROW_WIDTH {
        100
    } else {
        70
    };
    let area = centered_rect(percent_x, 60, diff_area);
    frame.render_widget(Clear, area);

    let stops = guide.stops().len();
    let block = Block::default()
        .title(format!(
            " Guide by {}: {stops} {} ",
            guide.by(),
            if stops == 1 { "stop" } else { "stops" }
        ))
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .style(styles::popup_style(theme))
        .border_style(styles::border_style(theme, true));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let overview = Paragraph::new(guide.overview().to_string())
        .style(styles::dim_style(theme))
        .wrap(Wrap { trim: false });
    let overview_rows = if guide.overview().is_empty() {
        0
    } else {
        (overview.line_count(inner.width) as u16).min(OVERVIEW_MAX_ROWS)
    };
    let [overview_area, list_area, note_area, footer_area] = Layout::vertical([
        Constraint::Length(overview_rows),
        Constraint::Min(3),
        Constraint::Length(NOTE_ROWS),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(overview, overview_area);

    let items: Vec<ListItem> = app
        .guide
        .rows
        .iter()
        .map(|row| {
            let style = match row {
                GuideRow::Stop { .. } => Style::default().fg(theme.fg_primary),
                GuideRow::Rest { .. } => styles::dim_style(theme),
            };
            ListItem::new(Span::styled(row_text(row), style))
        })
        .collect();
    // `ListState` keeps the selection on screen, so a long list scrolls.
    let list = List::new(items)
        .style(styles::panel_style(theme))
        .highlight_style(styles::selected_style(theme));
    frame.render_stateful_widget(list, list_area, &mut app.guide.list_state);

    let theme = &app.theme;
    let note = match app.guide.rows.get(app.guide.selected()) {
        Some(GuideRow::Stop { note, .. }) if !note.is_empty() => {
            Paragraph::new(note.clone()).style(Style::default().fg(theme.fg_primary))
        }
        Some(GuideRow::Rest { .. }) => {
            Paragraph::new("Hunks the guide does not mention. ] walks the unreviewed ones.")
                .style(styles::dim_style(theme))
        }
        _ => Paragraph::new("No note").style(styles::dim_style(theme)),
    };
    frame.render_widget(
        note.wrap(Wrap { trim: false }).block(
            Block::default()
                .title(" Note ")
                .borders(Borders::TOP)
                .border_style(styles::border_style(theme, false)),
        ),
        note_area,
    );

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "j/k move \u{00b7} \u{21b5} jump \u{00b7} esc close",
            Style::default()
                .fg(theme.fg_secondary)
                .add_modifier(Modifier::DIM),
        ))),
        footer_area,
    );
}
