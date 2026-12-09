//! Remote review comment/thread models.
//!
//! These types carry existing GitHub review discussions into the App for
//! read-only display, filtering, and export. They are deliberately
//! source-of-truth-on-remote: we never mutate, reply to, or persist them
//! locally past the in-memory cache. The one thing kept is which comments the
//! reviewer has seen: `ReviewSession::seen_remote_comments` maps a comment id
//! to the [`body_fingerprint`] it had when it was marked seen.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::forge::traits::PullRequestIssueComment;

/// Fingerprint of a remote comment body for the seen map. An in-place edit
/// (a bot rewriting its walkthrough, say) changes it, so the comment reads as
/// new again; forges need not report an edit time for this to work.
pub fn body_fingerprint(body: &str) -> String {
    let mut hasher = crate::hash::Fnv1aHasher::new();
    hasher.write(body.as_bytes());
    format!("{:016x}", hasher.finish())
}

/// Which side of the diff a remote comment anchors to.
///
/// Mirrors GitHub's submission model: `RIGHT` is the head side (added/context
/// lines), `LEFT` is the base side (deleted lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteCommentSide {
    Right,
    Left,
}

impl RemoteCommentSide {
    pub fn parse(value: &str) -> Self {
        match value.to_ascii_uppercase().as_str() {
            "LEFT" => RemoteCommentSide::Left,
            _ => RemoteCommentSide::Right,
        }
    }
}

/// A single remote review comment, fetched from a forge.
///
/// Anchor fields (`path`, `line`, `side`) live on the parent
/// `RemoteReviewThread`, not on each comment, mirroring GitHub's GraphQL
/// schema where `PullRequestReviewComment` does not carry these directly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteReviewComment {
    /// Forge-assigned comment node ID (opaque string).
    pub id: String,
    /// Login/handle of the comment author, when available.
    pub author: Option<String>,
    /// Markdown body as written on the forge.
    pub body: String,
    pub created_at: Option<DateTime<Utc>>,
    /// For reply comments, the ID of the parent comment.
    pub in_reply_to: Option<String>,
    /// Permalink to the comment on the forge.
    pub url: String,
    /// An unpublished draft only its author can see — what `:submit draft`
    /// leaves behind on forges that store drafts per comment (Gerrit).
    #[serde(default)]
    pub is_draft: bool,
}

/// State of a remote review at submit time. GitHub exposes one of
/// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED`, `PENDING`;
/// we keep the same set so display chrome can mark approvals vs. blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteReviewState {
    Commented,
    Approved,
    ChangesRequested,
    Dismissed,
    Pending,
}

impl RemoteReviewState {
    pub fn parse(value: &str) -> Self {
        match value.to_ascii_uppercase().as_str() {
            "APPROVED" => RemoteReviewState::Approved,
            "CHANGES_REQUESTED" => RemoteReviewState::ChangesRequested,
            "DISMISSED" => RemoteReviewState::Dismissed,
            "PENDING" => RemoteReviewState::Pending,
            _ => RemoteReviewState::Commented,
        }
    }

    /// Short label for badge/header text (e.g. `[github @alice approved]`).
    pub fn badge_label(&self) -> Option<&'static str> {
        match self {
            RemoteReviewState::Commented => None,
            RemoteReviewState::Approved => Some("approved"),
            RemoteReviewState::ChangesRequested => Some("changes requested"),
            RemoteReviewState::Dismissed => Some("dismissed"),
            RemoteReviewState::Pending => Some("pending"),
        }
    }
}

/// A review-level summary comment, attached directly to a `PullRequestReview`.
///
/// Distinct from `RemoteReviewThread`: these have no file/line anchor and
/// carry the reviewer's summary text alongside the review state (approved /
/// changes requested / commented). They render in the top-of-diff review
/// area, parallel to local `session.review_comments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteReviewSummary {
    /// Forge-assigned review node ID.
    pub id: String,
    /// Login/handle of the reviewer, when available.
    pub author: Option<String>,
    /// Markdown body as submitted. Always non-empty by construction —
    /// fetchers drop reviews with empty bodies (e.g. bare approvals).
    pub body: String,
    pub state: RemoteReviewState,
    pub created_at: Option<DateTime<Utc>>,
    /// Permalink to the review on the forge.
    pub url: String,
}

/// A discussion thread on a forge — one root comment plus zero or more replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteReviewThread {
    /// Forge-assigned thread node ID.
    pub id: String,
    /// File path the thread anchors to.
    pub path: String,
    /// Anchor line on the chosen side. `None` for fully-outdated threads.
    pub line: Option<u32>,
    pub side: RemoteCommentSide,
    pub is_resolved: bool,
    pub is_outdated: bool,
    /// Root comment first, replies in posted order.
    pub comments: Vec<RemoteReviewComment>,
}

impl RemoteReviewThread {
    /// Per the spec, the default `:comments unresolved` view shows only
    /// threads that are neither resolved nor outdated. `:comments all`
    /// shows everything, and `:comments hide` shows nothing.
    pub fn is_active(&self) -> bool {
        !self.is_resolved && !self.is_outdated
    }

    /// The first comment is the thread root for display purposes.
    pub fn root(&self) -> Option<&RemoteReviewComment> {
        self.comments.first()
    }

    /// Iterator over reply comments (everything after the root).
    pub fn replies(&self) -> impl Iterator<Item = &RemoteReviewComment> {
        self.comments.iter().skip(1)
    }
}

/// User-controlled visibility for remote review comments in PR mode.
///
/// Persisted per-session so visibility survives reopen. Default is
/// `Unresolved` — see the spec section "Existing GitHub Comments".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrCommentsVisibility {
    /// Show only unresolved (and not outdated) threads. Default.
    #[default]
    Unresolved,
    /// Show all fetched threads, with muted styling for resolved/outdated.
    All,
    /// Show nothing.
    Hide,
}

impl PrCommentsVisibility {
    /// The visibility the `pr_comments_visibility` config value asks a new
    /// PR session to start with. `None` (unset or `unresolved`) keeps the
    /// session default.
    pub fn from_config(value: Option<&str>) -> Option<Self> {
        match value {
            Some("all") => Some(PrCommentsVisibility::All),
            Some("hide") => Some(PrCommentsVisibility::Hide),
            _ => None,
        }
    }

    /// Decide whether a thread should appear under this visibility setting.
    /// Returns:
    /// - `Some(false)` — render with normal styling
    /// - `Some(true)` — render with muted styling (resolved or outdated)
    /// - `None`       — do not render
    pub fn render_decision(&self, thread: &RemoteReviewThread) -> Option<bool> {
        match self {
            PrCommentsVisibility::Hide => None,
            PrCommentsVisibility::Unresolved => {
                if thread.is_active() {
                    Some(false)
                } else {
                    None
                }
            }
            PrCommentsVisibility::All => Some(!thread.is_active()),
        }
    }

    /// Short label for use in status bar / footer hints.
    pub fn label(&self) -> &'static str {
        match self {
            PrCommentsVisibility::Unresolved => "unresolved",
            PrCommentsVisibility::All => "all",
            PrCommentsVisibility::Hide => "hidden",
        }
    }
}

/// Filter a list of threads by the active visibility setting. Threads that
/// should not render are dropped; remaining ones keep their flags so the
/// renderer can decide on muted styling per-thread.
pub fn filter_threads(
    threads: &[RemoteReviewThread],
    visibility: PrCommentsVisibility,
) -> Vec<&RemoteReviewThread> {
    threads
        .iter()
        .filter(|t| visibility.render_decision(t).is_some())
        .collect()
}

/// How comments by one author are drawn, from the `comment_authors` config
/// table: folded to a short stub, or not drawn at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorDisplayMode {
    /// Fold the body to its first meaningful line and a `… N more lines`
    /// marker; `za` unfolds it for the session.
    Collapse,
    /// Do not draw the comment (`:set hiddenauthors` shows it for the
    /// session).
    Hide,
}

impl AuthorDisplayMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "collapse" => Some(Self::Collapse),
            "hide" => Some(Self::Hide),
            _ => None,
        }
    }
}

const BOT_SUFFIX: &str = "[bot]";

/// The login with surrounding whitespace and one trailing `[bot]` removed,
/// as written; matching is ASCII case-insensitive on top of this.
fn login_stem(login: &str) -> &str {
    let login = login.trim();
    let len = login.len();
    if len >= BOT_SUFFIX.len()
        && login.is_char_boundary(len - BOT_SUFFIX.len())
        && login[len - BOT_SUFFIX.len()..].eq_ignore_ascii_case(BOT_SUFFIX)
    {
        login[..len - BOT_SUFFIX.len()].trim_end()
    } else {
        login
    }
}

/// The form `comment_authors` keys are stored in: trimmed, ASCII-lowercased,
/// one trailing `[bot]` removed (`"CodeRabbitAI[bot]"` -> `"coderabbitai"`).
pub fn normalize_login(login: &str) -> String {
    login_stem(login).to_ascii_lowercase()
}

/// The rules in force when `comment_authors` is not configured:
/// CodeRabbit's comments fold.
pub fn default_comment_authors() -> BTreeMap<String, AuthorDisplayMode> {
    BTreeMap::from([("coderabbitai".to_string(), AuthorDisplayMode::Collapse)])
}

/// The key a comment's fold state is stored under: its forge id, else its
/// permalink. `None` when the forge reported neither, so the comment can
/// never be folded (and so never gets stuck folded).
pub fn comment_key<'a>(id: &'a str, url: &'a str) -> Option<&'a str> {
    [id, url].into_iter().find(|key| !key.is_empty())
}

/// Which list a folded comment belongs to. Forges number review comments,
/// review summaries and conversation comments independently (Gitea), so the
/// unfolded set keys on the surface as well as the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldSurface {
    Thread,
    Summary,
    Issue,
}

/// One remote comment as the display policy sees it: which list it is in,
/// the key its fold state is stored under, its author and its raw body.
/// Built only by the constructors below, so the renderers and `za` derive
/// the key the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldSubject<'a> {
    pub surface: FoldSurface,
    /// Never empty; `None` when the forge reported no id or permalink.
    pub key: Option<&'a str>,
    pub author: Option<&'a str>,
    pub body: &'a str,
}

impl<'a> FoldSubject<'a> {
    /// A review thread comment (root or reply).
    pub fn thread_comment(comment: &'a RemoteReviewComment) -> Self {
        Self {
            surface: FoldSurface::Thread,
            key: comment_key(&comment.id, &comment.url),
            author: comment.author.as_deref(),
            body: &comment.body,
        }
    }

    /// A review summary.
    pub fn summary(summary: &'a RemoteReviewSummary) -> Self {
        Self {
            surface: FoldSurface::Summary,
            key: comment_key(&summary.id, &summary.url),
            author: summary.author.as_deref(),
            body: &summary.body,
        }
    }

    /// A PR conversation comment.
    pub fn issue(comment: &'a PullRequestIssueComment) -> Self {
        Self {
            surface: FoldSurface::Issue,
            key: comment.seen_key().filter(|key| !key.is_empty()),
            author: comment.author.as_deref(),
            body: &comment.body,
        }
    }
}

/// Why a comment cannot fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldRefusal {
    /// Its author is not configured `collapse`.
    NotCollapsed,
    /// The forge reported no id or permalink to key the fold state on.
    NoKey,
    /// Under 3 lines: folding would save nothing.
    TooShort,
}

/// What one remote comment's body draws as under the display policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayBody<'a> {
    /// Every `\n`-split line of the raw body.
    Full(&'a str),
    /// The first meaningful line, then a `… N more lines` marker row.
    Folded { first: String, more: usize },
    /// Not drawn: no header, body or marker rows.
    Hidden,
}

impl<'a> DisplayBody<'a> {
    /// Body rows (header and footer rows excluded).
    pub fn rows(&self) -> usize {
        match self {
            DisplayBody::Full(body) => body.split('\n').count(),
            DisplayBody::Folded { .. } => 2,
            DisplayBody::Hidden => 0,
        }
    }

    /// The text of each body row, and whether it is the fold marker.
    pub fn row_texts(&self) -> Vec<(Cow<'a, str>, bool)> {
        match self {
            DisplayBody::Full(body) => body
                .split('\n')
                .map(|line| (Cow::Borrowed(line), false))
                .collect(),
            DisplayBody::Folded { first, more } => vec![
                (Cow::Owned(first.clone()), false),
                (Cow::Owned(fold_marker(*more)), true),
            ],
            DisplayBody::Hidden => Vec::new(),
        }
    }

    /// The body as one string, for renderers that wrap it themselves (PR
    /// conversation comments). `None` when hidden.
    pub fn as_text(&self) -> Option<Cow<'a, str>> {
        match self {
            DisplayBody::Full(body) => Some(Cow::Borrowed(body)),
            DisplayBody::Folded { first, more } => {
                Some(Cow::Owned(format!("{first}\n{}", fold_marker(*more))))
            }
            DisplayBody::Hidden => None,
        }
    }

    pub fn is_hidden(&self) -> bool {
        matches!(self, DisplayBody::Hidden)
    }
}

/// The second row of a folded comment.
pub fn fold_marker(more: usize) -> String {
    let noun = if more == 1 { "line" } else { "lines" };
    format!("… {more} more {noun} (za to unfold)")
}

/// The stub a folded body shows: `(first meaningful line, other lines)`,
/// where the other lines are every line of the body but the stub's, blank
/// and markup ones included. Trailing blank lines are not counted. `None`
/// when the body has fewer than 3 lines, so folding would save nothing.
///
/// Each line first loses its `<!-- ... -->` parts (also across lines) and
/// its leading `>` quote and `#` heading markers. A meaningful line is then
/// not blank and not markup only; these are skipped: lines that are only
/// HTML tags (`<picture>`, `<img ...>`, `<details>`, ...) or inline images
/// (`![..](..)`, `[![..](..)](..)`), badge lines that open with an HTML image
/// (`**<picture>…</picture> Major** · …`), severity label lines made only of
/// emphasized labels (`_⚠️ Potential issue_ | _🟠 Major_`; a lone label must
/// be italic and open with a symbol), and GitHub alert markers
/// (`> [!NOTE]`). Outside backtick code spans, the kept line loses its HTML
/// tags (known tag names only, so `Vec<u8>` survives), inline images,
/// `**`/`__`, and single `*`/`_` next to its ends or whitespace
/// (`snake_case` survives); code spans are kept as written. With nothing
/// meaningful the stub reads `(markup only)`. Lines are trimmed, so CRLF
/// bodies work.
pub fn fold_stub(body: &str) -> Option<(String, usize)> {
    if !long_enough_to_fold(body) {
        return None;
    }
    let body = body.trim_end();
    let more = body.split('\n').count() - 1;
    let mut in_html_comment = false;
    for raw in body.split('\n') {
        let without_comments = strip_html_comments(raw, &mut in_html_comment);
        if let Some(stub) = stub_line(&without_comments) {
            return Some((stub, more));
        }
    }
    Some(("(markup only)".to_string(), more))
}

/// Whether `body` has the 3 lines (trailing blank lines not counted) it
/// takes for a fold to save anything. [`fold_stub`] is `Some` exactly when
/// this holds.
fn long_enough_to_fold(body: &str) -> bool {
    body.trim_end().split('\n').nth(2).is_some()
}

/// One line's stub text (HTML comments already gone), or `None` when the
/// line is not meaningful. See [`fold_stub`].
fn stub_line(line: &str) -> Option<String> {
    let line = strip_block_markers(line);
    if line.is_empty() || is_alert_marker(line) || is_image_badge_line(line) {
        return None;
    }
    let spans: Vec<Span> = code_spans(line)
        .into_iter()
        .map(|span| {
            if span.code {
                span
            } else {
                Span {
                    text: strip_markdown_images(&strip_html_tags(&span.text)),
                    code: false,
                }
            }
        })
        .collect();
    if is_label_line(&spans) {
        return None;
    }
    let cleaned = strip_emphasis(&spans);
    let cleaned = strip_block_markers(&cleaned);
    (!cleaned.is_empty()).then(|| cleaned.to_string())
}

/// `line` trimmed, without leading `>` quote markers and a leading ATX
/// heading marker (`#`s followed by whitespace or nothing).
fn strip_block_markers(line: &str) -> &str {
    let mut line = line.trim();
    while let Some(rest) = line.strip_prefix('>')
        && rest
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '>')
    {
        line = rest.trim_start();
    }
    let hashes = line.len() - line.trim_start_matches('#').len();
    if hashes > 0
        && line[hashes..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
    {
        line = line[hashes..].trim_start();
    }
    line
}

/// A GitHub alert marker line: `[!NOTE]`, `[!WARNING]`, ... (its `>`
/// already stripped).
fn is_alert_marker(line: &str) -> bool {
    line.strip_prefix("[!")
        .and_then(|rest| rest.strip_suffix(']'))
        .is_some_and(|kind| !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphabetic()))
}

/// A line whose content, past leading emphasis markers, opens with an
/// inline `<picture>` or `<img>`: a badge (CodeRabbit's severity and
/// category label), not the comment's title.
fn is_image_badge_line(line: &str) -> bool {
    let content = line.trim_start_matches(|c: char| c.is_whitespace() || c == '*' || c == '_');
    ["<picture", "<img"].iter().any(|tag| {
        content
            .get(..tag.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(tag))
    })
}

/// A piece of a line: a backtick code span (backticks included) or the
/// text between code spans.
struct Span {
    text: String,
    code: bool,
}

/// `line` split into code spans and the text around them. A code span opens
/// with a run of backticks and closes with the next run of the same length;
/// a run that never closes is plain text.
fn code_spans(line: &str) -> Vec<Span> {
    fn run_len(text: &str) -> usize {
        text.len() - text.trim_start_matches('`').len()
    }
    let mut spans = Vec::new();
    let mut text = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let open = run_len(&rest[start..]);
        let body_start = start + open;
        let mut search = body_start;
        let mut close = None;
        while let Some(offset) = rest[search..].find('`') {
            let at = search + offset;
            let len = run_len(&rest[at..]);
            if len == open {
                close = Some(at + len);
                break;
            }
            search = at + len;
        }
        match close {
            Some(end) => {
                text.push_str(&rest[..start]);
                if !text.is_empty() {
                    spans.push(Span {
                        text: std::mem::take(&mut text),
                        code: false,
                    });
                }
                spans.push(Span {
                    text: rest[start..end].to_string(),
                    code: true,
                });
                rest = &rest[end..];
            }
            None => {
                text.push_str(&rest[..body_start]);
                rest = &rest[body_start..];
            }
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        spans.push(Span { text, code: false });
    }
    spans
}

/// `line` without its `<!-- ... -->` parts. `in_comment` carries an
/// unclosed comment over to the next line.
fn strip_html_comments(line: &str, in_comment: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = line;
    loop {
        if *in_comment {
            match rest.find("-->") {
                Some(end) => {
                    *in_comment = false;
                    rest = &rest[end + 3..];
                }
                None => return out,
            }
        }
        match rest.find("<!--") {
            Some(start) => {
                out.push_str(&rest[..start]);
                *in_comment = true;
                rest = &rest[start + 4..];
            }
            None => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

/// HTML elements bot comments use, space-separated, matched ignoring case.
/// Names with a `-` (custom elements such as GitHub's `<g-emoji>`) count
/// too.
const HTML_TAGS: &str = "\
    a abbr b blockquote br center cite code dd del details div dl dt em figcaption \
    figure font h1 h2 h3 h4 h5 h6 hr i img ins kbd li mark ol p picture pre q s samp \
    small source span strike strong sub summary sup table tbody td th thead tr tt u \
    ul var";

/// The byte length of the HTML tag `after` continues, `after` being the
/// text right after a `<`: an optional `/`, a known tag name followed by
/// whitespace, `>` or `/`, and everything up to the next `>`. `None` for
/// anything else, such as `a < b` or the generic in `Vec<u8>`.
fn html_tag_len(after: &str) -> Option<usize> {
    let name_part = after.strip_prefix('/').unwrap_or(after);
    let name_len = name_part
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(name_part.len());
    let name = &name_part[..name_len];
    let known = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && (name.contains('-')
            || HTML_TAGS
                .split_whitespace()
                .any(|tag| tag.eq_ignore_ascii_case(name)));
    let ends_name = name_part[name_len..]
        .chars()
        .next()
        .is_some_and(|c| c.is_whitespace() || c == '>' || c == '/');
    if !known || !ends_name {
        return None;
    }
    after.find('>').map(|end| end + 1)
}

/// `text` without HTML tags (see [`html_tag_len`]). Other `<` stay.
fn strip_html_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        match html_tag_len(after) {
            Some(len) => {
                out.push_str(&rest[..start]);
                rest = &after[len..];
            }
            None => {
                out.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The byte length of the `[..](..)` that `text` opens with, if it does.
fn markdown_link_len(text: &str) -> Option<usize> {
    let label_end = text.strip_prefix('[')?.find(']')? + 1;
    let target = text[label_end + 1..].strip_prefix('(')?;
    Some(label_end + 1 + 1 + target.find(')')? + 1)
}

/// `text` without inline markdown images (`![..](..)`) and badge links
/// (`[![..](..)](..)`).
fn strip_markdown_images(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("![") {
        let Some(image_len) = markdown_link_len(&rest[start + 1..]) else {
            out.push_str(&rest[..start + 2]);
            rest = &rest[start + 2..];
            continue;
        };
        let image_end = start + 1 + image_len;
        let badge_link_end = start
            .checked_sub(1)
            .filter(|&open| rest.as_bytes()[open] == b'[')
            .and_then(|_| rest[image_end..].strip_prefix(']'))
            .and_then(|after| after.strip_prefix('('))
            .and_then(|target| target.find(')'))
            .map(|close| image_end + 2 + close + 1);
        match badge_link_end {
            Some(end) => {
                out.push_str(&rest[..start - 1]);
                rest = &rest[end..];
            }
            None => {
                out.push_str(&rest[..start]);
                rest = &rest[image_end..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A severity label line: only emphasized labels separated by `|` or `·`,
/// as CodeRabbit opens inline comments with (`_⚠️ Potential issue_ |
/// _🟠 Major_`). A lone label counts only when italic and opening with a
/// symbol (`_🧹 Nitpick_`), so a bold or plain italic title is kept.
fn is_label_line(spans: &[Span]) -> bool {
    let [Span { text, code: false }] = spans else {
        return false;
    };
    let segments: Vec<&str> = text.trim().split(['|', '·']).map(str::trim).collect();
    let labels: Vec<Option<(&str, &str)>> = segments
        .iter()
        .map(|segment| {
            ["**", "__", "*", "_"].iter().find_map(|marker| {
                let inner = segment.strip_prefix(marker)?.strip_suffix(marker)?;
                let hugged = !inner.is_empty() && inner.trim() == inner;
                hugged.then_some((*marker, inner))
            })
        })
        .collect();
    match labels.as_slice() {
        [Some((marker, inner))] => {
            marker.len() == 1
                && inner
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_ascii() && !c.is_alphanumeric())
        }
        [_, _, ..] => labels.iter().all(Option::is_some),
        _ => false,
    }
}

/// The spans joined, with markdown emphasis markers outside code spans
/// dropped: every `**` and `__`, and a single `*` or `_` at either end of
/// the line or next to whitespace.
fn strip_emphasis(spans: &[Span]) -> String {
    let chars: Vec<(char, bool)> = spans
        .iter()
        .flat_map(|span| span.text.chars().map(move |c| (c, span.code)))
        .collect();
    let is_marker = |(c, code): (char, bool)| !code && (c == '*' || c == '_');
    let mut undoubled = Vec::with_capacity(chars.len());
    let mut idx = 0;
    while idx < chars.len() {
        let current = chars[idx];
        if is_marker(current) && chars.get(idx + 1) == Some(&current) {
            idx += 2;
            continue;
        }
        undoubled.push(current);
        idx += 1;
    }
    undoubled
        .iter()
        .enumerate()
        .filter(|&(idx, &current)| {
            if !is_marker(current) {
                return true;
            }
            let before = idx.checked_sub(1).map(|i| undoubled[i].0);
            let after = undoubled.get(idx + 1).map(|(c, _)| *c);
            !(before.is_none_or(char::is_whitespace) || after.is_none_or(char::is_whitespace))
        })
        .map(|(_, (c, _))| *c)
        .collect()
}

/// How remote comments are drawn: which authors fold or hide (from config),
/// which folded comments the reviewer unfolded, and whether hidden authors
/// are shown anyway. Every row counter and formatter of remote comments asks
/// this one value, so the annotation model and the renderers agree.
///
/// The unfolded set and `show_hidden` live only for the session; they are
/// never written to the review session file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteCommentDisplay {
    /// Rules keyed by normalized login (see [`normalize_login`]).
    authors: BTreeMap<String, AuthorDisplayMode>,
    /// Keys of unfolded comments, per surface, so a lookup with a `&str`
    /// key allocates nothing.
    unfolded: HashMap<FoldSurface, HashSet<String>>,
    show_hidden: bool,
}

impl RemoteCommentDisplay {
    pub fn with_authors(authors: BTreeMap<String, AuthorDisplayMode>) -> Self {
        let mut display = Self::default();
        display.set_authors(authors);
        display
    }

    /// Replace the rules (keys are normalized). Returns whether they changed.
    pub fn set_authors(&mut self, authors: BTreeMap<String, AuthorDisplayMode>) -> bool {
        let authors: BTreeMap<_, _> = authors
            .into_iter()
            .map(|(login, mode)| (normalize_login(&login), mode))
            .filter(|(login, _)| !login.is_empty())
            .collect();
        if authors == self.authors {
            return false;
        }
        self.authors = authors;
        true
    }

    /// The rule for `author`, matched ignoring ASCII case and a trailing
    /// `[bot]`. A comment with no author never matches.
    pub fn author_mode(&self, author: Option<&str>) -> Option<AuthorDisplayMode> {
        let stem = login_stem(author?);
        if stem.is_empty() {
            return None;
        }
        self.authors
            .iter()
            .find(|(login, _)| login.eq_ignore_ascii_case(stem))
            .map(|(_, mode)| *mode)
    }

    /// Whether `author` is configured `hide`, whether or not hidden authors
    /// are shown right now. Hidden authors never count as new.
    pub fn author_hidden(&self, author: Option<&str>) -> bool {
        self.author_mode(author) == Some(AuthorDisplayMode::Hide)
    }

    /// Whether a comment by `author` is left undrawn right now.
    pub fn comment_hidden(&self, author: Option<&str>) -> bool {
        !self.show_hidden && self.author_hidden(author)
    }

    pub fn has_hide_rules(&self) -> bool {
        self.authors
            .values()
            .any(|mode| *mode == AuthorDisplayMode::Hide)
    }

    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    pub fn set_show_hidden(&mut self, show: bool) {
        self.show_hidden = show;
    }

    pub fn is_unfolded(&self, surface: FoldSurface, key: &str) -> bool {
        self.unfolded
            .get(&surface)
            .is_some_and(|keys| keys.contains(key))
    }

    /// Flip one comment between folded and unfolded.
    pub fn toggle_unfolded(&mut self, surface: FoldSurface, key: &str) {
        let keys = self.unfolded.entry(surface).or_default();
        if !keys.remove(key) {
            keys.insert(key.to_string());
        }
    }

    /// Unfold one comment. Returns false when it already was.
    pub fn unfold(&mut self, surface: FoldSurface, key: &str) -> bool {
        self.unfolded
            .entry(surface)
            .or_default()
            .insert(key.to_string())
    }

    /// Fold every comment again. Returns how many were unfolded.
    pub fn fold_all(&mut self) -> usize {
        let count = self.unfolded.values().map(HashSet::len).sum();
        self.unfolded.clear();
        count
    }

    /// The key a comment's fold state is stored under, when it can fold at
    /// all: its author collapses, it has a key, and its body is long enough.
    pub fn foldable_key<'a>(&self, subject: FoldSubject<'a>) -> Result<&'a str, FoldRefusal> {
        if self.author_mode(subject.author) != Some(AuthorDisplayMode::Collapse) {
            return Err(FoldRefusal::NotCollapsed);
        }
        let key = subject.key.ok_or(FoldRefusal::NoKey)?;
        if !long_enough_to_fold(subject.body) {
            return Err(FoldRefusal::TooShort);
        }
        Ok(key)
    }

    pub fn can_fold(&self, subject: FoldSubject<'_>) -> bool {
        self.foldable_key(subject).is_ok()
    }

    /// What a comment draws as. Hide rules are checked before any fold work.
    pub fn body<'a>(&self, subject: FoldSubject<'a>) -> DisplayBody<'a> {
        match self.author_mode(subject.author) {
            Some(AuthorDisplayMode::Hide) if !self.show_hidden => DisplayBody::Hidden,
            Some(AuthorDisplayMode::Collapse) => {
                let folded = self
                    .foldable_key(subject)
                    .ok()
                    .filter(|key| !self.is_unfolded(subject.surface, key))
                    .and_then(|_| fold_stub(subject.body));
                match folded {
                    Some((first, more)) => DisplayBody::Folded { first, more },
                    None => DisplayBody::Full(subject.body),
                }
            }
            _ => DisplayBody::Full(subject.body),
        }
    }

    pub fn comment_body<'a>(&self, comment: &'a RemoteReviewComment) -> DisplayBody<'a> {
        self.body(FoldSubject::thread_comment(comment))
    }

    pub fn summary_body<'a>(&self, summary: &'a RemoteReviewSummary) -> DisplayBody<'a> {
        self.body(FoldSubject::summary(summary))
    }

    pub fn issue_body<'a>(&self, comment: &'a PullRequestIssueComment) -> DisplayBody<'a> {
        self.body(FoldSubject::issue(comment))
    }

    /// A thread with comments, all of them by hidden authors: it draws
    /// nothing. Checks author rules only, so it stays cheap enough for the
    /// per-row render decision.
    pub fn thread_hidden(&self, thread: &RemoteReviewThread) -> bool {
        !self.show_hidden
            && !thread.comments.is_empty()
            && self.has_hide_rules()
            && thread
                .comments
                .iter()
                .all(|comment| self.comment_hidden(comment.author.as_deref()))
    }

    /// The first comment of the thread that is drawn: the root unless its
    /// author is hidden.
    pub fn first_drawn<'a>(
        &self,
        thread: &'a RemoteReviewThread,
    ) -> Option<&'a RemoteReviewComment> {
        thread
            .comments
            .iter()
            .find(|comment| !self.comment_hidden(comment.author.as_deref()))
    }
}

/// Map every rendered thread row to the comment whose content it displays.
///
/// The closing rule belongs to the last drawn comment. An empty thread has
/// only its closing rule and uses index zero; it cannot resolve to content,
/// but retaining that row preserves annotation/render parity for malformed
/// forge data. A thread whose comments are all hidden has no rows.
///
/// Layout (must match `ui::comment_panel::format_remote_thread_lines`, and
/// depends on `display`):
/// - 1 header line for the first drawn comment (`├── [github @author] L42 ──`)
/// - 1 separator line per later drawn reply (`├─ ↳ @author ──`)
/// - 1 body line per `\n`-split line of each drawn body, or 2 for a folded
///   one (its stub line and the `… N more lines` marker)
/// - 1 footer line at the end of the thread (`╰────`)
///
/// Comments by hidden authors get no rows; indices stay indices into
/// `thread.comments`.
pub fn thread_display_comment_indices(
    thread: &RemoteReviewThread,
    display: &RemoteCommentDisplay,
) -> Vec<usize> {
    let mut indices = Vec::new();
    let mut last_drawn = None;
    for (comment_idx, comment) in thread.comments.iter().enumerate() {
        let body = display.comment_body(comment);
        if body.is_hidden() {
            continue;
        }
        indices.extend(std::iter::repeat_n(comment_idx, 1 + body.rows()));
        last_drawn = Some(comment_idx);
    }
    match last_drawn {
        Some(comment_idx) => indices.push(comment_idx),
        None if thread.comments.is_empty() => indices.push(0),
        None => {}
    }
    indices
}

/// Count the number of rendered lines a thread occupies in the diff view.
/// Uses the shared row-to-comment mapping so annotations and navigation
/// cannot drift apart.
pub fn thread_display_lines(thread: &RemoteReviewThread, display: &RemoteCommentDisplay) -> usize {
    thread_display_comment_indices(thread, display).len()
}

/// Count the number of rendered lines a review summary occupies in the
/// diff view's review-scope area. Layout must match
/// `ui::comment_panel::format_remote_review_summary_lines`:
/// - 1 header line (`├── [github @author commented] ──`)
/// - 1 body line per `\n`-split line in the summary body (2 when folded)
/// - 1 footer line (`╰────`)
///
/// A summary by a hidden author has no rows.
pub fn summary_display_lines(
    summary: &RemoteReviewSummary,
    display: &RemoteCommentDisplay,
) -> usize {
    match display.summary_body(summary) {
        DisplayBody::Hidden => 0,
        body => 2 + body.rows(),
    }
}

/// Group threads by file path for export grouping. Preserves the input
/// order within each file.
pub fn group_threads_by_path(
    threads: &[RemoteReviewThread],
) -> Vec<(&str, Vec<&RemoteReviewThread>)> {
    let mut groups: Vec<(&str, Vec<&RemoteReviewThread>)> = Vec::new();
    for thread in threads {
        if let Some((_, bucket)) = groups.iter_mut().find(|(p, _)| *p == thread.path.as_str()) {
            bucket.push(thread);
        } else {
            groups.push((thread.path.as_str(), vec![thread]));
        }
    }
    groups
}

/// Remove duplicate forge threads while preserving the first occurrence.
///
/// A thread's forge-assigned ID is stable across pagination and refreshes, so
/// duplicate IDs are never separate discussions. Keeping this invariant at
/// the cache boundary prevents one API anomaly from rendering a comment twice.
pub fn dedupe_threads(threads: Vec<RemoteReviewThread>) -> Vec<RemoteReviewThread> {
    let mut seen = std::collections::HashSet::new();
    threads
        .into_iter()
        .filter(|thread| thread.id.is_empty() || seen.insert(thread.id.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_thread(
        id: &str,
        path: &str,
        line: Option<u32>,
        is_resolved: bool,
        is_outdated: bool,
    ) -> RemoteReviewThread {
        RemoteReviewThread {
            id: id.to_string(),
            path: path.to_string(),
            line,
            side: RemoteCommentSide::Right,
            is_resolved,
            is_outdated,
            comments: vec![RemoteReviewComment {
                id: format!("{id}-root"),
                author: Some("alice".to_string()),
                body: "Root body".to_string(),
                url: format!("https://example.com/{id}"),
                ..Default::default()
            }],
        }
    }

    #[test]
    fn should_map_configured_visibility_values() {
        assert_eq!(
            PrCommentsVisibility::from_config(Some("all")),
            Some(PrCommentsVisibility::All)
        );
        assert_eq!(
            PrCommentsVisibility::from_config(Some("hide")),
            Some(PrCommentsVisibility::Hide)
        );
        assert_eq!(PrCommentsVisibility::from_config(Some("unresolved")), None);
        assert_eq!(PrCommentsVisibility::from_config(None), None);
    }

    #[test]
    fn should_default_visibility_to_unresolved() {
        // given/when
        let v = PrCommentsVisibility::default();
        // then
        assert_eq!(v, PrCommentsVisibility::Unresolved);
    }

    #[test]
    fn should_show_only_active_threads_when_unresolved() {
        // given
        let v = PrCommentsVisibility::Unresolved;
        let active = make_thread("a", "src/lib.rs", Some(10), false, false);
        let resolved = make_thread("b", "src/lib.rs", Some(20), true, false);
        let outdated = make_thread("c", "src/lib.rs", Some(30), false, true);
        // when/then
        assert_eq!(v.render_decision(&active), Some(false));
        assert_eq!(v.render_decision(&resolved), None);
        assert_eq!(v.render_decision(&outdated), None);
    }

    #[test]
    fn should_show_all_threads_with_muted_for_inactive_when_all() {
        // given
        let v = PrCommentsVisibility::All;
        let active = make_thread("a", "src/lib.rs", Some(10), false, false);
        let resolved = make_thread("b", "src/lib.rs", Some(20), true, false);
        let outdated = make_thread("c", "src/lib.rs", Some(30), false, true);
        // when/then
        assert_eq!(v.render_decision(&active), Some(false));
        assert_eq!(v.render_decision(&resolved), Some(true));
        assert_eq!(v.render_decision(&outdated), Some(true));
    }

    #[test]
    fn should_show_no_threads_when_hidden() {
        // given
        let v = PrCommentsVisibility::Hide;
        let active = make_thread("a", "src/lib.rs", Some(10), false, false);
        // when/then
        assert_eq!(v.render_decision(&active), None);
    }

    #[test]
    fn should_filter_threads_preserving_order() {
        // given
        let threads = vec![
            make_thread("a", "src/lib.rs", Some(10), false, false),
            make_thread("b", "src/lib.rs", Some(20), true, false),
            make_thread("c", "src/main.rs", Some(30), false, false),
        ];
        // when
        let unresolved = filter_threads(&threads, PrCommentsVisibility::Unresolved);
        // then
        assert_eq!(unresolved.len(), 2);
        assert_eq!(unresolved[0].id, "a");
        assert_eq!(unresolved[1].id, "c");
    }

    #[test]
    fn should_dedupe_threads_by_forge_id_preserving_order() {
        // given
        let first = make_thread("same", "src/lib.rs", Some(10), false, false);
        let duplicate = make_thread("same", "src/lib.rs", Some(20), false, false);
        let other = make_thread("other", "src/main.rs", Some(30), false, false);
        // when
        let deduped = dedupe_threads(vec![first, duplicate, other]);
        // then
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].id, "same");
        assert_eq!(deduped[0].line, Some(10));
        assert_eq!(deduped[1].id, "other");
    }

    #[test]
    fn should_round_trip_visibility_via_serde() {
        // given
        let cases = [
            PrCommentsVisibility::Unresolved,
            PrCommentsVisibility::All,
            PrCommentsVisibility::Hide,
        ];
        // when/then
        for c in cases {
            let json = serde_json::to_string(&c).unwrap();
            let back: PrCommentsVisibility = serde_json::from_str(&json).unwrap();
            assert_eq!(back, c);
        }
    }

    #[test]
    fn should_group_threads_by_file_preserving_order() {
        // given
        let threads = vec![
            make_thread("a", "src/lib.rs", Some(10), false, false),
            make_thread("b", "src/main.rs", Some(5), false, false),
            make_thread("c", "src/lib.rs", Some(20), false, false),
        ];
        // when
        let groups = group_threads_by_path(&threads);
        // then
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "src/lib.rs");
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].0, "src/main.rs");
        assert_eq!(groups[1].1.len(), 1);
    }

    const CODERABBIT_BODY: &str = "<!-- This is an auto-generated comment by CodeRabbit -->\n\n_⚠️ Potential issue_\n\n**Reword the greeting**\n\n<details>\n<summary>🤖 Prompt for AI Agents</summary>\n\nSECRET-PROMPT-TEXT\n</details>";

    fn comment(id: &str, author: &str, body: &str) -> RemoteReviewComment {
        RemoteReviewComment {
            id: id.to_string(),
            author: Some(author.to_string()),
            body: body.to_string(),
            ..Default::default()
        }
    }

    fn thread_of(comments: Vec<RemoteReviewComment>) -> RemoteReviewThread {
        RemoteReviewThread {
            comments,
            ..make_thread("t", "src/lib.rs", Some(1), false, false)
        }
    }

    fn subject<'a>(
        surface: FoldSurface,
        key: Option<&'a str>,
        author: Option<&'a str>,
        body: &'a str,
    ) -> FoldSubject<'a> {
        FoldSubject {
            surface,
            key,
            author,
            body,
        }
    }

    fn display(rules: &[(&str, AuthorDisplayMode)]) -> RemoteCommentDisplay {
        RemoteCommentDisplay::with_authors(
            rules
                .iter()
                .map(|(login, mode)| (login.to_string(), *mode))
                .collect(),
        )
    }

    #[test]
    fn should_normalize_logins_ignoring_case_whitespace_and_a_trailing_bot_suffix() {
        assert_eq!(normalize_login("CodeRabbitAI[bot]"), "coderabbitai");
        assert_eq!(normalize_login("  sonarcloud[BOT] "), "sonarcloud");
        assert_eq!(normalize_login("alice"), "alice");
        // only a trailing [bot] goes
        assert_eq!(normalize_login("[bot]alice"), "[bot]alice");
        assert_eq!(normalize_login("[bot]"), "");
    }

    #[test]
    fn should_match_authors_case_insensitively_with_or_without_bot_suffix() {
        // given
        let display = display(&[("CodeRabbitAI", AuthorDisplayMode::Collapse)]);
        // when/then
        for login in ["coderabbitai", "CodeRabbitAI[bot]", "coderabbitai[bot]"] {
            assert_eq!(
                display.author_mode(Some(login)),
                Some(AuthorDisplayMode::Collapse),
                "{login}"
            );
        }
        assert_eq!(display.author_mode(Some("coderabbit")), None);
        assert_eq!(display.author_mode(None), None);
        assert_eq!(display.author_mode(Some("[bot]")), None);
    }

    #[test]
    fn should_stub_a_coderabbit_body_on_its_first_meaningful_line() {
        // when
        let stub = fold_stub(CODERABBIT_BODY);
        // then
        let raw_lines = CODERABBIT_BODY.split('\n').count();
        assert_eq!(
            stub,
            Some(("Reword the greeting".to_string(), raw_lines - 1))
        );
    }

    #[test]
    fn should_stub_a_crlf_body_like_an_lf_one() {
        // given
        let body = CODERABBIT_BODY.replace('\n', "\r\n");
        // when/then
        assert_eq!(
            fold_stub(&body).map(|(first, _)| first),
            Some("Reword the greeting".to_string())
        );
        assert_eq!(
            fold_stub("<!-- x -->\r\n\r\n**Title**\r\nmore\r\n").map(|(first, _)| first),
            Some("Title".to_string())
        );
    }

    #[test]
    fn should_skip_multi_line_html_comments_tag_only_lines_and_badges() {
        // given
        let body = "<!--\nhidden line\n-->\n<picture>\n<source srcset=\"x\">\n<img src=\"a.png\">\n</picture>\n<details>\n![badge](https://x/b.svg)\n[![ci](https://x/c.svg)](https://x)\n## Walkthrough\nmore";
        // when/then
        assert_eq!(
            fold_stub(body).map(|(first, _)| first),
            Some("Walkthrough".to_string())
        );
    }

    #[test]
    fn should_keep_snake_case_and_drop_bold_and_italic_markers() {
        assert_eq!(
            fold_stub("**Rename** the `snake_case` _helper_\nb\nc").map(|(first, _)| first),
            Some("Rename the `snake_case` helper".to_string())
        );
        assert_eq!(
            fold_stub("<b>Inline</b> tag a < b\nb\nc").map(|(first, _)| first),
            Some("Inline tag a < b".to_string())
        );
    }

    #[test]
    fn should_not_fold_bodies_shorter_than_three_lines() {
        assert_eq!(fold_stub("one"), None);
        assert_eq!(fold_stub("one\ntwo"), None);
        assert_eq!(fold_stub("one\ntwo\nthree"), Some(("one".to_string(), 2)));
        // trailing blank lines do not count
        assert_eq!(fold_stub("Looks good\nThanks\n"), None);
        assert_eq!(fold_stub("one\ntwo\n\n  \n"), None);
        assert_eq!(
            fold_stub("one\ntwo\nthree\n\n"),
            Some(("one".to_string(), 2))
        );
    }

    /// CodeRabbit's current inline format: a severity and category badge
    /// line, opened by an inline `<picture>`, sits above the bold title.
    #[test]
    fn should_skip_a_coderabbit_severity_badge_line_and_stub_on_the_title() {
        // given
        let body = "<!-- coderabbit-ai-generated:v1 -->\n**<picture><img alt=\"Major\" src=\"https://example.com/major.svg\"></picture> Major** · **Functional Correctness** · **Quick win**\n\n**Preserve failure when no element group is processed.**\n\nThe loop returns success before any group ran.\n\n<details>\n<summary>Prompt for AI Agents</summary>\n\nPROMPT\n</details>";
        // when/then
        assert_eq!(
            fold_stub(body),
            Some((
                "Preserve failure when no element group is processed.".to_string(),
                body.split('\n').count() - 1
            ))
        );
        // a line that only mentions an image further in is still a title
        assert_eq!(
            fold_stub("Title with <img src=\"x\"> inside\nb\nc").map(|(first, _)| first),
            Some("Title with  inside".to_string())
        );
    }

    #[test]
    fn should_keep_code_spans_as_written_in_the_stub() {
        let stub = |body: &str| fold_stub(body).map(|(first, _)| first);
        assert_eq!(
            stub("**Return `Result<Vec<u8>, Error>` from `parse`**\nb\nc"),
            Some("Return `Result<Vec<u8>, Error>` from `parse`".to_string())
        );
        assert_eq!(
            stub("**Forward `**kwargs` to `__init__`**\nb\nc"),
            Some("Forward `**kwargs` to `__init__`".to_string())
        );
        assert_eq!(
            stub("_Use ``a`b`` here_\nb\nc"),
            Some("Use ``a`b`` here".to_string())
        );
        // an unclosed backtick is plain text
        assert_eq!(
            stub("**Fix the ` quote**\nb\nc"),
            Some("Fix the ` quote".to_string())
        );
    }

    #[test]
    fn should_strip_only_known_html_tags_so_generics_survive() {
        let stub = |body: &str| fold_stub(body).map(|(first, _)| first);
        assert_eq!(
            stub("Return Vec<u8> or Option<T> from <b>parse</b>\nb\nc"),
            Some("Return Vec<u8> or Option<T> from parse".to_string())
        );
        assert_eq!(
            stub("<g-emoji alias=\"x\">⚠️</g-emoji> Careful<br/>\nb\nc"),
            Some("⚠️ Careful".to_string())
        );
    }

    #[test]
    fn should_drop_badges_behind_heading_and_emphasis_markers() {
        let stub = |body: &str| fold_stub(body).map(|(first, _)| first);
        assert_eq!(
            stub(
                "## [![Quality Gate Passed](https://x/qg-passed-20px.png 'Quality Gate Passed')](https://sonarcloud.io/dashboard?id=x) **Quality Gate passed**\nIssues\nmore"
            ),
            Some("Quality Gate passed".to_string())
        );
        assert_eq!(
            stub("**<sub>![Major](https://x/y.svg)</sub> Major**\nb\nc"),
            Some("Major".to_string())
        );
        assert_eq!(
            stub("## ![logo](https://x/l.png)\n**Title**\nmore"),
            Some("Title".to_string())
        );
    }

    #[test]
    fn should_skip_severity_label_lines_and_alert_markers() {
        let stub = |body: &str| fold_stub(body).map(|(first, _)| first);
        assert_eq!(
            stub(
                "<!-- c -->\n\n_⚠️ Potential issue_ | _🟠 Major_\n\n**Reword the greeting**\nmore"
            ),
            Some("Reword the greeting".to_string())
        );
        assert_eq!(
            stub("_🛠️ Refactor suggestion_ · _🟠 Major_\n\n**Extract helper**\nmore"),
            Some("Extract helper".to_string())
        );
        assert_eq!(
            stub("_🧹 Nitpick_\n**Trim it**\nmore"),
            Some("Trim it".to_string())
        );
        assert_eq!(
            stub("> [!NOTE]\n> Walkthrough text\nmore"),
            Some("Walkthrough text".to_string())
        );
        // a plain or bold title, alone on its line, is kept
        assert_eq!(
            stub("_Consider renaming_\nb\nc"),
            Some("Consider renaming".to_string())
        );
        assert_eq!(
            stub("**🐛 Fix the crash**\nb\nc"),
            Some("🐛 Fix the crash".to_string())
        );
        assert_eq!(stub("a | b\nc\nd"), Some("a | b".to_string()));
    }

    #[test]
    fn should_fall_back_to_markup_only_when_nothing_is_meaningful() {
        assert_eq!(
            fold_stub("<!-- a -->\n<details>\n</details>"),
            Some(("(markup only)".to_string(), 2))
        );
    }

    #[test]
    fn should_draw_bodies_per_author_mode_unfolded_set_and_show_hidden() {
        // given
        let mut display = display(&[
            ("coderabbitai", AuthorDisplayMode::Collapse),
            ("sonarcloud", AuthorDisplayMode::Hide),
        ]);
        let long = "a\nb\nc";
        // when/then
        assert_eq!(
            display.body(subject(FoldSurface::Thread, Some("1"), Some("bob"), long)),
            DisplayBody::Full(long)
        );
        assert_eq!(
            display.body(subject(
                FoldSurface::Thread,
                Some("1"),
                Some("coderabbitai[bot]"),
                long
            )),
            DisplayBody::Folded {
                first: "a".to_string(),
                more: 2
            }
        );
        // no key: never folded
        assert_eq!(
            display.body(subject(
                FoldSurface::Thread,
                None,
                Some("coderabbitai"),
                long
            )),
            DisplayBody::Full(long)
        );
        assert_eq!(
            display.body(subject(
                FoldSurface::Thread,
                Some("2"),
                Some("sonarcloud[bot]"),
                long
            )),
            DisplayBody::Hidden
        );
        display.toggle_unfolded(FoldSurface::Thread, "1");
        assert_eq!(
            display.body(subject(
                FoldSurface::Thread,
                Some("1"),
                Some("coderabbitai"),
                long
            )),
            DisplayBody::Full(long)
        );
        // the same id on another surface stays folded
        assert!(matches!(
            display.body(subject(
                FoldSurface::Summary,
                Some("1"),
                Some("coderabbitai"),
                long
            )),
            DisplayBody::Folded { .. }
        ));
        display.set_show_hidden(true);
        assert_eq!(
            display.body(subject(
                FoldSurface::Thread,
                Some("2"),
                Some("sonarcloud"),
                long
            )),
            DisplayBody::Full(long)
        );
        assert!(display.author_hidden(Some("sonarcloud")));
        assert!(!display.comment_hidden(Some("sonarcloud")));
    }

    #[test]
    fn should_count_folded_and_hidden_rows_in_the_thread_layout() {
        // given
        let display = display(&[
            ("coderabbitai", AuthorDisplayMode::Collapse),
            ("sonarcloud", AuthorDisplayMode::Hide),
        ]);
        let hidden_root = thread_of(vec![
            comment("1", "sonarcloud[bot]", "x\ny"),
            comment("2", "bob", "one"),
        ]);
        let hidden_reply = thread_of(vec![
            comment("1", "coderabbitai", "a\nb\nc\nd"),
            comment("2", "sonarcloud[bot]", "x"),
        ]);
        let all_hidden = thread_of(vec![comment("1", "sonarcloud", "x")]);
        let empty = thread_of(Vec::new());
        // when/then: header + body, then the footer owned by the last drawn
        assert_eq!(
            thread_display_comment_indices(&hidden_root, &display),
            vec![1, 1, 1]
        );
        // folded: header + stub + marker, footer belongs to the root
        assert_eq!(
            thread_display_comment_indices(&hidden_reply, &display),
            vec![0, 0, 0, 0]
        );
        assert!(thread_display_comment_indices(&all_hidden, &display).is_empty());
        assert_eq!(thread_display_comment_indices(&empty, &display), vec![0]);
        assert!(display.thread_hidden(&all_hidden));
        assert!(!display.thread_hidden(&hidden_root));
        assert!(!display.thread_hidden(&empty));
        assert_eq!(
            display.first_drawn(&hidden_root).map(|c| c.id.as_str()),
            Some("2")
        );
    }

    #[test]
    fn should_report_whether_the_authors_changed() {
        let mut display = RemoteCommentDisplay::default();
        assert!(display.set_authors(default_comment_authors()));
        assert!(!display.set_authors(BTreeMap::from([(
            "CodeRabbitAI[bot]".to_string(),
            AuthorDisplayMode::Collapse
        )])));
        assert!(display.set_authors(BTreeMap::new()));
    }

    #[test]
    fn should_say_why_a_comment_cannot_fold() {
        // given
        let display = display(&[("coderabbitai", AuthorDisplayMode::Collapse)]);
        let long = "a\nb\nc";
        // when/then
        assert_eq!(
            display.foldable_key(subject(
                FoldSurface::Thread,
                Some("1"),
                Some("coderabbitai"),
                long
            )),
            Ok("1")
        );
        assert_eq!(
            display.foldable_key(subject(FoldSurface::Thread, Some("1"), Some("bob"), long)),
            Err(FoldRefusal::NotCollapsed)
        );
        assert_eq!(
            display.foldable_key(subject(
                FoldSurface::Thread,
                None,
                Some("coderabbitai"),
                long
            )),
            Err(FoldRefusal::NoKey)
        );
        assert_eq!(
            display.foldable_key(subject(
                FoldSurface::Thread,
                Some("1"),
                Some("coderabbitai"),
                "a\nb\n"
            )),
            Err(FoldRefusal::TooShort)
        );
        // an empty id falls back to the permalink, an empty one to nothing
        let mut comment = comment("", "coderabbitai", long);
        comment.url = "https://example.com/c".to_string();
        assert_eq!(
            FoldSubject::thread_comment(&comment).key,
            Some("https://example.com/c")
        );
        comment.url.clear();
        assert_eq!(FoldSubject::thread_comment(&comment).key, None);
    }

    #[test]
    fn should_parse_remote_comment_side() {
        // given/when/then
        assert_eq!(RemoteCommentSide::parse("LEFT"), RemoteCommentSide::Left);
        assert_eq!(RemoteCommentSide::parse("RIGHT"), RemoteCommentSide::Right);
        assert_eq!(RemoteCommentSide::parse("left"), RemoteCommentSide::Left);
        // unknown defaults to RIGHT (head side) — safer for display
        assert_eq!(RemoteCommentSide::parse(""), RemoteCommentSide::Right);
    }
}
