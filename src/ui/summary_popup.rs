use std::path::{Path, PathBuf};

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::app::{App, SeenTarget, SummaryCommentTarget, SummaryScope};
use crate::forge::remote_comments::{RemoteCommentSide, RemoteReviewSummary, RemoteReviewThread};
use crate::forge::traits::PullRequestIssueComment;
use crate::model::{Comment, LineSide};
use crate::slug::short_sha;
use crate::ui::text_utils::wrap_spans;
use crate::ui::{hyperlink, styles};

/// What one summary entry shows.
enum EntryBody<'a> {
    /// A comment of the local review session: a draft, or one already
    /// submitted (All scope only).
    Local(&'a Comment),
    /// A remote review thread: the root comment and its replies.
    Thread(&'a RemoteReviewThread),
    /// A remote review summary (the body of a submitted PR review).
    ReviewSummary(&'a RemoteReviewSummary),
    /// A PR conversation comment.
    Conversation(&'a PullRequestIssueComment),
}

struct SummaryEntry<'a> {
    location: String,
    body: EntryBody<'a>,
    target: Option<SummaryCommentTarget>,
    /// The id `dd` deletes by; `None` for a read-only entry.
    delete_id: Option<String>,
    /// What `s` marks seen: a remote entry, or a local comment's thread.
    seen: Option<SeenTarget>,
    /// An entry with comments the reviewer has not marked seen.
    new: bool,
    /// A remote entry the diff does not draw because its author is hidden
    /// (`comment_authors`); listed muted with a `hidden` tag.
    hidden: bool,
    /// A local comment of a dismissed thread; listed (All scope only) muted
    /// with a `dismissed` tag, and `x` restores it.
    dismissed: bool,
}

struct SummaryRenderedLine {
    line: Line<'static>,
    comment_idx: Option<usize>,
}

impl SummaryRenderedLine {
    fn plain(line: Line<'static>) -> Self {
        Self {
            line,
            comment_idx: None,
        }
    }

    fn for_comment(line: Line<'static>, comment_idx: usize) -> Self {
        Self {
            line,
            comment_idx: Some(comment_idx),
        }
    }
}

struct SummaryContent {
    lines: Vec<SummaryRenderedLine>,
    comment_ranges: Vec<(usize, usize)>,
    targets: Vec<Option<SummaryCommentTarget>>,
    comment_ids: Vec<Option<String>>,
    seen_targets: Vec<Option<SeenTarget>>,
}

/// Render the summary view: every pending local draft, or with the All scope
/// every comment of the review, local and remote. Unlike the diff and comment
/// navigator, this intentionally ignores file-tree filters, collapsed reviewed
/// files and `:comments`: the summary is the place to read back through
/// comments that are out of sight, and its Enter jump reveals them.
pub fn render_summary(frame: &mut Frame, app: &mut App, area: Rect) {
    let scope = app.summary_state.scope;
    let entries = collect_entries(app, scope);
    let count = entries.len();
    let title = match scope {
        SummaryScope::Pending => format!(
            " Pending Comments ({count}) — a all, j/k select, dd delete, Enter to jump, Esc to return "
        ),
        SummaryScope::All => format!(
            " All Comments ({count}) — a new, s seen, x dismiss, j/k select, dd delete, Enter to jump, Esc to return "
        ),
        SummaryScope::New => format!(
            " New Comments ({count}) — a pending, s seen, j/k select, Enter to jump, Esc to return "
        ),
    };
    let block = Block::default()
        .title(title)
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .style(styles::panel_style(&app.theme))
        .border_style(styles::border_style(&app.theme, true));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let SummaryContent {
        lines,
        comment_ranges,
        targets,
        comment_ids,
        seen_targets,
    } = summary_lines(app, scope, &entries, inner.width as usize);
    drop(entries);

    // The summary replaces the diff renderer, so keep the shared view geometry
    // current for annotation wrapping and the subsequent Enter jump.
    app.diff_state.viewport_height = inner.height as usize;
    app.diff_inner_area = Some(inner);
    app.sync_viewport_width(inner.width as usize);

    app.update_summary_layout(
        comment_ranges,
        targets,
        comment_ids,
        seen_targets,
        lines.len(),
        inner.height as usize,
    );

    let can_scroll_up = app.summary_state.scroll_offset > 0;
    let can_scroll_down = app.summary_state.scroll_offset + app.summary_state.viewport_height
        < app.summary_state.total_lines;
    let selected_comment = app.summary_state.selected_comment;
    let selected_style = styles::selected_style(&app.theme);
    let visible_lines: Vec<Line> = lines
        .into_iter()
        .skip(app.summary_state.scroll_offset)
        .take(app.summary_state.viewport_height)
        .map(|rendered| {
            if rendered.comment_idx == Some(selected_comment) {
                rendered.line.style(selected_style)
            } else {
                rendered.line
            }
        })
        .collect();

    frame.render_widget(
        Paragraph::new(visible_lines).style(styles::panel_style(&app.theme)),
        inner,
    );

    let indicator_style = styles::help_indicator_style(&app.theme);
    if can_scroll_up {
        let indicator = Paragraph::new(Line::from(Span::styled("▲ more", indicator_style)));
        let rect = Rect {
            x: inner.x + inner.width.saturating_sub(8),
            y: inner.y,
            width: 7,
            height: 1,
        };
        // Drawn over the entries: a linked `@author` underneath would
        // otherwise make the indicator part of its link.
        hyperlink::clear_markers(frame.buffer_mut(), rect);
        frame.render_widget(indicator, rect);
    }
    if can_scroll_down {
        let indicator = Paragraph::new(Line::from(Span::styled("▼ more", indicator_style)));
        let rect = Rect {
            x: inner.x + inner.width.saturating_sub(8),
            y: inner.y + inner.height.saturating_sub(1),
            width: 7,
            height: 1,
        };
        hyperlink::clear_markers(frame.buffer_mut(), rect);
        frame.render_widget(indicator, rect);
    }
}

/// The entries of `scope`, in the order the diff shows them: review-level
/// comments first (remote review summaries, local review comments, remote
/// threads without a line, PR conversation comments), then each file by
/// path, its file comments before its line comments and threads by line.
///
/// A target is `None` only when nothing in the diff can show the comment:
/// its file or line is not in the diff, or the commit selection hides it.
/// A file hidden by a filter or collapsed as reviewed still gets a target,
/// because the jump reveals it.
///
/// The New scope is All narrowed to the entries the reviewer has not marked
/// seen: remote ones, and local comments by another author.
fn collect_entries(app: &App, scope: SummaryScope) -> Vec<SummaryEntry<'_>> {
    let mut entries = collect_scope_entries(app, scope != SummaryScope::Pending);
    if scope == SummaryScope::New {
        entries.retain(|entry| entry.new);
    }
    entries
}

fn collect_scope_entries(app: &App, all: bool) -> Vec<SummaryEntry<'_>> {
    let mut entries = Vec::new();

    if all {
        for (summary_idx, summary) in app.forge_review_summaries.iter().enumerate() {
            entries.push(SummaryEntry {
                location: "Review".to_string(),
                body: EntryBody::ReviewSummary(summary),
                target: Some(SummaryCommentTarget::RemoteSummary {
                    summary_id: summary.id.clone(),
                }),
                delete_id: None,
                seen: Some(SeenTarget::Summary(summary_idx)),
                new: app.remote_summary_is_new(summary),
                hidden: app.remote_display.comment_hidden(summary.author.as_deref()),
                dismissed: false,
            });
        }
    }

    for comment in &app.session.review_comments {
        push_local(
            app,
            &mut entries,
            all,
            "Review summary".to_string(),
            comment,
            app.comment_visible(comment)
                .then(|| SummaryCommentTarget::Review {
                    comment_id: comment.id.clone(),
                }),
        );
    }

    if all {
        for (thread_idx, thread) in app
            .forge_review_threads
            .iter()
            .enumerate()
            .filter(|(_, thread)| thread.line.is_none())
        {
            let location = if thread.path.is_empty() {
                "Review".to_string()
            } else {
                thread.path.clone()
            };
            entries.push(thread_entry(app, location, thread_idx, thread));
        }
        if let Some(info) = &app.pr_info {
            for (index, comment) in info.issue_comments.iter().enumerate() {
                entries.push(SummaryEntry {
                    location: "PR conversation".to_string(),
                    body: EntryBody::Conversation(comment),
                    target: Some(SummaryCommentTarget::IssueComment {
                        index,
                        url: comment.url.clone(),
                    }),
                    delete_id: None,
                    seen: Some(SeenTarget::IssueComment(index)),
                    new: app.issue_comment_is_new(comment),
                    hidden: app.remote_display.comment_hidden(comment.author.as_deref()),
                    dismissed: false,
                });
            }
        }
    }

    // Every path with a local comment or (All scope) an anchored thread,
    // sorted as the session's paths always have been.
    let mut paths: Vec<PathBuf> = app.session.files.keys().cloned().collect();
    if all {
        for thread in &app.forge_review_threads {
            if thread.line.is_some() {
                let path = PathBuf::from(&thread.path);
                if !app.session.files.contains_key(&path) {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    paths.dedup();

    for path in paths {
        let diff_file = app
            .diff_files
            .iter()
            .find(|file| file.display_path() == &path);
        let review = app.session.files.get(&path);

        if let Some(review) = review {
            for comment in &review.file_comments {
                push_local(
                    app,
                    &mut entries,
                    all,
                    path.to_string_lossy().into_owned(),
                    comment,
                    (diff_file.is_some() && app.comment_visible(comment)).then(|| {
                        SummaryCommentTarget::File {
                            path: path.clone(),
                            comment_id: comment.id.clone(),
                        }
                    }),
                );
            }
        }

        // Local line comments and anchored threads, merged by line; a local
        // comment goes before a thread on the same line.
        let mut line_entries: Vec<(u32, SummaryEntry<'_>)> = Vec::new();
        if let Some(review) = review {
            let mut line_comments: Vec<_> = review.line_comments.iter().collect();
            line_comments.sort_by_key(|(line, _)| *line);
            for (line, comments) in line_comments {
                for comment in comments {
                    if !all && (comment.is_locked() || comment.dismissed) {
                        continue;
                    }
                    let side = comment.side.unwrap_or_default();
                    let line_is_visible =
                        diff_file.is_some_and(|file| file_has_line(file, *line, side));
                    let target = (line_is_visible && app.comment_visible(comment)).then(|| {
                        SummaryCommentTarget::Line {
                            path: path.clone(),
                            line: *line,
                            side,
                            comment_id: comment.id.clone(),
                        }
                    });
                    line_entries.push((
                        *line,
                        local_entry(app, line_location(&path, *line, comment), comment, target),
                    ));
                }
            }
        }
        if all {
            let path_str = path.to_string_lossy();
            for (thread_idx, thread) in app.forge_review_threads.iter().enumerate() {
                let Some(line) = thread.line else { continue };
                if thread.path != *path_str {
                    continue;
                }
                let mut entry =
                    thread_entry(app, thread_location(thread, line), thread_idx, thread);
                if diff_file.is_none() {
                    entry.target = None;
                }
                line_entries.push((line, entry));
            }
        }
        line_entries.sort_by_key(|(line, _)| *line);
        entries.extend(line_entries.into_iter().map(|(_, entry)| entry));
    }

    entries
}

fn push_local<'a>(
    app: &App,
    entries: &mut Vec<SummaryEntry<'a>>,
    all: bool,
    location: String,
    comment: &'a Comment,
    target: Option<SummaryCommentTarget>,
) {
    if all || (!comment.is_locked() && !comment.dismissed) {
        entries.push(local_entry(app, location, comment, target));
    }
}

fn local_entry<'a>(
    app: &App,
    location: String,
    comment: &'a Comment,
    target: Option<SummaryCommentTarget>,
) -> SummaryEntry<'a> {
    SummaryEntry {
        location,
        body: EntryBody::Local(comment),
        target,
        delete_id: (!comment.is_locked()).then(|| comment.id.clone()),
        seen: Some(SeenTarget::LocalThread(
            crate::model::thread::thread_root(comment).to_string(),
        )),
        new: app.local_comment_is_new(comment),
        hidden: false,
        dismissed: comment.dismissed,
    }
}

fn thread_entry<'a>(
    app: &App,
    location: String,
    thread_idx: usize,
    thread: &'a RemoteReviewThread,
) -> SummaryEntry<'a> {
    SummaryEntry {
        location,
        body: EntryBody::Thread(thread),
        target: Some(SummaryCommentTarget::RemoteThread {
            thread_id: thread.id.clone(),
        }),
        delete_id: None,
        seen: Some(SeenTarget::Thread(thread_idx)),
        new: app.remote_thread_is_new(thread),
        hidden: app.remote_display.thread_hidden(thread),
        dismissed: false,
    }
}

fn file_has_line(file: &crate::model::DiffFile, line: u32, side: LineSide) -> bool {
    file.hunks.iter().any(|hunk| {
        hunk.lines.iter().any(|diff_line| match side {
            LineSide::Old => diff_line.old_lineno == Some(line),
            LineSide::New => diff_line.new_lineno == Some(line),
        })
    })
}

fn line_location(path: &Path, line: u32, comment: &Comment) -> String {
    let range = comment
        .line_range
        .unwrap_or_else(|| crate::model::LineRange::single(line));
    let line = match (comment.side.unwrap_or_default(), range.is_single()) {
        (LineSide::Old, true) => format!("~{}", range.start),
        (LineSide::Old, false) => format!("~{}-~{}", range.start, range.end),
        (_, true) => range.start.to_string(),
        (_, false) => format!("{}-{}", range.start, range.end),
    };
    format!("{}:{line}", path.display())
}

fn thread_location(thread: &RemoteReviewThread, line: u32) -> String {
    match thread.side {
        RemoteCommentSide::Left => format!("{}:~{line}", thread.path),
        RemoteCommentSide::Right => format!("{}:{line}", thread.path),
    }
}

fn summary_lines(
    app: &App,
    scope: SummaryScope,
    entries: &[SummaryEntry<'_>],
    width: usize,
) -> SummaryContent {
    if entries.is_empty() {
        let empty = match scope {
            SummaryScope::Pending => "No pending comments.",
            SummaryScope::All => "No comments.",
            SummaryScope::New => "No new comments.",
        };
        return SummaryContent {
            lines: vec![SummaryRenderedLine::plain(Line::from(Span::styled(
                empty,
                styles::dim_style(&app.theme),
            )))],
            comment_ranges: Vec::new(),
            targets: Vec::new(),
            comment_ids: Vec::new(),
            seen_targets: Vec::new(),
        };
    }

    let mut lines = Vec::new();
    let mut comment_ranges = Vec::with_capacity(entries.len());
    let mut targets = Vec::with_capacity(entries.len());
    let mut comment_ids = Vec::with_capacity(entries.len());
    let mut seen_targets = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        let start_line = lines.len();
        // A resolved thread is muted, as in `:comments all`; an outdated one
        // stays at full weight because it may still need resolving.
        // So is an entry by a hidden author, which the diff does not draw.
        let muted = entry.hidden
            || entry.dismissed
            || matches!(entry.body, EntryBody::Thread(thread) if thread.is_resolved);
        let dim = styles::dim_style(&app.theme);
        let mut header = vec![Span::styled(
            format!("{}. ", idx + 1),
            if muted {
                dim
            } else {
                Style::default()
                    .fg(app.theme.fg_secondary)
                    .add_modifier(Modifier::BOLD)
            },
        )];
        if let EntryBody::Local(comment) = entry.body {
            let label = app.comment_type_label(&comment.comment_type);
            if !label.is_empty() {
                header.push(Span::styled(
                    format!("[{label}] "),
                    styles::comment_type_style(
                        &app.theme,
                        app.comment_type_color(&comment.comment_type),
                    ),
                ));
            }
        }
        let location_style = if muted {
            dim
        } else if entry.target.is_some() {
            Style::default()
                .fg(app.theme.comment_note)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(app.theme.fg_primary)
                .add_modifier(Modifier::BOLD)
        };
        header.push(Span::styled(entry.location.clone(), location_style));
        for (meta, url) in entry_meta(app, &entry.body) {
            header.push(Span::styled(" · ", dim));
            header.push(Span::styled(meta, hyperlink::maybe_link_style(dim, url)));
        }
        if entry.hidden {
            header.push(Span::styled(" · hidden", dim));
        }
        if entry.dismissed {
            header.push(Span::styled(" · dismissed", dim));
        }
        if entry.new {
            header.push(Span::styled(
                " · new",
                Style::default()
                    .fg(app.theme.diff_hunk_header)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        push_wrapped_header(&mut lines, header, width, idx);
        let body_style = if muted { dim } else { Style::default() };
        match entry.body {
            EntryBody::Local(comment) => {
                push_comment_body(&mut lines, &comment.content, width, idx, 2, body_style);
            }
            EntryBody::Thread(thread) => {
                // In a thread the diff draws only in part, each comment by a
                // hidden author gets a dimmed `· hidden` header, the root
                // included; a wholly hidden entry is dimmed already.
                let partly_hidden = !entry.hidden;
                for (reply_idx, comment) in thread.comments.iter().enumerate() {
                    let author = comment.author.as_deref().unwrap_or("unknown");
                    let comment_hidden = partly_hidden
                        && app.remote_display.comment_hidden(comment.author.as_deref());
                    let tag = if comment_hidden { " · hidden" } else { "" };
                    if reply_idx > 0 {
                        lines.push(SummaryRenderedLine::for_comment(
                            Line::from(vec![
                                Span::styled(
                                    format!("  ↳ @{author}"),
                                    hyperlink::link_style(dim, &comment.url),
                                ),
                                Span::styled(tag, dim),
                            ]),
                            idx,
                        ));
                    } else if comment_hidden {
                        lines.push(SummaryRenderedLine::for_comment(
                            Line::from(vec![Span::styled(format!("  @{author}{tag}"), dim)]),
                            idx,
                        ));
                    }
                    let indent = if reply_idx > 0 { 4 } else { 2 };
                    let style = if comment_hidden { dim } else { body_style };
                    push_comment_body(&mut lines, &comment.body, width, idx, indent, style);
                }
            }
            EntryBody::ReviewSummary(summary) => {
                push_comment_body(&mut lines, &summary.body, width, idx, 2, body_style);
            }
            EntryBody::Conversation(comment) => {
                push_comment_body(&mut lines, &comment.body, width, idx, 2, body_style);
            }
        }
        comment_ranges.push((start_line, lines.len()));
        targets.push(entry.target.clone());
        comment_ids.push(entry.delete_id.clone());
        seen_targets.push(entry.seen.clone());
        lines.push(SummaryRenderedLine::plain(Line::default()));
    }
    SummaryContent {
        lines,
        comment_ranges,
        targets,
        comment_ids,
        seen_targets,
    }
}

/// The ` · `-separated details after an entry's location: who wrote it and
/// what state it is in. A remote author links to the comment on the forge.
fn entry_meta<'a>(app: &App, body: &EntryBody<'a>) -> Vec<(String, Option<&'a str>)> {
    let mut meta = Vec::new();
    match body {
        EntryBody::Local(comment) => {
            if comment.author != app.username {
                meta.push((format!("@{}", comment.author), None));
            }
            if let Some(commit_id) = comment.commit_id.as_deref() {
                meta.push((format!("commit {}", short_sha(commit_id)), None));
            }
            if comment.is_locked() {
                meta.push(("submitted".to_string(), None));
            }
        }
        EntryBody::Thread(thread) => {
            // The author the diff shows on the box: the first comment not by
            // a hidden author, else the root.
            let shown = app.remote_display.first_drawn(thread).or(thread.root());
            if let Some(comment) = shown
                && let Some(author) = comment.author.as_deref()
            {
                meta.push((format!("@{author}"), Some(comment.url.as_str())));
            }
            if thread.is_resolved {
                meta.push(("resolved".to_string(), None));
            }
            if thread.is_outdated {
                meta.push(("outdated".to_string(), None));
            }
            if thread.comments.iter().any(|comment| comment.is_draft) {
                meta.push(("draft".to_string(), None));
            }
            match thread.comments.len().saturating_sub(1) {
                0 => {}
                1 => meta.push(("1 reply".to_string(), None)),
                n => meta.push((format!("{n} replies"), None)),
            }
        }
        EntryBody::ReviewSummary(summary) => {
            if let Some(author) = summary.author.as_deref() {
                meta.push((format!("@{author}"), Some(summary.url.as_str())));
            }
            if let Some(state) = summary.state.badge_label() {
                meta.push((state.to_string(), None));
            }
        }
        EntryBody::Conversation(comment) => {
            if let Some(author) = comment.author.as_deref() {
                meta.push((format!("@{author}"), comment.url.as_deref()));
            }
        }
    }
    meta
}

fn push_comment_body(
    lines: &mut Vec<SummaryRenderedLine>,
    content: &str,
    width: usize,
    comment_idx: usize,
    indent: usize,
    style: Style,
) {
    let body_width = width.saturating_sub(indent).max(1);
    let pad = " ".repeat(indent);
    for source_line in content.split('\n') {
        let body = [Span::styled(source_line.to_string(), style)];
        for mut row in wrap_spans(&body, body_width) {
            let mut spans = vec![Span::raw(pad.clone())];
            spans.append(&mut row);
            lines.push(SummaryRenderedLine::for_comment(
                Line::from(spans),
                comment_idx,
            ));
        }
    }
}

fn push_wrapped_header(
    lines: &mut Vec<SummaryRenderedLine>,
    spans: Vec<Span<'static>>,
    width: usize,
    comment_idx: usize,
) {
    for row in wrap_spans(&spans, width.max(1)) {
        lines.push(SummaryRenderedLine::for_comment(
            Line::from(row),
            comment_idx,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};

    use crate::app::{AnnotatedLine, DiffSource, DiffViewMode, FocusedPanel, InputMode};
    use crate::error::{Result as TuicrResult, TuicrError};
    use crate::handler::{handle_mouse_event, handle_summary_action};
    use crate::input::Action;
    use crate::model::comment::CommentLifecycleState;
    use crate::model::review::FileReview;
    use crate::model::{
        CommentType, DiffFile, DiffHunk, DiffLine, FileStatus, LineOrigin, LineRange,
        ReviewSession, SessionDiffSource,
    };
    use crate::syntax::SyntaxHighlighter;
    use crate::theme::Theme;
    use crate::vcs::traits::{CommitInfo, VcsBackend, VcsChangeStatus, VcsInfo, VcsType};

    struct SnapshotVcs {
        info: VcsInfo,
    }

    impl VcsBackend for SnapshotVcs {
        fn info(&self) -> &VcsInfo {
            &self.info
        }

        fn get_working_tree_diff(&self, _h: &SyntaxHighlighter) -> TuicrResult<Vec<DiffFile>> {
            Err(TuicrError::NoChanges)
        }

        fn fetch_context_lines(
            &self,
            _path: &Path,
            _status: FileStatus,
            _ref_commit: Option<&str>,
            _start: u32,
            _end: u32,
        ) -> TuicrResult<Vec<DiffLine>> {
            Ok(Vec::new())
        }

        fn get_change_status(&self) -> TuicrResult<VcsChangeStatus> {
            Ok(VcsChangeStatus {
                staged: false,
                unstaged: false,
            })
        }

        fn file_line_count(
            &self,
            _path: &Path,
            _status: FileStatus,
            _ref_commit: Option<&str>,
        ) -> TuicrResult<u32> {
            Ok(0)
        }
    }

    fn make_app_with_files(diff_files: Vec<DiffFile>) -> App {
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
            Box::new(SnapshotVcs { info: info.clone() }),
            info,
            Theme::dark(),
            None,
            false,
            diff_files,
            session,
            DiffSource::WorkingTree,
            InputMode::Summary,
            Vec::new(),
            None,
            None,
        )
        .expect("build app")
    }

    fn make_app() -> App {
        make_app_with_files(Vec::new())
    }

    fn make_hunk(start: u32, count: u32) -> DiffHunk {
        let lines = (0..count)
            .map(|offset| DiffLine {
                origin: LineOrigin::Context,
                content: format!("line {}", start + offset),
                old_lineno: Some(start + offset),
                new_lineno: Some(start + offset),
                raw_content: None,
                highlighted_spans: None,
                stage: None,
            })
            .collect();
        DiffHunk {
            header: format!("@@ -{start},{count} +{start},{count} @@"),
            lines,
            old_start: start,
            old_count: count,
            new_start: start,
            new_count: count,
        }
    }

    fn make_file(path: &str, hunks: Vec<DiffHunk>) -> DiffFile {
        let content_hash = DiffFile::compute_content_hash(&hunks);
        DiffFile {
            old_path: None,
            new_path: Some(PathBuf::from(path)),
            status: FileStatus::Modified,
            hunks,
            is_binary: false,
            is_too_large: false,
            is_commit_message: false,
            content_hash,
        }
    }

    fn app_with_line_comments(contents: &[&str]) -> (App, PathBuf, Vec<String>) {
        let path = PathBuf::from("src/app/mod.rs");
        let mut app = make_app_with_files(vec![make_file(
            path.to_str().expect("test path"),
            vec![make_hunk(1482, 2)],
        )]);
        let comments: Vec<_> = contents
            .iter()
            .map(|content| {
                Comment::new(
                    (*content).to_string(),
                    CommentType::from_id("note"),
                    Some(LineSide::New),
                )
            })
            .collect();
        let ids = comments.iter().map(|comment| comment.id.clone()).collect();
        app.session
            .files
            .get_mut(&path)
            .expect("registered review file")
            .line_comments
            .insert(1482, comments);
        app.rebuild_annotations();
        (app, path, ids)
    }

    fn draw_summary(app: &mut App, width: u16, height: u16) -> Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| render_summary(frame, app, frame.area()))
            .expect("draw summary");
        terminal.backend().buffer().clone()
    }

    fn draw_app(app: &mut App, width: u16, height: u16) -> Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| crate::ui::render(frame, app))
            .expect("draw app");
        terminal.backend().buffer().clone()
    }

    fn buffer_text(buffer: &Buffer) -> String {
        let mut output = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                output.push_str(buffer[(x, y)].symbol());
            }
            output.push('\n');
        }
        output
    }

    fn find_text_cell(buffer: &Buffer, needle: &str) -> (u16, u16) {
        let symbols: Vec<String> = needle.chars().map(|ch| ch.to_string()).collect();
        for y in buffer.area.y..buffer.area.y + buffer.area.height {
            for x in buffer.area.x..buffer.area.x + buffer.area.width {
                if x as usize + symbols.len() > (buffer.area.x + buffer.area.width) as usize {
                    break;
                }
                if symbols
                    .iter()
                    .enumerate()
                    .all(|(offset, symbol)| buffer[(x + offset as u16, y)].symbol() == symbol)
                {
                    return (x, y);
                }
            }
        }
        panic!("could not find {needle:?} in rendered buffer");
    }

    fn assert_selected_comment_visible(app: &App) {
        let &(start, end) = app
            .summary_state
            .comment_ranges
            .get(app.summary_state.selected_comment)
            .expect("selected comment range");
        let viewport_height = app.summary_state.viewport_height;
        if end.saturating_sub(start) >= viewport_height {
            assert_eq!(app.summary_state.scroll_offset, start);
        } else {
            assert!(start >= app.summary_state.scroll_offset);
            assert!(end <= app.summary_state.scroll_offset + viewport_height);
        }
    }

    fn assert_selected_comment_intersects_viewport(app: &App) {
        let &(start, end) = app
            .summary_state
            .comment_ranges
            .get(app.summary_state.selected_comment)
            .expect("selected comment range");
        let viewport_start = app.summary_state.scroll_offset;
        let viewport_end = viewport_start + app.summary_state.viewport_height;
        assert!(end > viewport_start && start < viewport_end);
    }

    #[test]
    fn deletes_only_selected_orphan_and_preserves_saved_review_state() {
        for missing_file in [false, true] {
            for side in [LineSide::Old, LineSide::New] {
                let path = PathBuf::from("src/main.rs");
                let mut app = make_app_with_files(if missing_file {
                    vec![]
                } else {
                    vec![make_file("src/main.rs", vec![make_hunk(1, 20)])]
                });
                let mut review = FileReview::new(path.clone(), FileStatus::Modified, 0);
                review.mark_scope_reviewed();
                let comments: Vec<_> = (0..3)
                    .map(|_| {
                        Comment::new_with_range(
                            "same body".into(),
                            CommentType::from_id("note"),
                            Some(side),
                            LineRange::new(29, 31),
                        )
                    })
                    .collect();
                let ids: Vec<_> = comments.iter().map(|c| c.id.clone()).collect();
                review.line_comments.insert(29, comments);
                app.session.files.insert(path.clone(), review);
                let saved = app.save_current_session_merging_external().unwrap();
                draw_summary(&mut app, 80, 12);
                assert_eq!(
                    app.summary_state.comment_ids,
                    ids.iter().cloned().map(Some).collect::<Vec<_>>()
                );
                assert!(app.summary_state.targets.iter().all(Option::is_none));
                app.summary_select_down(1);
                assert!(app.delete_selected_summary_comment());
                assert!(app.dirty);
                assert_eq!(app.input_mode, InputMode::Summary);
                assert!(app.session.find_comment_by_id(&ids[1]).is_none());
                for id in [&ids[0], &ids[2]] {
                    assert!(app.session.find_comment_by_id(id).is_some());
                }
                assert!(app.session.is_file_scope_reviewed(&path));
                draw_summary(&mut app, 80, 12);
                assert_eq!(app.summary_state.selected_comment, 1);
                assert_eq!(
                    app.summary_state.comment_ids,
                    vec![Some(ids[0].clone()), Some(ids[2].clone())]
                );
                assert_selected_comment_visible(&app);
                // Deletion affects memory immediately, not the saved session until :w.
                let on_disk = crate::persistence::storage::load_session(&saved).unwrap();
                assert!(on_disk.find_comment_by_id(&ids[1]).is_some());
                app.save_current_session_merging_external().unwrap();
                let loaded = crate::persistence::storage::load_session(&saved).unwrap();
                assert!(loaded.find_comment_by_id(&ids[1]).is_none());
                assert!(loaded.find_comment_by_id(&ids[0]).is_some());
                assert!(loaded.find_comment_by_id(&ids[2]).is_some());
                assert!(loaded.is_file_scope_reviewed(&path));
                // Delete the last item, then the final remaining item, with a render between inputs.
                assert!(app.delete_selected_summary_comment());
                draw_summary(&mut app, 80, 12);
                assert_eq!(app.summary_state.selected_comment, 0);
                assert!(app.delete_selected_summary_comment());
                let text = buffer_text(&draw_summary(&mut app, 80, 12));
                assert!(text.contains("No pending comments."));
                assert_eq!(app.summary_state.scroll_offset, 0);
                assert!(!app.delete_selected_summary_comment());
                app.save_current_session_merging_external().unwrap();
                let loaded = crate::persistence::storage::load_session(&saved).unwrap();
                assert!(!loaded.has_comments());
                assert!(loaded.is_file_scope_reviewed(&path));
            }
        }
    }

    #[test]
    fn summary_deletion_rechecks_stale_and_locked_ids_without_cursor_fallback() {
        for lifecycle in [
            None,
            Some(CommentLifecycleState::PushedDraft),
            Some(CommentLifecycleState::Submitted),
        ] {
            let (mut app, path, ids) = app_with_line_comments(&["selected", "keep"]);
            draw_summary(&mut app, 80, 12);
            let comments = app
                .session
                .files
                .get_mut(&path)
                .unwrap()
                .line_comments
                .get_mut(&1482)
                .unwrap();
            if let Some(lifecycle) = lifecycle {
                comments[0].lifecycle_state = lifecycle;
            } else {
                comments.remove(0);
            }
            let before = serde_json::to_value(&app.session).unwrap();
            app.dirty = false;
            assert!(!app.delete_selected_summary_comment());
            assert!(!app.dirty);
            assert_eq!(serde_json::to_value(&app.session).unwrap(), before);
            assert!(app.session.find_comment_by_id(&ids[1]).is_some());
            app.summary_state.selected_comment = usize::MAX;
            assert!(!app.delete_selected_summary_comment());
        }
    }

    #[test]
    fn summary_deletes_review_and_unmapped_file_comments_and_updates_export() {
        let mut app = make_app();
        let review_comment = Comment::new(
            "REVIEW_DELETE_MARKER".into(),
            CommentType::from_id("note"),
            None,
        );
        let review_id = review_comment.id.clone();
        app.session.review_comments.push(review_comment);
        let path = PathBuf::from("missing.rs");
        let mut file = FileReview::new(path.clone(), FileStatus::Modified, 0);
        let file_comment = Comment::new(
            "FILE_KEEP_MARKER".into(),
            CommentType::from_id("note"),
            None,
        );
        let file_id = file_comment.id.clone();
        file.file_comments.push(file_comment);
        app.session.files.insert(path, file);
        draw_summary(&mut app, 80, 12);
        assert_eq!(
            app.summary_state.comment_ids,
            vec![Some(review_id.clone()), Some(file_id.clone())]
        );
        assert!(app.delete_selected_summary_comment());
        let exported = crate::output::markdown::generate_export_content(
            &app.session,
            &app.diff_source,
            &app.comment_types,
            &app.export,
            &app.forge_review_threads,
            None,
            &app.export_diff(),
        )
        .unwrap();
        assert!(!exported.contains("REVIEW_DELETE_MARKER"));
        assert!(exported.contains("FILE_KEEP_MARKER"));
        draw_summary(&mut app, 80, 12);
        assert_eq!(app.summary_state.targets, vec![None]);
        assert!(app.delete_selected_summary_comment());
        assert!(!app.session.has_comments());
        app.exit_summary_mode();
        assert!(app.summary_state.comment_ids.is_empty());
        app.enter_summary_mode();
        assert!(!app.delete_selected_summary_comment());
    }

    #[test]
    fn renders_empty_state() {
        let mut app = make_app();

        let text = buffer_text(&draw_summary(&mut app, 100, 24));

        assert!(text.contains("Pending Comments (0)"));
        assert!(text.contains("No pending comments."));
        assert_eq!(app.summary_state.selected_comment, 0);
        assert!(app.summary_state.comment_ranges.is_empty());
        assert!(app.summary_state.targets.is_empty());

        handle_summary_action(&mut app, Action::CursorDown(1));
        handle_summary_action(&mut app, Action::CursorUp(1));
        handle_summary_action(&mut app, Action::SubmitInput);
        assert_eq!(app.input_mode, InputMode::Summary);
        assert_eq!(app.summary_state.scroll_offset, 0);
    }

    #[test]
    fn summary_replaces_diff_pane_and_preserves_open_file_sidebar() {
        let (mut app, _path, _ids) = app_with_line_comments(&["pending note"]);
        app.show_file_list = true;
        app.diff_state.max_content_width = usize::MAX;
        app.diff_row_to_annotation = vec![usize::MAX];

        let buffer = draw_app(&mut app, 120, 30);
        let text = buffer_text(&buffer);

        let sidebar = app.file_list_area.expect("file sidebar stays open");
        let diff_width = 120 - sidebar.width;
        assert_eq!(
            app.diff_area,
            Some(Rect::new(sidebar.right(), 1, diff_width, 28))
        );
        assert_eq!(
            app.diff_inner_area,
            Some(Rect::new(sidebar.right() + 1, 2, diff_width - 2, 26))
        );
        assert_eq!(app.summary_state.viewport_height, 26);
        let (files_x, files_y) = find_text_cell(&buffer, "Files");
        assert!(files_x < sidebar.right());
        assert_eq!(files_y, 1);
        let (summary_x, summary_y) = find_text_cell(&buffer, "Pending Comments (1)");
        assert!(summary_x >= sidebar.right());
        assert_eq!(summary_y, 1);
        assert!(!text.contains("line 1483"));
        // These are normally rewritten by either diff renderer. Keeping them
        // proves the summary replaced the diff rather than covering it later.
        assert_eq!(app.diff_state.max_content_width, usize::MAX);
        assert_eq!(app.diff_row_to_annotation, vec![usize::MAX]);
    }

    #[test]
    fn summary_uses_entire_content_area_when_file_sidebar_is_hidden() {
        let mut app = make_app_with_files(vec![make_file("src/lib.rs", vec![make_hunk(42, 2)])]);
        app.show_file_list = false;
        app.session.review_comments.push(Comment::new(
            "x".repeat(90),
            CommentType::from_id("note"),
            None,
        ));

        let buffer = draw_app(&mut app, 100, 24);
        let text = buffer_text(&buffer);

        assert_eq!(app.file_list_area, None);
        assert_eq!(app.diff_area, Some(Rect::new(0, 1, 100, 22)));
        assert_eq!(app.diff_inner_area, Some(Rect::new(1, 2, 98, 20)));
        assert_eq!(app.diff_state.viewport_width, 98);
        assert_eq!(app.diff_state.viewport_height, 20);
        assert_eq!(app.summary_state.viewport_height, 20);
        let (_, summary_y) = find_text_cell(&buffer, "Pending Comments (1)");
        assert_eq!(summary_y, 1);
        assert_eq!(app.summary_state.comment_ranges[0], (0, 2));
        assert!(!text.contains("line 43"));
    }

    #[test]
    fn summary_replaces_inline_commit_selector() {
        let mut app = make_app();
        app.show_file_list = false;
        app.show_commit_selector = true;
        app.diff_source = DiffSource::CommitRange(vec!["aaa".to_string(), "bbb".to_string()]);
        app.review_commits = ["aaa", "bbb"]
            .into_iter()
            .map(|id| CommitInfo {
                id: id.to_string(),
                short_id: id.to_string(),
                branch_name: None,
                summary: format!("commit {id}"),
                body: None,
                author: "tester".to_string(),
                time: chrono::Utc::now(),
            })
            .collect();
        app.commit_list_inner_area = Some(Rect::new(1, 2, 10, 3));

        let buffer = draw_app(&mut app, 100, 24);
        let text = buffer_text(&buffer);

        assert!(app.has_inline_commit_selector());
        assert_eq!(app.commit_list_inner_area, None);
        assert_eq!(app.diff_area, Some(Rect::new(0, 1, 100, 22)));
        let (_, summary_y) = find_text_cell(&buffer, "Pending Comments (0)");
        assert_eq!(summary_y, 1);
        assert!(!text.contains("Commits"));
        assert!(!text.contains("commit aaa"));
    }

    #[test]
    fn renders_all_pending_buckets_in_deterministic_order_and_skips_locked_comments() {
        let mut app = make_app();
        app.session.review_comments.push(Comment::new(
            "overall review".to_string(),
            CommentType::from_id("praise"),
            None,
        ));

        let mut z_review = FileReview::new(PathBuf::from("z.rs"), FileStatus::Modified, 0);
        z_review.file_comments.push(Comment::new(
            "file note".to_string(),
            CommentType::from_id("note"),
            None,
        ));
        app.session.files.insert(PathBuf::from("z.rs"), z_review);

        let mut a_review = FileReview::new(PathBuf::from("a.rs"), FileStatus::Modified, 0);
        let mut range = Comment::new_with_range(
            "old range".to_string(),
            CommentType::from_id("issue"),
            Some(LineSide::Old),
            LineRange::new(10, 12),
        );
        range.commit_id = Some("0123456789abcdef".to_string());
        a_review.line_comments.insert(10, vec![range]);
        let mut locked = Comment::new(
            "already pushed".to_string(),
            CommentType::from_id("suggestion"),
            Some(LineSide::New),
        );
        locked.lifecycle_state = CommentLifecycleState::PushedDraft;
        a_review.line_comments.insert(5, vec![locked]);
        app.session.files.insert(PathBuf::from("a.rs"), a_review);

        let text = buffer_text(&draw_summary(&mut app, 120, 30));

        assert!(text.contains("Pending Comments (3)"), "popup: {text}");
        assert!(text.contains("[PRAISE] Review summary"));
        assert!(text.contains("[ISSUE] a.rs:~10-~12 · commit 0123456"));
        assert!(text.contains("[NOTE] z.rs"));
        assert!(!text.contains("already pushed"));
        let review_pos = text.find("overall review").expect("review comment");
        let line_pos = text.find("old range").expect("line comment");
        let file_pos = text.find("file note").expect("file comment");
        assert!(
            review_pos < line_pos && line_pos < file_pos,
            "popup: {text}"
        );
    }

    #[test]
    fn updates_scroll_metrics_and_renders_more_indicator() {
        let mut app = make_app();
        for idx in 0..20 {
            app.session.review_comments.push(Comment::new(
                format!("comment {idx}"),
                CommentType::from_id("note"),
                None,
            ));
        }

        let text = buffer_text(&draw_summary(&mut app, 80, 12));

        assert!(app.summary_state.total_lines > app.summary_state.viewport_height);
        assert!(text.contains("▼ more"));
    }

    #[test]
    fn opening_summary_selects_and_highlights_first_comment() {
        let (mut app, _path, _ids) = app_with_line_comments(&["first body", "second body"]);
        app.summary_state.selected_comment = 1;
        app.summary_state.scroll_offset = usize::MAX;

        app.enter_summary_mode();
        let buffer = draw_summary(&mut app, 120, 30);

        assert_eq!(app.summary_state.selected_comment, 0);
        assert_eq!(app.summary_state.scroll_offset, 0);
        assert_eq!(app.summary_state.targets.len(), 2);
        let first = find_text_cell(&buffer, "first body");
        let second = find_text_cell(&buffer, "second body");
        assert_eq!(buffer[first].bg, app.theme.bg_highlight);
        assert_ne!(buffer[second].bg, app.theme.bg_highlight);
    }

    #[test]
    fn j_and_k_select_comments_and_scroll_variable_height_entries_into_view() {
        let mut app = make_app();
        for content in [
            "first line\nsecond line\nthird line\nfourth line".to_string(),
            "short second".to_string(),
            "a wrapped third comment ".repeat(12),
            "last comment".to_string(),
        ] {
            app.session.review_comments.push(Comment::new(
                content,
                CommentType::from_id("note"),
                None,
            ));
        }
        app.enter_summary_mode();
        draw_summary(&mut app, 70, 12);
        assert_eq!(app.summary_state.selected_comment, 0);
        assert!(app.summary_state.comment_ranges[0].1 - app.summary_state.comment_ranges[0].0 > 2);

        for expected in 1..app.summary_state.comment_ranges.len() {
            handle_summary_action(&mut app, Action::CursorDown(1));
            assert_eq!(app.summary_state.selected_comment, expected);
            assert_selected_comment_visible(&app);
            draw_summary(&mut app, 70, 12);
        }
        assert!(app.summary_state.scroll_offset > 0);
        handle_summary_action(&mut app, Action::CursorDown(1));
        assert_eq!(app.summary_state.selected_comment, 3);

        for expected in (0..3).rev() {
            handle_summary_action(&mut app, Action::CursorUp(1));
            assert_eq!(app.summary_state.selected_comment, expected);
            assert_selected_comment_visible(&app);
            draw_summary(&mut app, 70, 12);
        }
        assert_eq!(app.summary_state.scroll_offset, 0);
        handle_summary_action(&mut app, Action::CursorUp(1));
        assert_eq!(app.summary_state.selected_comment, 0);
    }

    #[test]
    fn page_wheel_and_top_bottom_navigation_keep_a_visible_selection() {
        let mut app = make_app();
        for idx in 0..8 {
            app.session.review_comments.push(Comment::new(
                format!("comment {idx}"),
                CommentType::from_id("note"),
                None,
            ));
        }
        app.enter_summary_mode();
        draw_summary(&mut app, 70, 12);

        handle_summary_action(&mut app, Action::PageDown);
        assert!(app.summary_state.selected_comment > 0);
        assert_selected_comment_intersects_viewport(&app);

        let after_page = app.summary_state.selected_comment;
        handle_summary_action(&mut app, Action::MouseScrollDown(3));
        assert!(app.summary_state.selected_comment >= after_page);
        assert_selected_comment_intersects_viewport(&app);

        handle_summary_action(&mut app, Action::PageUp);
        assert_selected_comment_intersects_viewport(&app);

        handle_summary_action(&mut app, Action::GoToTop);
        handle_summary_action(&mut app, Action::CursorDown(2));
        assert_eq!(app.summary_state.selected_comment, 2);
        handle_summary_action(&mut app, Action::MouseScrollDown(1));
        assert_eq!(app.summary_state.selected_comment, 2);
        assert_selected_comment_intersects_viewport(&app);

        handle_summary_action(&mut app, Action::GoToBottom);
        assert_eq!(app.summary_state.selected_comment, 7);
        assert_selected_comment_visible(&app);

        handle_summary_action(&mut app, Action::GoToTop);
        assert_eq!(app.summary_state.selected_comment, 0);
        assert_selected_comment_visible(&app);
    }

    #[test]
    fn enter_on_second_comment_at_same_line_jumps_to_exact_comment() {
        let (mut app, _path, ids) = app_with_line_comments(&["first", "second"]);
        // Simulate a resize while the summary is open. The summary renderer
        // must refresh annotation wrapping even though the diff is not drawn.
        app.diff_state.viewport_width = 13;
        app.rebuild_annotations();
        draw_summary(&mut app, 120, 30);
        assert_eq!(app.diff_state.viewport_width, 118);
        handle_summary_action(&mut app, Action::CursorDown(1));
        assert!(matches!(
            app.summary_state.targets.get(1),
            Some(Some(SummaryCommentTarget::Line { comment_id, .. })) if comment_id == &ids[1]
        ));

        handle_summary_action(&mut app, Action::SubmitInput);

        assert_eq!(app.input_mode, InputMode::Normal);
        assert_eq!(app.focused_panel, FocusedPanel::Diff);
        assert!(matches!(
            app.line_annotations.get(app.diff_state.cursor_line),
            Some(AnnotatedLine::LineComment {
                file_idx: 0,
                line: 1482,
                side: LineSide::New,
                comment_idx: 1,
            })
        ));
    }

    #[test]
    fn enter_on_comment_in_reviewed_file_and_hunk_reveals_without_clearing_marks() {
        for diff_view_mode in [DiffViewMode::Unified, DiffViewMode::SideBySide] {
            for file_reviewed in [false, true] {
                let (mut app, path, _ids) = app_with_line_comments(&["reviewed comment"]);
                app.diff_view_mode = diff_view_mode;
                // Continuous view: the file reads reviewed either way (its
                // only hunk is marked) and folds to its header. Single-file
                // view would show the opened file's `R` hunk in full.
                let hunk_key = app.diff_files[0]
                    .hunk_review_key(0)
                    .expect("hunk review key");
                {
                    let review = app
                        .session
                        .files
                        .get_mut(&path)
                        .expect("registered review file");
                    if file_reviewed {
                        review.mark_scope_reviewed();
                    }
                    review.reviewed_hunks.insert(hunk_key.clone());
                }
                app.rebuild_annotations();
                assert!(
                    !app.line_annotations
                        .iter()
                        .any(|annotation| matches!(annotation, AnnotatedLine::LineComment { .. }))
                );
                draw_summary(&mut app, 120, 30);

                handle_summary_action(&mut app, Action::SubmitInput);

                assert_eq!(app.input_mode, InputMode::Normal);
                assert!(!app.is_single_file_view);
                assert_eq!(app.session.is_file_scope_reviewed(&path), file_reviewed);
                assert!(app.session.is_hunk_reviewed(&path, &hunk_key));
                // The file's only hunk is marked, so it reads reviewed and
                // is revealed for the jump either way
                assert_eq!(app.revealed_reviewed_file.as_ref(), Some(&path));
                assert!(app.line_annotations.iter().any(|annotation| matches!(
                    annotation,
                    AnnotatedLine::FileHeader { file_idx: 0 }
                )));
                assert!(!app.line_annotations.iter().any(|annotation| matches!(
                    annotation,
                    AnnotatedLine::ReviewedBanner { file_idx: 0 }
                )));
                assert!(matches!(
                    app.line_annotations.get(app.diff_state.cursor_line),
                    Some(AnnotatedLine::LineComment {
                        file_idx: 0,
                        line: 1482,
                        side: LineSide::New,
                        comment_idx: 0,
                    })
                ));
                assert_eq!(app.line_annotations.len(), app.total_lines());
            }
        }
    }

    #[test]
    fn stale_target_failure_restores_view_state_and_hidden_comments_cannot_activate() {
        let (mut app, path, ids) = app_with_line_comments(&["scoped comment"]);
        let hunk_key = app.diff_files[0]
            .hunk_review_key(0)
            .expect("hunk review key");
        {
            let review = app
                .session
                .files
                .get_mut(&path)
                .expect("registered review file");
            review.mark_scope_reviewed();
            review.reviewed_hunks.insert(hunk_key.clone());
        }
        app.is_single_file_view = true;
        draw_summary(&mut app, 120, 30);
        assert!(matches!(
            app.summary_state.targets.first(),
            Some(Some(SummaryCommentTarget::Line { comment_id, .. })) if comment_id == &ids[0]
        ));

        app.session
            .files
            .get_mut(&path)
            .unwrap()
            .line_comments
            .get_mut(&1482)
            .unwrap()[0]
            .commit_id = Some("bbb".to_string());
        app.review_commits = vec![CommitInfo {
            id: "aaa".to_string(),
            short_id: "aaa".to_string(),
            branch_name: None,
            summary: "selected".to_string(),
            body: None,
            author: "tester".to_string(),
            time: chrono::Utc::now(),
        }];
        app.commit_selection_range = Some((0, 0));

        handle_summary_action(&mut app, Action::SubmitInput);

        assert_eq!(app.input_mode, InputMode::Summary);
        assert!(app.is_single_file_view);
        assert!(app.revealed_reviewed_file.is_none());
        assert!(app.revealed_reviewed_hunk.is_none());
        assert!(app.session.is_file_scope_reviewed(&path));
        assert!(app.session.is_hunk_reviewed(&path, &hunk_key));

        draw_summary(&mut app, 120, 30);
        assert!(matches!(app.summary_state.targets.first(), Some(None)));
        handle_summary_action(&mut app, Action::SubmitInput);
        assert_eq!(app.input_mode, InputMode::Summary);
        assert!(app.delete_selected_summary_comment());
        assert!(app.session.find_comment_by_id(&ids[0]).is_none());
        assert!(app.session.is_file_scope_reviewed(&path));
        assert!(app.session.is_hunk_reviewed(&path, &hunk_key));
    }

    #[test]
    fn left_click_on_summary_location_does_not_activate_comment() {
        let (mut app, _path, _ids) = app_with_line_comments(&["first"]);
        let buffer = draw_summary(&mut app, 120, 30);
        let (column, row) = find_text_cell(&buffer, "src/app/mod.rs:1482");
        let cursor_before = app.diff_state.cursor_line;
        let focus_before = app.focused_panel;

        handle_mouse_event(
            &mut app,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
        );

        assert_eq!(app.input_mode, InputMode::Summary);
        assert_eq!(app.summary_state.selected_comment, 0);
        assert_eq!(app.diff_state.cursor_line, cursor_before);
        assert_eq!(app.focused_panel, focus_before);
    }
}
