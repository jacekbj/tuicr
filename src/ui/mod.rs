pub mod agent_marks_popup;
pub mod app_layout;
pub mod comment_navigator;
pub mod comment_panel;
pub mod commit_row;
pub mod diff_side_by_side;
pub mod diff_unified;
pub mod diff_view;
pub mod file_list;
pub mod file_picker;
pub mod guide_popup;
pub mod help_pinned;
pub mod help_popup;
pub mod hyperlink;
pub mod inline_commit_selector;
pub mod pr_info_panel;
pub mod row_height;
pub mod selector;
pub mod status_bar;
pub mod styles;
pub mod submit_modals;
pub mod summary_popup;
pub mod text_utils;
pub mod theme_picker;

pub use app_layout::render;

/// Renders a frame for the terminal: [`render`], then the OSC 8 links its
/// spans asked for (see [`hyperlink`]). Tests call [`render`] and see plain
/// cell symbols.
pub fn draw(frame: &mut ratatui::Frame, app: &mut crate::app::App) {
    render(frame, app);
    hyperlink::paint(frame.buffer_mut());
}
