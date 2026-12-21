//! Non-interactive review session commands.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::cli::{GuideCommand, LineSideArg, ReviewCommand};
use crate::config;
use crate::error::{Result, TuicrError};
use crate::forge::pr_open::OpenedPullRequest;
use crate::forge::remote_comments::PrCommentsVisibility;
use crate::forge::traits::{PrSessionKey, PullRequestTarget};
use crate::model::comment::{self, CommentLifecycleState};
use crate::model::{
    ClearScope, Comment, CommentType, DiffFile, GuideHunk, GuideStop, LineRange, LineSide,
    ReviewGuide, ReviewSession,
};
use crate::persistence::{self, storage};
use crate::review_store::{
    AddCommentRequest, CommentTarget, MarkHunksOutcome, ReviewStore, SessionRef, SessionSummary,
    UnmarkSelector,
};
use crate::slug::Slug;

pub fn run(command: ReviewCommand) -> Result<()> {
    let mut stdout = io::stdout();
    run_with_writer(command, &mut stdout)
}

fn run_with_writer(command: ReviewCommand, out: &mut impl Write) -> Result<()> {
    match command {
        ReviewCommand::List { repo, all } => list_sessions(&repo, all, out),
        ReviewCommand::Open { target, repo } => open_pr_session(&target, &repo, out),
        // Clap rejects --reply-to with --input or --target-file, and --line,
        // --end-line need --target-file, so only --side can be left over.
        ReviewCommand::Add {
            session,
            repo,
            comment_type,
            username,
            reply_to: Some(parent_id),
            content,
            ..
        } => add_reply(
            &session,
            &repo,
            &parent_id,
            &comment_type,
            username,
            content.unwrap_or_default(),
            out,
        ),
        ReviewCommand::Add {
            session,
            input,
            repo,
            comment_type,
            file,
            line,
            end_line,
            side,
            username,
            reply_to: None,
            content,
        } => add_comment(
            &session,
            &repo,
            AddCommentOptions {
                input,
                comment_type,
                file,
                line,
                end_line,
                side,
                username,
                content,
            },
            out,
        ),
        ReviewCommand::Comments { session, repo } => show_comments(&session, &repo, out),
        ReviewCommand::Delete {
            session,
            comment_id,
            repo,
            force,
        } => delete_comment(&session, &repo, &comment_id, force, out),
        ReviewCommand::Clearc {
            session,
            repo,
            types,
        } => {
            if types.is_empty() {
                clear_comments(&session, &repo, ClearScope::CommentsOnly, out)
            } else {
                clear_comment_types(&session, &repo, &types, out)
            }
        }
        ReviewCommand::Watch {
            session,
            repo,
            ask_type,
            agent,
            interval_ms,
            once,
        } => watch_threads(
            &session,
            &repo,
            &CommentType::from_id(&ask_type),
            &agent,
            std::time::Duration::from_millis(interval_ms),
            once,
            out,
        ),
        ReviewCommand::Clear { session, repo } => {
            clear_comments(&session, &repo, ClearScope::CommentsAndReviewed, out)
        }
        ReviewCommand::Hunks {
            session,
            repo,
            path,
            unreviewed,
        } => list_hunks(&session, &repo, path.as_deref(), unreviewed, out),
        ReviewCommand::Mark {
            session,
            reason,
            username,
            repo,
            ids,
        } => mark_hunks(&session, &repo, &reason, username.as_deref(), &ids, out),
        ReviewCommand::Unmark {
            session,
            repo,
            reason,
            all,
            ids,
        } => unmark_hunks(&session, &repo, reason, all, ids, out),
        ReviewCommand::Guide { command } => match command {
            GuideCommand::Set {
                session,
                repo,
                username,
                input,
            } => set_guide(&session, &repo, username.as_deref(), &input, out),
            GuideCommand::Show { session, repo } => show_guide(&session, &repo, out),
            GuideCommand::Clear { session, repo } => clear_guide(&session, &repo, out),
        },
    }
}

fn clear_comments(
    session: &str,
    repo: &Path,
    scope: ClearScope,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let (cleared, unreviewed) = store.clear_comments(&session_ref, scope)?;
    storage::delete_session_if_empty_and_inactive(session_ref.path())?;
    serde_json::to_writer_pretty(
        &mut *out,
        &serde_json::json!({ "cleared": cleared, "unreviewed": unreviewed }),
    )?;
    writeln!(out)?;
    Ok(())
}

fn delete_comment(
    session: &str,
    repo: &Path,
    comment_id: &str,
    force: bool,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    if !store.delete_comment(&session_ref, comment_id, force)? {
        return Err(TuicrError::InvalidInput(format!(
            "no comment with id '{comment_id}' in session '{session}'"
        )));
    }
    storage::delete_session_if_empty_and_inactive(session_ref.path())?;
    serde_json::to_writer_pretty(&mut *out, &serde_json::json!({ "deleted": comment_id }))?;
    writeln!(out)?;
    Ok(())
}

/// `tuicr review open`: resolve and fetch the PR the way `tuicr pr` run in
/// `repo` does, then make sure its session exists at the PR's current head.
fn open_pr_session(target: &str, repo: &Path, out: &mut impl Write) -> Result<()> {
    let parsed = parse_open_target(target)?;
    let opened = fetch_pr_for_checkout(parsed, target, repo, "review open")?;
    let config = config::load_config()
        .ok()
        .and_then(|outcome| outcome.config);
    let visibility = PrCommentsVisibility::from_config(
        config
            .as_ref()
            .and_then(|cfg| cfg.pr_comments_visibility.as_deref()),
    );
    let ensured = ensure_pr_session(opened, visibility)?;
    serde_json::to_writer_pretty(&mut *out, &OpenOutput::from(ensured))?;
    writeln!(out)?;
    Ok(())
}

/// Resolve and fetch a PR the way `tuicr pr` run in the checkout `repo`
/// does: the same repository resolution, forge backend and `.tuicrignore`
/// filtering, so its hunks are the ones the TUI shows. `label` names the
/// target in errors; `command` names the calling subcommand.
fn fetch_pr_for_checkout(
    parsed: PullRequestTarget,
    label: &str,
    repo: &Path,
    command: &str,
) -> Result<OpenedPullRequest> {
    use crate::forge::canonical::pr_target_repository;
    use crate::forge::github::gh::SystemGhRunner;

    if !repo.is_dir() {
        return Err(TuicrError::InvalidInput(format!(
            "--repo {} is not a directory; `{command}` takes a checkout path",
            repo.display()
        )));
    }
    let repo = std::path::absolute(repo)?;
    let origin = crate::forge::detect_forge_repository(&repo);
    let target_repo = pr_target_repository(
        parsed.repository.as_ref(),
        None,
        origin.as_ref(),
        &SystemGhRunner,
    )
    .ok_or_else(|| {
        TuicrError::Forge(format!(
            "cannot tell which repository PR '{label}' is on: {} has no forge remote. \
             Pass --repo <checkout>, or use owner/repo#N or a PR URL.",
            repo.display()
        ))
    })?;
    // As in `tuicr pr`: the checkout filters the diff through its
    // `.tuicrignore` only when it is a checkout of the PR's repository.
    let local_checkout = crate::forge::local_checkout_for_repo(&repo, &target_repo);
    // Checks and conversation comments feed only the TUI's PR panel, never
    // the session, so they are not fetched.
    let backend =
        crate::app::create_forge_backend(&target_repo, local_checkout.clone(), false, false);
    crate::forge::pr_open::open_pull_request(backend.as_ref(), parsed, local_checkout.as_deref())
}

/// A PR slug (`gh:owner/repo/pr/N`, as `review list` prints it), or any
/// target `tuicr pr` accepts.
fn parse_open_target(target: &str) -> Result<PullRequestTarget> {
    if let Ok(Slug::Pr(slug)) = target.parse::<Slug>() {
        let repository = slug.repository().ok_or_else(|| {
            TuicrError::InvalidInput(format!("PR slug '{target}' names no host; add `@<host>`"))
        })?;
        return Ok(PullRequestTarget::with_repository(
            repository,
            slug.number,
            target,
        ));
    }
    crate::forge::pr_open::parse_pr_target(target)
}

/// The session `review open` found or created.
#[derive(Debug)]
struct EnsuredPrSession {
    path: PathBuf,
    session: ReviewSession,
    key: PrSessionKey,
    /// No session existed at this head, so this call wrote one.
    created: bool,
    /// The created session took its drafts and marks from the session of an
    /// older head of the same PR.
    carried: bool,
}

/// Return the PR's session at the opened head, creating it when missing.
///
/// An existing session is returned as it is, not rewritten. A new one is
/// built the way `tuicr pr` builds it: the configured comment visibility is
/// seeded first, then the review of an older head is carried forward, so the
/// TUI later opens exactly this file.
fn ensure_pr_session(
    mut opened: OpenedPullRequest,
    visibility: Option<PrCommentsVisibility>,
) -> Result<EnsuredPrSession> {
    let key = opened.key.clone();
    if let Some((path, session)) = persistence::load_pr_session(&key)? {
        return Ok(EnsuredPrSession {
            path,
            session,
            key,
            created: false,
            carried: false,
        });
    }
    if let Some(visibility) = visibility {
        opened.session.remote_comments_visibility = visibility;
    }
    let had_previous_head = matches!(
        persistence::load_previous_head_pr_session(&key),
        Ok(Some(_))
    );
    let session = App::opened_pr_with_persisted_session(opened)?.session;
    let identity = session.clone();
    // Another writer may create the file between the lookup above and this
    // locked save; its session then wins and is reported as not created.
    let (path, session, created) =
        storage::save_session_by_identity(&identity, None, |persisted| {
            Ok(match persisted {
                Some(persisted) => (persisted, false),
                None => (session, true),
            })
        })?;
    Ok(EnsuredPrSession {
        path,
        session,
        key,
        created,
        carried: created && had_previous_head,
    })
}

fn list_sessions(repo: &Path, all: bool, out: &mut impl Write) -> Result<()> {
    let store = ReviewStore::new();
    let summaries = if all {
        store.list_all_sessions()?
    } else {
        store.list_sessions_for_repo(repo)?
    };
    let output: Vec<_> = summaries
        .into_iter()
        .map(SessionSummaryOutput::from)
        .collect();
    serde_json::to_writer_pretty(&mut *out, &output)?;
    writeln!(out)?;
    Ok(())
}

struct AddCommentOptions {
    input: Option<String>,
    comment_type: String,
    file: Option<PathBuf>,
    line: Option<u32>,
    end_line: Option<u32>,
    side: LineSideArg,
    username: Option<String>,
    content: Option<String>,
}

fn add_comment(
    session: &str,
    repo: &Path,
    options: AddCommentOptions,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let request_parts = build_add_request_parts(options)?;
    let target = request_parts.target;
    let comment_type = CommentType::from_id(&request_parts.comment_type);
    // One config read serves both the type check and the author fallback.
    let config = config::load_config()
        .ok()
        .and_then(|outcome| outcome.config);
    if let Some(warning) = unknown_comment_type_warning(&comment_type, config.as_ref()) {
        eprintln!("{warning}");
    }
    let author = resolve_cli_author(request_parts.username, config.as_ref());
    let comment = store.add_comment(
        &session_ref,
        AddCommentRequest {
            target: target.clone(),
            content: request_parts.content,
            comment_type,
            author,
            commit_id: None,
        },
    )?;
    let output = CommentOutput::from_target(&target, &comment);
    serde_json::to_writer_pretty(&mut *out, &output)?;
    writeln!(out)?;
    Ok(())
}

struct AddRequestParts {
    target: CommentTarget,
    comment_type: String,
    content: String,
    username: Option<String>,
}

/// Resolve the author for a CLI-authored comment.
///
/// Priority: explicit `--username` / JSON `username` ► config `username` ►
/// `Comment::DEFAULT_AUTHOR`. Trims whitespace so `--username " "` doesn't
/// produce an awkward all-whitespace badge.
fn resolve_cli_author(explicit: Option<String>, config: Option<&config::AppConfig>) -> String {
    if let Some(name) = explicit.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    if let Some(name) = config
        .and_then(|cfg| cfg.username.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return name.to_string();
    }
    comment::DEFAULT_AUTHOR.to_string()
}

/// Warn when `--type` names a type that no `comment_types` entry defines.
///
/// `CommentType::from_id` turns any non-empty id into `Custom`, so a typo is
/// indistinguishable from a configured type: it is stored, exported as
/// `**[TYPO]**`, and shown with no badge in the TUI. Warning rather than
/// rejecting keeps the CLI usable when `comment_types` is unset — the default,
/// under which every id but `none` is technically undefined — and keeps
/// scripted callers from breaking on a config change they don't control.
fn unknown_comment_type_warning(
    comment_type: &CommentType,
    config: Option<&config::AppConfig>,
) -> Option<String> {
    if comment_type.is_none() {
        return None;
    }
    let configured = config.and_then(|cfg| cfg.comment_types.as_deref())?;
    if configured
        .iter()
        .any(|definition| definition.id == comment_type.id())
    {
        return None;
    }
    let known: Vec<&str> = configured
        .iter()
        .map(|definition| definition.id.as_str())
        .collect();
    Some(format!(
        "Warning: comment type '{}' is not configured; known types: {}",
        comment_type.id(),
        known.join(", ")
    ))
}

fn build_add_request_parts(options: AddCommentOptions) -> Result<AddRequestParts> {
    let mut comment_type = options.comment_type;
    let mut content = options.content;
    let mut file = options.file;
    let mut line = options.line;
    let mut end_line = options.end_line;
    let mut side = options.side;
    let mut username = options.username;
    let mut target = None;

    if let Some(input) = options.input {
        let payload = parse_add_payload(&read_json_input(&input)?)?;
        if let Some(payload_comment_type) = payload.comment_type {
            comment_type = payload_comment_type;
        }
        if payload.content.is_some() {
            content = payload.content;
        }
        if payload.username.is_some() {
            username = payload.username;
        }
        if let Some(payload_target) = payload.target {
            target = Some(payload_target.into_comment_target()?);
        } else {
            if let Some(payload_file) = payload.file {
                file = Some(payload_file);
            }
            if payload.line.is_some() || payload.start_line.is_some() {
                line = payload.line.or(payload.start_line);
            }
            if let Some(payload_end_line) = payload.end_line {
                end_line = Some(payload_end_line);
            }
            if let Some(payload_side) = payload.side {
                side = parse_line_side(&payload_side)?;
            }
        }
    }

    let content = content.ok_or_else(|| {
        TuicrError::InvalidInput(
            "comment text is required either as COMMENT or JSON field `content`".to_string(),
        )
    })?;
    let target = match target {
        Some(target) => target,
        None => build_comment_target(file, line, end_line, side)?,
    };

    Ok(AddRequestParts {
        target,
        comment_type,
        content,
        username,
    })
}

fn read_json_input(input: &str) -> Result<String> {
    if input == "-" {
        let mut contents = String::new();
        io::stdin().read_to_string(&mut contents)?;
        return Ok(contents);
    }
    if let Some(path) = input.strip_prefix('@') {
        return fs::read_to_string(path).map_err(TuicrError::Io);
    }
    Ok(input.to_string())
}

fn parse_add_payload(input: &str) -> Result<AddCommentPayload> {
    serde_json::from_str(input)
        .map_err(|err| TuicrError::InvalidInput(format!("invalid JSON review payload: {err}")))
}

#[derive(Debug, Deserialize)]
struct AddCommentPayload {
    #[serde(default, alias = "type")]
    comment_type: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    target: Option<JsonCommentTarget>,
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    side: Option<String>,
    #[serde(default, alias = "author")]
    username: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JsonCommentTarget {
    #[serde(default, rename = "type", alias = "kind")]
    target_type: Option<String>,
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    side: Option<String>,
}

impl JsonCommentTarget {
    fn into_comment_target(self) -> Result<CommentTarget> {
        let side = match self.side {
            Some(side) => parse_line_side(&side)?,
            None => LineSideArg::New,
        };
        let inferred_type = if self.file.is_none() {
            "review"
        } else if self.line.is_some() || self.start_line.is_some() {
            if self.end_line.is_some() {
                "line_range"
            } else {
                "line"
            }
        } else {
            "file"
        };
        let target_type = self
            .target_type
            .unwrap_or_else(|| inferred_type.to_string())
            .replace('-', "_")
            .to_ascii_lowercase();

        match target_type.as_str() {
            "review" => Ok(CommentTarget::Review),
            "file" => Ok(CommentTarget::File {
                path: required_file(self.file, "target.file")?,
            }),
            "line" => Ok(CommentTarget::Line {
                path: required_file(self.file, "target.file")?,
                line: required_line(self.line.or(self.start_line), "target.line")?,
                side: line_side_arg_to_model(side),
            }),
            "line_range" | "range" => Ok(CommentTarget::LineRange {
                path: required_file(self.file, "target.file")?,
                range: LineRange::new(
                    required_line(self.line.or(self.start_line), "target.start_line")?,
                    required_line(self.end_line, "target.end_line")?,
                ),
                side: line_side_arg_to_model(side),
            }),
            other => Err(TuicrError::InvalidInput(format!(
                "unknown JSON target type '{other}'"
            ))),
        }
    }
}

fn required_file(path: Option<PathBuf>, name: &str) -> Result<PathBuf> {
    path.ok_or_else(|| TuicrError::InvalidInput(format!("{name} is required")))
}

fn required_line(line: Option<u32>, name: &str) -> Result<u32> {
    let line = line.ok_or_else(|| TuicrError::InvalidInput(format!("{name} is required")))?;
    validate_line(line, name)?;
    Ok(line)
}

fn parse_line_side(side: &str) -> Result<LineSideArg> {
    match side.to_ascii_lowercase().as_str() {
        "old" => Ok(LineSideArg::Old),
        "new" => Ok(LineSideArg::New),
        other => Err(TuicrError::InvalidInput(format!(
            "unknown side '{other}', expected 'old' or 'new'"
        ))),
    }
}

fn line_side_arg_to_model(side: LineSideArg) -> LineSide {
    match side {
        LineSideArg::Old => LineSide::Old,
        LineSideArg::New => LineSide::New,
    }
}

fn show_comments(session: &str, repo: &Path, out: &mut impl Write) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let session = store.get_review(&session_ref)?;
    let comments = collect_comments(&session);
    serde_json::to_writer_pretty(&mut *out, &comments)?;
    writeln!(out)?;
    Ok(())
}

fn resolve_session_ref(store: &ReviewStore, repo: &Path, session: &str) -> Result<SessionRef> {
    let direct_path = PathBuf::from(session);
    if direct_path.exists() || direct_path.is_absolute() || session.ends_with(".json") {
        return Ok(SessionRef::from_path(direct_path));
    }

    // PR sessions are keyed by forge coordinates, not a local checkout, so they
    // resolve from the manifest by slug rather than the per-repo listing.
    if matches!(session.parse::<Slug>(), Ok(Slug::Pr(_))) {
        return match store.resolve_pr_session(session)? {
            Some(session_ref) => Ok(session_ref),
            None => Err(TuicrError::InvalidInput(format!(
                "no PR session found for '{session}'. Run `tuicr review list --all` to see available sessions."
            ))),
        };
    }

    let matches: Vec<_> = store
        .list_sessions_for_repo(repo)?
        .into_iter()
        .filter(|summary| summary.slug == session)
        .collect();
    match matches.as_slice() {
        [summary] => Ok(summary.session_ref.clone()),
        [] => Err(TuicrError::InvalidInput(format!(
            "session '{session}' was not found for repo {}. Run `tuicr review list --repo {}` to see available sessions.",
            repo.display(),
            repo.display()
        ))),
        _ => Err(TuicrError::InvalidInput(format!(
            "session '{session}' is ambiguous for repo {}",
            repo.display()
        ))),
    }
}

fn build_comment_target(
    file: Option<PathBuf>,
    line: Option<u32>,
    end_line: Option<u32>,
    side: LineSideArg,
) -> Result<CommentTarget> {
    let side = match side {
        LineSideArg::Old => LineSide::Old,
        LineSideArg::New => LineSide::New,
    };

    match (file, line, end_line) {
        (None, None, None) => Ok(CommentTarget::Review),
        (Some(path), None, None) => Ok(CommentTarget::File { path }),
        (Some(path), Some(line), None) => {
            validate_line(line, "--line")?;
            Ok(CommentTarget::Line { path, line, side })
        }
        (Some(path), Some(start), Some(end)) => {
            validate_line(start, "--line")?;
            validate_line(end, "--end-line")?;
            Ok(CommentTarget::LineRange {
                path,
                range: LineRange::new(start, end),
                side,
            })
        }
        (None, Some(_), _) => Err(TuicrError::InvalidInput(
            "--line requires --target-file for review comments".to_string(),
        )),
        (None, None, Some(_)) => Err(TuicrError::InvalidInput(
            "--end-line requires --line and --target-file".to_string(),
        )),
        (Some(_), None, Some(_)) => Err(TuicrError::InvalidInput(
            "--end-line requires --line".to_string(),
        )),
    }
}

fn validate_line(line: u32, name: &str) -> Result<()> {
    if line == 0 {
        return Err(TuicrError::InvalidInput(format!(
            "{name} must be greater than zero"
        )));
    }
    Ok(())
}

fn collect_comments(session: &ReviewSession) -> Vec<CommentOutput> {
    let mut comments = Vec::new();
    for comment in &session.review_comments {
        comments.push(CommentOutput::from_parts(
            "review".to_string(),
            None,
            None,
            None,
            None,
            comment,
        ));
    }

    let mut files: Vec<_> = session.files.iter().collect();
    files.sort_by_key(|(path, _)| path.as_os_str().to_os_string());
    for (path, review) in files {
        let path_display = path.to_string_lossy().to_string();
        for comment in &review.file_comments {
            comments.push(CommentOutput::from_parts(
                path_display.clone(),
                Some(path_display.clone()),
                None,
                None,
                None,
                comment,
            ));
        }

        let mut line_comments: Vec<_> = review.line_comments.iter().collect();
        line_comments.sort_by_key(|(line, _)| *line);
        for (line, line_comments) in line_comments {
            for comment in line_comments {
                let (start_line, end_line) = comment
                    .line_range
                    .map(|range| (range.start, range.end))
                    .unwrap_or((*line, *line));
                let location = line_location(&path_display, start_line, end_line, comment.side);
                comments.push(CommentOutput::from_parts(
                    location,
                    Some(path_display.clone()),
                    Some(start_line),
                    Some(end_line),
                    comment.side,
                    comment,
                ));
            }
        }
    }

    comments
}

/// `tuicr review add --reply-to`: add a reply to the thread of `parent_id`.
fn add_reply(
    session: &str,
    repo: &Path,
    parent_id: &str,
    comment_type: &str,
    username: Option<String>,
    content: String,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let comment_type = CommentType::from_id(comment_type);
    let config = config::load_config()
        .ok()
        .and_then(|outcome| outcome.config);
    if let Some(warning) = unknown_comment_type_warning(&comment_type, config.as_ref()) {
        eprintln!("{warning}");
    }
    let author = resolve_cli_author(username, config.as_ref());
    let (session, reply) =
        store.add_reply(&session_ref, parent_id, &content, comment_type, &author)?;
    let output = collect_comments(&session)
        .into_iter()
        .find(|c| c.id == reply.id)
        .ok_or_else(|| TuicrError::InvalidInput("reply was not saved".to_string()))?;
    serde_json::to_writer_pretty(&mut *out, &output)?;
    writeln!(out)?;
    Ok(())
}

/// `tuicr review clearc --type <TYPE>...`: delete the comments of these
/// types, with the replies of those that start a thread.
fn clear_comment_types(
    session: &str,
    repo: &Path,
    types: &[String],
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let types: Vec<CommentType> = types.iter().map(|id| CommentType::from_id(id)).collect();
    let cleared = store.clear_comment_types(&session_ref, &types)?;
    storage::delete_session_if_empty_and_inactive(session_ref.path())?;
    serde_json::to_writer_pretty(&mut *out, &serde_json::json!({ "cleared": cleared }))?;
    writeln!(out)?;
    Ok(())
}

/// One thread waiting for the agent, as `tuicr review watch` prints it.
#[derive(Debug, Serialize)]
struct WaitingThreadOutput {
    /// Id of the thread's first comment: pass it to `review add --reply-to`.
    thread_id: String,
    location: String,
    path: Option<String>,
    start_line: Option<u32>,
    end_line: Option<u32>,
    side: Option<&'static str>,
    /// The thread's comments, first comment first.
    comments: Vec<CommentOutput>,
}

fn waiting_thread_outputs(
    session: &ReviewSession,
    ask_type: &CommentType,
    agent: &str,
) -> Vec<WaitingThreadOutput> {
    // `collect_comments` already knows how to describe each comment's spot.
    let described = collect_comments(session);
    crate::model::thread::threads_waiting_for(session, ask_type, agent)
        .into_iter()
        .filter_map(|thread| {
            let comments: Vec<CommentOutput> = thread
                .comments
                .iter()
                .filter_map(|c| described.iter().find(|d| d.id == c.id))
                .map(|d| CommentOutput {
                    id: d.id.clone(),
                    location: d.location.clone(),
                    path: d.path.clone(),
                    start_line: d.start_line,
                    end_line: d.end_line,
                    side: d.side,
                    comment_type: d.comment_type.clone(),
                    author: d.author.clone(),
                    lifecycle_state: d.lifecycle_state,
                    created_at: d.created_at.clone(),
                    content: d.content.clone(),
                    reply_to: d.reply_to.clone(),
                    dismissed: d.dismissed,
                })
                .collect();
            let first = comments.first()?;
            Some(WaitingThreadOutput {
                thread_id: crate::model::thread::thread_root(thread.comments[0]).to_string(),
                location: first.location.clone(),
                path: first.path.clone(),
                start_line: first.start_line,
                end_line: first.end_line,
                side: first.side,
                comments,
            })
        })
        .collect()
}

/// `tuicr review watch`: print every thread waiting for `agent` as one JSON
/// line, then keep reading the session and print threads that start waiting
/// later. A thread is printed again when a new comment makes it wait again.
fn watch_threads(
    session: &str,
    repo: &Path,
    ask_type: &CommentType,
    agent: &str,
    interval: std::time::Duration,
    once: bool,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    // A thread is reported once per newest comment, so a follow-up question
    // in an answered thread is reported again.
    let mut reported: std::collections::HashSet<(String, String)> = Default::default();
    loop {
        // A save in progress can leave the file briefly unreadable; try again
        // on the next tick rather than stopping the watch.
        match store.get_review(&session_ref) {
            Ok(session) => {
                for thread in waiting_thread_outputs(&session, ask_type, agent) {
                    let newest = thread
                        .comments
                        .last()
                        .map(|c| c.id.clone())
                        .unwrap_or_default();
                    if reported.insert((thread.thread_id.clone(), newest)) {
                        serde_json::to_writer(&mut *out, &thread)?;
                        writeln!(out)?;
                        out.flush()?;
                    }
                }
            }
            Err(e) if once => return Err(e),
            Err(_) => {}
        }
        if once {
            return Ok(());
        }
        std::thread::sleep(interval);
    }
}

/// `tuicr review mark`: mark hunks reviewed on the reviewer's behalf.
fn mark_hunks(
    session: &str,
    repo: &Path,
    reason: &str,
    username: Option<&str>,
    ids: &[String],
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let by = username
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(DEFAULT_MARK_AGENT);
    let outcome = store.mark_hunks(&session_ref, ids, by, reason)?;
    serde_json::to_writer_pretty(&mut *out, &MarkOutput::from(outcome))?;
    writeln!(out)?;
    Ok(())
}

/// `tuicr review unmark`: remove an agent's marks, never the reviewer's.
fn unmark_hunks(
    session: &str,
    repo: &Path,
    reason: Option<String>,
    all: bool,
    ids: Vec<String>,
    out: &mut impl Write,
) -> Result<()> {
    let selector = match (ids.is_empty(), reason, all) {
        (false, None, false) => UnmarkSelector::Ids(ids),
        (true, Some(reason), false) => UnmarkSelector::Reason(reason.trim().to_string()),
        (true, None, true) => UnmarkSelector::All,
        _ => {
            return Err(TuicrError::InvalidInput(
                "review unmark takes exactly one of hunk ids, --reason or --all".to_string(),
            ));
        }
    };
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let outcome = store.unmark_hunks(&session_ref, &selector)?;
    // Removing the last mark can leave a throwaway session empty.
    storage::delete_session_if_empty_and_inactive(session_ref.path())?;
    serde_json::to_writer_pretty(
        &mut *out,
        &serde_json::json!({
            "unmarked": outcome.unmarked,
            "left_user_marks": outcome.left_user_marks,
            "not_marked": outcome.not_marked,
        }),
    )?;
    writeln!(out)?;
    Ok(())
}

/// Name stamped on agent marks when `--username` is not given.
const DEFAULT_MARK_AGENT: &str = "agent";

/// `tuicr review guide set --input` payload.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuidePayload {
    #[serde(default)]
    overview: String,
    stops: Vec<GuideStopPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuideStopPayload {
    title: String,
    #[serde(default)]
    note: String,
    hunks: Vec<String>,
}

/// Parse a `guide set` payload into a guide by `by`.
fn parse_guide_payload(input: &str, by: &str) -> Result<ReviewGuide> {
    let payload: GuidePayload = serde_json::from_str(input)
        .map_err(|err| TuicrError::InvalidInput(format!("invalid JSON guide payload: {err}")))?;
    let stops = payload
        .stops
        .into_iter()
        .map(|stop| {
            let hunks = stop
                .hunks
                .iter()
                .map(|id| {
                    GuideHunk::parse(id).ok_or_else(|| {
                        TuicrError::InvalidInput(format!(
                            "'{id}' is not a hunk id: expected <path>@<hunk key>, as \
                             `tuicr review hunks` prints"
                        ))
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(GuideStop {
                title: stop.title,
                note: stop.note,
                hunks,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ReviewGuide::new(by, &payload.overview, stops).map_err(TuicrError::InvalidInput)
}

/// `tuicr review guide set`: store a guide, replacing the one there.
fn set_guide(
    session: &str,
    repo: &Path,
    username: Option<&str>,
    input: &str,
    out: &mut impl Write,
) -> Result<()> {
    let by = username
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(DEFAULT_MARK_AGENT);
    let guide = parse_guide_payload(&read_json_input(input)?, by)?;
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let outcome = store.set_guide(&session_ref, guide)?;
    serde_json::to_writer_pretty(
        &mut *out,
        &serde_json::json!({
            "stops": outcome.stops,
            "hunks": outcome.hunks,
            "replaced": outcome.replaced,
        }),
    )?;
    writeln!(out)?;
    Ok(())
}

/// `tuicr review guide show`: print the stored guide, hunks as ids.
fn show_guide(session: &str, repo: &Path, out: &mut impl Write) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let session = store.get_review(&session_ref)?;
    serde_json::to_writer_pretty(&mut *out, &serde_json::json!({ "guide": session.guide }))?;
    writeln!(out)?;
    Ok(())
}

/// `tuicr review guide clear`: remove the stored guide.
fn clear_guide(session: &str, repo: &Path, out: &mut impl Write) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let cleared = store.clear_guide(&session_ref)?;
    // Removing the guide can leave a throwaway session empty.
    storage::delete_session_if_empty_and_inactive(session_ref.path())?;
    serde_json::to_writer_pretty(&mut *out, &serde_json::json!({ "cleared": cleared }))?;
    writeln!(out)?;
    Ok(())
}

#[derive(Debug, Serialize)]
struct MarkOutput {
    marked: usize,
    already_reviewed: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unknown: Vec<String>,
}

impl From<MarkHunksOutcome> for MarkOutput {
    fn from(outcome: MarkHunksOutcome) -> Self {
        Self {
            marked: outcome.marked,
            already_reviewed: outcome.already_reviewed,
            unknown: outcome.unknown,
        }
    }
}

/// `tuicr review hunks`: fetch the PR's diff and list its hunks with their
/// review state.
fn list_hunks(
    session: &str,
    repo: &Path,
    path_prefix: Option<&str>,
    unreviewed: bool,
    out: &mut impl Write,
) -> Result<()> {
    let store = ReviewStore::new();
    let session_ref = resolve_session_ref(&store, repo, session)?;
    let persisted = store.get_review(&session_ref)?;
    let key = persisted.pr_session_key.clone().ok_or_else(|| {
        TuicrError::InvalidInput("review hunks supports PR sessions only".to_string())
    })?;
    let slug = Slug::from(&key).to_string();
    let target = PullRequestTarget::with_repository(key.repository.clone(), key.number, &slug);
    let opened = fetch_pr_for_checkout(target, &slug, repo, "review hunks")?;
    let output = build_hunks_output(
        session_ref.path(),
        &persisted,
        &opened.diff_files,
        &opened.key.head_sha,
        &HunkFilter {
            path_prefix,
            unreviewed,
        },
    )?;
    serde_json::to_writer_pretty(&mut *out, &output)?;
    writeln!(out)?;
    Ok(())
}

/// Longest changed-line count whose hunk text is still printed.
const HUNK_TEXT_MAX_CHANGED_LINES: usize = 40;

#[derive(Debug, Clone, Copy, Default)]
struct HunkFilter<'a> {
    path_prefix: Option<&'a str>,
    unreviewed: bool,
}

#[derive(Debug, Serialize)]
struct HunksOutput {
    /// Path of the session file.
    session: String,
    head_sha: String,
    progress: HunksProgress,
    hunks: Vec<HunkOutput>,
}

/// Counts over every hunk of the PR, before the filters.
#[derive(Debug, Serialize)]
struct HunksProgress {
    hunks: usize,
    reviewed: usize,
    agent_marked: usize,
}

#[derive(Debug, Serialize)]
struct HunkOutput {
    /// `<path>@<hunk key>`: split on the last `@`.
    id: String,
    path: String,
    /// 1-based index in the file.
    hunk: usize,
    old_start: u32,
    old_lines: u32,
    new_start: u32,
    new_lines: u32,
    added: usize,
    removed: usize,
    reviewed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reviewed_by: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// Reviewed only through the file-level mark.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    file_reviewed: bool,
    /// Non-dismissed local line comments on lines of this hunk.
    comments: usize,
    /// Hash of the hunk's changed lines, set when another hunk of the PR has
    /// the same ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

/// The hunks of `diff_files` with the review state `session` holds. Pure: the
/// caller fetches the diff and checks it is the session's head.
fn build_hunks_output(
    session_path: &Path,
    session: &ReviewSession,
    diff_files: &[DiffFile],
    head_sha: &str,
    filter: &HunkFilter,
) -> Result<HunksOutput> {
    use crate::model::LineOrigin;

    if let Some(key) = &session.pr_session_key
        && key.head_sha != head_sha
    {
        return Err(TuicrError::InvalidInput(format!(
            "the PR moved: the session is at {} but the PR is now at {}. \
             Run `tuicr review open` again for the new head's session",
            key.short_head(),
            head_sha.get(..7).unwrap_or(head_sha)
        )));
    }

    let mut hunks = Vec::new();
    let mut group_counts: std::collections::HashMap<String, usize> = Default::default();
    for file in diff_files {
        let path = file.display_path();
        let path_text = path.to_string_lossy().to_string();
        let review = session.files.get(path);
        let file_reviewed = review.is_some_and(|review| review.is_scope_reviewed());
        let keys = file.hunk_review_keys();
        for (index, (hunk, key)) in file.hunks.iter().zip(&keys).enumerate() {
            let (mut added, mut removed) = (0, 0);
            let mut changed = String::new();
            let mut text = String::with_capacity(hunk.header.len() + 1);
            text.push_str(&hunk.header);
            text.push('\n');
            for line in &hunk.lines {
                let sign = match line.origin {
                    LineOrigin::Addition => {
                        added += 1;
                        '+'
                    }
                    LineOrigin::Deletion => {
                        removed += 1;
                        '-'
                    }
                    LineOrigin::Context => ' ',
                };
                let content = line.raw_content.as_deref().unwrap_or(&line.content);
                text.push(sign);
                text.push_str(content);
                text.push('\n');
                if sign != ' ' {
                    changed.push(sign);
                    changed.push_str(content.trim());
                    changed.push('\n');
                }
            }
            let group = (added + removed > 0)
                .then(|| format!("{:012x}", crate::hash::fnv1a_64(changed.as_bytes()) >> 16));
            if let Some(group) = &group {
                *group_counts.entry(group.clone()).or_insert(0) += 1;
            }

            let key_reviewed = review.is_some_and(|review| review.reviewed_hunks.contains(key));
            let mark = review.and_then(|review| review.agent_mark(key));
            let reviewed = key_reviewed || file_reviewed;
            let reviewed_by = match (mark, reviewed) {
                (Some(_), _) => Some("agent"),
                (None, true) => Some("user"),
                (None, false) => None,
            };
            let too_long = added + removed > HUNK_TEXT_MAX_CHANGED_LINES;
            hunks.push((
                HunkOutput {
                    id: format!("{path_text}@{key}"),
                    path: path_text.clone(),
                    hunk: index + 1,
                    old_start: hunk.old_start,
                    old_lines: hunk.old_count,
                    new_start: hunk.new_start,
                    new_lines: hunk.new_count,
                    added,
                    removed,
                    reviewed,
                    reviewed_by,
                    agent: mark.map(|mark| mark.by.clone()),
                    reason: mark.map(|mark| mark.reason.clone()),
                    file_reviewed: file_reviewed && !key_reviewed,
                    comments: review.map_or(0, |review| review.hunk_live_comment_count(hunk)),
                    group: None,
                    text: (!too_long).then_some(text),
                    truncated: too_long,
                },
                group,
            ));
        }
    }

    let progress = HunksProgress {
        hunks: hunks.len(),
        reviewed: hunks.iter().filter(|(hunk, _)| hunk.reviewed).count(),
        agent_marked: hunks
            .iter()
            .filter(|(hunk, _)| hunk.reviewed_by == Some("agent"))
            .count(),
    };
    let hunks = hunks
        .into_iter()
        .map(|(mut hunk, group)| {
            hunk.group = group.filter(|group| group_counts.get(group).copied().unwrap_or(0) > 1);
            hunk
        })
        .filter(|hunk| {
            filter
                .path_prefix
                .is_none_or(|prefix| hunk.path.starts_with(prefix))
                && !(filter.unreviewed && hunk.reviewed)
        })
        .collect();
    Ok(HunksOutput {
        session: session_path.display().to_string(),
        head_sha: head_sha.to_string(),
        progress,
        hunks,
    })
}

fn line_location(path: &str, start_line: u32, end_line: u32, side: Option<LineSide>) -> String {
    let line = if start_line == end_line {
        start_line.to_string()
    } else {
        format!("{start_line}-{end_line}")
    };
    match side {
        Some(LineSide::Old) => format!("{path}:{line} [old]"),
        _ => format!("{path}:{line}"),
    }
}

fn target_location(target: &CommentTarget) -> String {
    match target {
        CommentTarget::Review => "review".to_string(),
        CommentTarget::File { path } => path.display().to_string(),
        CommentTarget::Line { path, line, side } => {
            line_location(&path.to_string_lossy(), *line, *line, Some(*side))
        }
        CommentTarget::LineRange { path, range, side } => {
            line_location(&path.to_string_lossy(), range.start, range.end, Some(*side))
        }
    }
}

fn side_id(side: Option<LineSide>) -> Option<&'static str> {
    match side {
        Some(LineSide::Old) => Some("old"),
        Some(LineSide::New) => Some("new"),
        None => None,
    }
}

fn lifecycle_id(state: CommentLifecycleState) -> &'static str {
    match state {
        CommentLifecycleState::LocalDraft => "local_draft",
        CommentLifecycleState::PushedDraft => "pushed_draft",
        CommentLifecycleState::Submitted => "submitted",
    }
}

#[derive(Debug, Serialize)]
struct OpenOutput {
    slug: String,
    path: String,
    head_sha: String,
    created: bool,
    carried: bool,
    files: Vec<String>,
}

impl From<EnsuredPrSession> for OpenOutput {
    fn from(ensured: EnsuredPrSession) -> Self {
        let mut files: Vec<String> = ensured
            .session
            .files
            .keys()
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        files.sort();
        Self {
            slug: Slug::from(&ensured.key).to_string(),
            path: ensured.path.display().to_string(),
            head_sha: ensured.key.head_sha,
            created: ensured.created,
            carried: ensured.carried,
            files,
        }
    }
}

#[derive(Debug, Serialize)]
struct SessionSummaryOutput {
    slug: String,
    kind: &'static str,
    path: String,
    updated_at: String,
    comment_count: usize,
    reviewed_count: usize,
    file_count: usize,
    anchor: String,
    active: bool,
}

impl From<SessionSummary> for SessionSummaryOutput {
    fn from(summary: SessionSummary) -> Self {
        Self {
            slug: summary.slug,
            kind: summary.kind.id(),
            path: summary.session_ref.path().display().to_string(),
            updated_at: summary.updated_at.to_rfc3339(),
            comment_count: summary.comment_count,
            reviewed_count: summary.reviewed_count,
            file_count: summary.file_count,
            anchor: summary.anchor,
            active: summary.active,
        }
    }
}

#[derive(Debug, Serialize)]
struct CommentOutput {
    id: String,
    location: String,
    path: Option<String>,
    start_line: Option<u32>,
    end_line: Option<u32>,
    side: Option<&'static str>,
    comment_type: String,
    author: String,
    lifecycle_state: &'static str,
    created_at: String,
    content: String,
    /// First comment of the thread this comment replies to. Absent for a
    /// comment that starts a thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    /// The reviewer dismissed this comment's thread: do not raise the same
    /// finding again, and do not delete it. Absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    dismissed: bool,
}

impl CommentOutput {
    fn from_target(target: &CommentTarget, comment: &Comment) -> Self {
        let (path, start_line, end_line, side) = match target {
            CommentTarget::Review => (None, None, None, None),
            CommentTarget::File { path } => (Some(path.display().to_string()), None, None, None),
            CommentTarget::Line { path, line, side } => (
                Some(path.display().to_string()),
                Some(*line),
                Some(*line),
                Some(*side),
            ),
            CommentTarget::LineRange { path, range, side } => (
                Some(path.display().to_string()),
                Some(range.start),
                Some(range.end),
                Some(*side),
            ),
        };
        Self::from_parts(
            target_location(target),
            path,
            start_line,
            end_line,
            side,
            comment,
        )
    }

    fn from_parts(
        location: String,
        path: Option<String>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        side: Option<LineSide>,
        comment: &Comment,
    ) -> Self {
        Self {
            id: comment.id.clone(),
            location,
            path,
            start_line,
            end_line,
            side: side_id(side),
            comment_type: comment.comment_type.id().to_string(),
            author: comment.author.clone(),
            lifecycle_state: lifecycle_id(comment.lifecycle_state),
            created_at: comment.created_at.to_rfc3339(),
            content: comment.content.clone(),
            reply_to: comment.reply_to.clone(),
            dismissed: comment.dismissed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    use crate::model::{FileStatus, SessionDiffSource};

    fn test_session(repo_path: PathBuf) -> ReviewSession {
        let mut session = ReviewSession::new(
            repo_path,
            "abc1234".to_string(),
            Some("main".to_string()),
            SessionDiffSource::WorkingTree,
        );
        session.add_file(PathBuf::from("src/main.rs"), FileStatus::Modified, 0);
        session
    }

    #[test]
    fn should_build_review_comment_target_by_default() {
        let target = build_comment_target(None, None, None, LineSideArg::New).unwrap();
        assert!(matches!(target, CommentTarget::Review));
    }

    #[test]
    fn should_build_line_range_comment_target() {
        let target = build_comment_target(
            Some(PathBuf::from("src/main.rs")),
            Some(12),
            Some(10),
            LineSideArg::Old,
        )
        .unwrap();

        assert!(matches!(
            target,
            CommentTarget::LineRange {
                range: LineRange { start: 10, end: 12 },
                side: LineSide::Old,
                ..
            }
        ));
    }

    #[test]
    fn should_reject_zero_line() {
        let err = build_comment_target(
            Some(PathBuf::from("src/main.rs")),
            Some(0),
            None,
            LineSideArg::New,
        )
        .unwrap_err();
        assert!(matches!(err, TuicrError::InvalidInput(_)));
    }

    #[test]
    fn should_build_add_request_from_flat_json_payload() {
        let parts = build_add_request_parts(AddCommentOptions {
            input: Some(
                r#"{"file":"src/main.rs","line":42,"side":"old","type":"issue","content":"fix it"}"#
                    .to_string(),
            ),
            comment_type: "note".to_string(),
            file: None,
            line: None,
            end_line: None,
            side: LineSideArg::New,
            username: None,
            content: None,
        })
        .unwrap();

        assert_eq!(parts.comment_type, "issue");
        assert_eq!(parts.content, "fix it");
        assert!(matches!(
            parts.target,
            CommentTarget::Line {
                path,
                line: 42,
                side: LineSide::Old,
            } if path.as_path() == Path::new("src/main.rs")
        ));
    }

    #[test]
    fn should_build_add_request_from_nested_json_payload() {
        let parts = build_add_request_parts(AddCommentOptions {
            input: Some(
                r#"{"comment_type":"suggestion","content":"collapse this","target":{"type":"line_range","file":"src/main.rs","start_line":5,"end_line":7}}"#
                    .to_string(),
            ),
            comment_type: "note".to_string(),
            file: None,
            line: None,
            end_line: None,
            side: LineSideArg::New,
            username: None,
            content: None,
        })
        .unwrap();

        assert_eq!(parts.comment_type, "suggestion");
        assert!(matches!(
            parts.target,
            CommentTarget::LineRange {
                range: LineRange { start: 5, end: 7 },
                side: LineSide::New,
                ..
            }
        ));
    }

    fn save_pr_session(store: &ReviewStore) -> SessionRef {
        use crate::forge::traits::{ForgeRepository, PrSessionKey};

        let key = PrSessionKey::new(
            ForgeRepository::github("github.com", "slatedb", "slatedb"),
            1745,
            "43e3566924690c06a45b2177b4dd2df59a0f09c6".to_string(),
        );
        let mut session = ReviewSession::new(
            PathBuf::from("forge:github.com/slatedb/slatedb"),
            key.head_sha.clone(),
            Some("reviews".to_string()),
            SessionDiffSource::PullRequest,
        );
        session.pr_session_key = Some(key);
        store.save_review(&session).unwrap()
    }

    #[test]
    fn should_find_pr_session_by_repo_coordinate() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let session_ref = save_pr_session(&store);

        // A bare repo coordinate surfaces the PR session and emits its slug.
        let listed = store
            .list_sessions_for_repo(Path::new("slatedb/slatedb"))
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].slug, "gh:slatedb/slatedb/pr/1745");
        assert_eq!(listed[0].kind, crate::review_store::SessionKind::Pr);

        // The emitted slug resolves the same way regardless of --repo.
        let resolved =
            resolve_session_ref(&store, Path::new("slatedb/slatedb"), &listed[0].slug).unwrap();
        assert_eq!(resolved, session_ref);
    }

    #[test]
    fn should_match_pr_session_via_forge_repo_path_coordinate() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        save_pr_session(&store);

        // The `forge:host/owner/repo` form (as stored on disk) also resolves.
        let listed = store
            .list_sessions_for_repo(Path::new("forge:github.com/slatedb/slatedb"))
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].slug, "gh:slatedb/slatedb/pr/1745");
    }

    #[test]
    fn should_not_match_pr_session_for_unrelated_repo() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        save_pr_session(&store);

        assert!(
            store
                .list_sessions_for_repo(Path::new("other/project"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn should_list_pr_session_in_list_all() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        save_pr_session(&store);

        let all = store.list_all_sessions().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].slug, "gh:slatedb/slatedb/pr/1745");
    }

    #[test]
    fn should_resolve_pr_session_by_slug_without_repo() {
        let temp = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let session_ref = save_pr_session(&store);

        // PR slugs are self-contained: `--repo` is irrelevant.
        let resolved =
            resolve_session_ref(&store, Path::new("."), "gh:slatedb/slatedb/pr/1745").unwrap();
        assert_eq!(resolved, session_ref);
    }

    #[test]
    fn should_error_for_unknown_pr_slug() {
        let temp = tempdir().unwrap();
        let reviews = temp.path().join("reviews");
        let store = ReviewStore::with_reviews_dir(&reviews);
        let err = resolve_session_ref(&store, Path::new("."), "gh:nope/nope/pr/9999").unwrap_err();
        assert!(matches!(err, TuicrError::InvalidInput(_)));
    }

    #[test]
    fn should_list_add_and_show_comments() {
        let temp = tempdir().unwrap();
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let reviews = temp.path().join("reviews");
        let store = ReviewStore::with_reviews_dir(&reviews);
        let session = test_session(repo.clone());
        let session_ref = store.save_review(&session).unwrap();

        let mut out = Vec::new();
        let sessions = store.list_sessions_for_repo(&repo).unwrap();
        assert_eq!(sessions.len(), 1);
        let slug = sessions[0].slug.clone();

        let resolved = resolve_session_ref(&store, &repo, &slug).unwrap();
        assert_eq!(resolved, session_ref);

        let comment = store
            .add_comment(
                &resolved,
                AddCommentRequest {
                    target: CommentTarget::Line {
                        path: PathBuf::from("src/main.rs"),
                        line: 42,
                        side: LineSide::New,
                    },
                    content: "check this".to_string(),
                    comment_type: CommentType::from_id("issue"),
                    author: "review-agent".to_string(),
                    commit_id: None,
                },
            )
            .unwrap();

        let loaded = store.get_review(&session_ref).unwrap();
        let comments = collect_comments(&loaded);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].id, comment.id);
        assert_eq!(comments[0].location, "src/main.rs:42");
        assert_eq!(comments[0].comment_type, "issue");
        assert_eq!(comments[0].author, "review-agent");

        show_comments(&session_ref.path().display().to_string(), &repo, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value[0]["comment_type"], "issue");
        assert_eq!(value[0]["author"], "review-agent");
        assert_eq!(value[0]["location"], "src/main.rs:42");
        assert_eq!(value[0]["content"], "check this");
    }

    /// Every CLI command that can empty a session must leave it in place
    /// while a running tuicr has it open (#769).
    #[test]
    fn should_keep_an_open_session_when_any_cli_command_empties_it() {
        type MakeCommand = fn(String, String, PathBuf) -> ReviewCommand;
        let cases: [(&str, MakeCommand); 3] = [
            ("delete", |session, comment_id, repo| {
                ReviewCommand::Delete {
                    session,
                    comment_id,
                    repo,
                    force: false,
                }
            }),
            ("clearc", |session, _, repo| ReviewCommand::Clearc {
                session,
                repo,
                types: Vec::new(),
            }),
            ("clear", |session, _, repo| ReviewCommand::Clear {
                session,
                repo,
            }),
        ];
        for (name, make_command) in cases {
            // given — a session with one comment, open in a running TUI
            let temp = tempdir().unwrap();
            let repo = temp.path().join("repo");
            std::fs::create_dir_all(&repo).unwrap();
            let reviews = temp.path().join("reviews");
            storage::set_test_reviews_dir(Some(reviews.clone()));
            let store = ReviewStore::with_reviews_dir(&reviews);
            let session = test_session(repo.clone());
            let session_ref = store.save_review(&session).unwrap();
            let comment = store
                .add_comment(
                    &session_ref,
                    AddCommentRequest {
                        target: CommentTarget::Review,
                        content: "question?".to_string(),
                        comment_type: CommentType::from_id("note"),
                        author: "reviewer".to_string(),
                        commit_id: None,
                    },
                )
                .unwrap();
            storage::mark_session_active_in_dir(&session, session_ref.path(), &reviews).unwrap();
            let session_arg = session_ref.path().display().to_string();

            // when — an agent removes the last comment through the CLI
            let result = run_with_writer(
                make_command(session_arg, comment.id, repo.clone()),
                &mut Vec::new(),
            );

            // then — the file stays, so the TUI and the agent keep sharing it
            let kept = session_ref.path().exists();
            storage::set_test_reviews_dir(None);
            result.unwrap_or_else(|e| panic!("review {name} failed: {e}"));
            assert!(kept, "review {name} must keep an open session");
            assert!(
                store
                    .get_review(&session_ref)
                    .unwrap()
                    .review_comments
                    .is_empty(),
                "review {name} must still remove the comment"
            );
        }
    }

    fn config_with_types(ids: &[&str]) -> config::AppConfig {
        config::AppConfig {
            comment_types: Some(
                ids.iter()
                    .map(|id| config::CommentTypeConfig {
                        id: (*id).to_string(),
                        ..Default::default()
                    })
                    .collect(),
            ),
            ..Default::default()
        }
    }

    #[test]
    fn should_warn_when_type_is_not_configured() {
        // given a config declaring note and issue
        let config = config_with_types(&["note", "issue"]);

        // when a typo slips through
        let warning = unknown_comment_type_warning(&CommentType::from_id("isue"), Some(&config));

        // then the id and the valid ids are both named
        let warning = warning.expect("an unconfigured type should warn");
        assert!(warning.contains("'isue'"), "got {warning}");
        assert!(warning.contains("note, issue"), "got {warning}");
    }

    #[test]
    fn should_not_warn_for_a_configured_type() {
        let config = config_with_types(&["note", "issue"]);
        assert!(
            unknown_comment_type_warning(&CommentType::from_id("issue"), Some(&config)).is_none()
        );
    }

    #[test]
    fn should_not_warn_when_comment_types_are_unconfigured() {
        // `comment_types` is unset by default, which leaves every id but
        // `none` undefined. Warning there would fire on every typed comment
        // the agent skill documents, so an absent list means no opinion.
        assert!(unknown_comment_type_warning(&CommentType::from_id("issue"), None).is_none());
        assert!(
            unknown_comment_type_warning(
                &CommentType::from_id("issue"),
                Some(&config::AppConfig::default())
            )
            .is_none()
        );
    }

    #[test]
    fn should_not_warn_for_the_untyped_default() {
        // `--type none` is always valid and never carries a badge.
        let config = config_with_types(&["issue"]);
        assert!(
            unknown_comment_type_warning(&CommentType::from_id("none"), Some(&config)).is_none()
        );
    }

    #[test]
    fn should_still_store_a_comment_whose_type_is_unconfigured() {
        // given a session and a type no config declares
        let dir = tempdir().unwrap();
        let store = ReviewStore::with_reviews_dir(dir.path());
        let session = test_session(PathBuf::from("/tmp/repo"));
        let session_ref = store.save_review(&session).unwrap();

        // when
        let comment = store
            .add_comment(
                &session_ref,
                AddCommentRequest {
                    target: CommentTarget::File {
                        path: PathBuf::from("src/main.rs"),
                    },
                    content: "body".to_string(),
                    comment_type: CommentType::from_id("isue"),
                    author: "Codex".to_string(),
                    commit_id: None,
                },
            )
            .expect("an unconfigured type must not block the write");

        // then the warning is advisory only — the comment is still stored
        assert_eq!(comment.comment_type.id(), "isue");
    }

    #[test]
    fn should_include_author_in_add_comment_output() {
        let comment = Comment::new(
            "check this".to_string(),
            CommentType::from_id("issue"),
            Some(LineSide::New),
        )
        .with_author("review-agent");
        let value = serde_json::to_value(CommentOutput::from_target(
            &CommentTarget::Line {
                path: PathBuf::from("src/main.rs"),
                line: 42,
                side: LineSide::New,
            },
            &comment,
        ))
        .unwrap();
        assert_eq!(value["author"], "review-agent");
    }

    // ---- review open ----------------------------------------------------------

    const HEAD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HEAD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const PR_SLUG: &str = "gh:octo/demo/pr/7";

    /// Points the thread's reviews dir at a temp dir for one test.
    struct ReviewsDirGuard {
        _temp: tempfile::TempDir,
    }

    impl Drop for ReviewsDirGuard {
        fn drop(&mut self) {
            storage::set_test_reviews_dir(None);
        }
    }

    fn with_reviews_dir() -> ReviewsDirGuard {
        let temp = tempdir().unwrap();
        storage::set_test_reviews_dir(Some(temp.path().join("reviews")));
        ReviewsDirGuard { _temp: temp }
    }

    /// PR octo/demo#7 at `head`: `src/same.rs` is the same at every head,
    /// `src/changed.rs` gains the line `changed_to`.
    fn opened_pr(head: &str, changed_to: &str) -> OpenedPullRequest {
        let patch = format!(
            "diff --git a/src/same.rs b/src/same.rs\n\
             index 1111111..2222222 100644\n\
             --- a/src/same.rs\n\
             +++ b/src/same.rs\n\
             @@ -1,2 +1,2 @@\n \
             fn same() {{\n\
             -    old();\n\
             +    new();\n\
             diff --git a/src/changed.rs b/src/changed.rs\n\
             index 3333333..4444444 100644\n\
             --- a/src/changed.rs\n\
             +++ b/src/changed.rs\n\
             @@ -1,2 +1,2 @@\n \
             fn changed() {{\n\
             -    before();\n\
             +    {changed_to}();\n"
        );
        opened_pr_with_patch(head, &patch)
    }

    /// PR octo/demo#7 at `head` with the diff `patch`.
    fn opened_pr_with_patch(head: &str, patch: &str) -> OpenedPullRequest {
        use crate::forge::traits::{
            ForgeRepository, PullRequestDetails, PullRequestInfo, PullRequestReviewMetadata,
        };

        let details = PullRequestDetails {
            repository: ForgeRepository::github("github.com", "octo", "demo"),
            number: 7,
            title: "Add greeting".to_string(),
            url: "https://github.com/octo/demo/pull/7".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            author: Some("alice".to_string()),
            head_ref_name: "feature".to_string(),
            base_ref_name: "main".to_string(),
            head_sha: head.to_string(),
            base_sha: "1111111111111111111111111111111111111111".to_string(),
            body: String::new(),
            updated_at: None,
            closed: false,
            merged_at: None,
            diff_start_sha: None,
        };
        crate::forge::pr_open::prepare_open_pr(
            details.clone(),
            crate::vcs::diff_parser::git_fixture_file_patches(patch),
            Vec::new(),
            PullRequestReviewMetadata::default(),
            PullRequestInfo::from_details(details),
            None,
        )
        .unwrap()
    }

    fn line_contents(session: &ReviewSession, path: &str, line: u32) -> Vec<String> {
        session.files[&PathBuf::from(path)]
            .line_comments
            .get(&line)
            .map(|comments| comments.iter().map(|c| c.content.clone()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn should_create_a_pr_session_that_its_slug_resolves_and_add_writes_to() {
        // given no session for the PR
        let _dir = with_reviews_dir();

        // when review open runs
        let ensured = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        let output = serde_json::to_value(OpenOutput::from(ensured)).unwrap();

        // then a session file exists at the PR head, listing the PR's files
        assert_eq!(output["slug"], PR_SLUG);
        assert_eq!(output["head_sha"], HEAD_A);
        assert_eq!(output["created"], true);
        assert_eq!(output["carried"], false);
        assert_eq!(
            output["files"],
            serde_json::json!(["src/changed.rs", "src/same.rs"])
        );
        let path = PathBuf::from(output["path"].as_str().unwrap());
        assert!(path.exists());
        // and the slug resolves to it, so `review add` can write a comment
        let resolved = ReviewStore::new().resolve_pr_session(PR_SLUG).unwrap();
        assert_eq!(resolved, Some(SessionRef::from_path(path.clone())));
        run_with_writer(
            ReviewCommand::Add {
                session: PR_SLUG.to_string(),
                input: None,
                repo: PathBuf::from("."),
                comment_type: "none".to_string(),
                file: Some(PathBuf::from("src/same.rs")),
                line: Some(2),
                end_line: None,
                side: LineSideArg::New,
                username: Some("agent".to_string()),
                reply_to: None,
                content: Some("agent note".to_string()),
            },
            &mut Vec::new(),
        )
        .unwrap();
        let saved = storage::load_session(&path).unwrap();
        assert_eq!(line_contents(&saved, "src/same.rs", 2), vec!["agent note"]);
    }

    #[test]
    fn should_return_the_existing_session_unchanged_when_opened_again() {
        // given a session at the PR head holding a comment
        let _dir = with_reviews_dir();
        let first = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        let store = ReviewStore::new();
        store
            .add_comment(
                &SessionRef::from_path(first.path.clone()),
                AddCommentRequest {
                    target: CommentTarget::Line {
                        path: PathBuf::from("src/same.rs"),
                        line: 2,
                        side: LineSide::New,
                    },
                    content: "kept".to_string(),
                    comment_type: CommentType::from_id("none"),
                    author: "agent".to_string(),
                    commit_id: None,
                },
            )
            .unwrap();
        let bytes = fs::read(&first.path).unwrap();
        let modified = fs::metadata(&first.path).unwrap().modified().unwrap();

        // when review open runs again at the same head, with a configured
        // visibility
        let again = ensure_pr_session(opened_pr(HEAD_A, "first"), Some(PrCommentsVisibility::Hide))
            .unwrap();

        // then it reports the same file and leaves it as it was
        assert!(!again.created);
        assert!(!again.carried);
        assert_eq!(again.path, first.path);
        assert_eq!(fs::read(&again.path).unwrap(), bytes);
        assert_eq!(
            fs::metadata(&again.path).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(
            line_contents(&again.session, "src/same.rs", 2),
            vec!["kept"]
        );
        assert_eq!(
            again.session.remote_comments_visibility,
            PrCommentsVisibility::Unresolved
        );
    }

    #[test]
    fn should_list_the_files_of_an_existing_narrowed_session() {
        // given a session at the PR head narrowed to one commit, holding
        // only one of the PR's files
        let _dir = with_reviews_dir();
        let mut narrowed = opened_pr(HEAD_A, "first").session;
        narrowed.files.remove(&PathBuf::from("src/changed.rs"));
        narrowed.commit_selection_range = Some((0, 0));
        ReviewStore::new().save_review(&narrowed).unwrap();

        // when review open runs at that head
        let ensured = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();

        // then the persisted session is reported, with its own files
        assert!(!ensured.created);
        let output = serde_json::to_value(OpenOutput::from(ensured)).unwrap();
        assert_eq!(output["files"], serde_json::json!(["src/same.rs"]));
    }

    #[test]
    fn should_seed_a_new_session_with_the_configured_visibility() {
        // given no session for the PR
        let _dir = with_reviews_dir();

        // when review open runs with `pr_comments_visibility = "hide"`
        let ensured =
            ensure_pr_session(opened_pr(HEAD_A, "first"), Some(PrCommentsVisibility::Hide))
                .unwrap();

        // then the saved session starts hidden, as `tuicr pr` would save it
        let saved = storage::load_session(&ensured.path).unwrap();
        assert_eq!(saved.remote_comments_visibility, PrCommentsVisibility::Hide);
    }

    #[test]
    fn should_carry_the_review_of_an_older_head_into_a_new_session() {
        // given a session at head A with marks, drafts and a submitted comment
        let _dir = with_reviews_dir();
        let old = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        let mut session = old.session.clone();
        let same = session
            .files
            .get_mut(&PathBuf::from("src/same.rs"))
            .unwrap();
        same.mark_scope_reviewed();
        same.add_line_comment(
            2,
            Comment::new(
                "draft on same".to_string(),
                CommentType::from_id("none"),
                Some(LineSide::New),
            ),
        );
        session
            .files
            .get_mut(&PathBuf::from("src/changed.rs"))
            .unwrap()
            .add_line_comment(
                2,
                Comment::new(
                    "draft on changed".to_string(),
                    CommentType::from_id("none"),
                    Some(LineSide::New),
                ),
            );
        session.review_comments.push(Comment::new(
            "review draft".to_string(),
            CommentType::from_id("none"),
            None,
        ));
        let mut submitted =
            Comment::new("submitted".to_string(), CommentType::from_id("none"), None);
        submitted.lifecycle_state = CommentLifecycleState::Submitted;
        session.review_comments.push(submitted);
        session.pr_description_reviewed = true;
        session.remote_comments_visibility = PrCommentsVisibility::All;
        ReviewStore::new().save_review(&session).unwrap();

        // when the PR moves to head B, which changes src/changed.rs, and
        // review open runs with `pr_comments_visibility = "hide"`
        let ensured = ensure_pr_session(
            opened_pr(HEAD_B, "second"),
            Some(PrCommentsVisibility::Hide),
        )
        .unwrap();

        // then a new session at head B carries the review forward
        assert!(ensured.created);
        assert!(ensured.carried);
        assert_ne!(ensured.path, old.path);
        let saved = storage::load_session(&ensured.path).unwrap();
        assert!(saved.is_file_scope_reviewed(&PathBuf::from("src/same.rs")));
        assert_eq!(
            line_contents(&saved, "src/same.rs", 2),
            vec!["draft on same"]
        );
        let changed = &saved.files[&PathBuf::from("src/changed.rs")];
        assert!(!saved.is_file_scope_reviewed(&PathBuf::from("src/changed.rs")));
        assert_eq!(
            changed
                .file_comments
                .iter()
                .map(|c| c.content.as_str())
                .collect::<Vec<_>>(),
            vec!["(was on line 2) draft on changed"]
        );
        // and a submitted comment stays behind
        assert_eq!(
            saved
                .review_comments
                .iter()
                .map(|c| c.content.as_str())
                .collect::<Vec<_>>(),
            vec!["review draft"]
        );
        assert!(saved.pr_description_reviewed);
        // and the configured visibility wins over the old head's, as in `tuicr pr`
        assert_eq!(saved.remote_comments_visibility, PrCommentsVisibility::Hide);
        // and the slug now resolves to the new head's file
        let resolved = ReviewStore::new().resolve_pr_session(PR_SLUG).unwrap();
        assert_eq!(resolved, Some(SessionRef::from_path(ensured.path.clone())));
    }

    #[test]
    fn should_parse_open_targets_like_tuicr_pr_and_pr_slugs() {
        use crate::forge::traits::{ForgeKind, ForgeRepository};

        let github = ForgeRepository::github("github.com", "octo", "demo");
        let cases = [
            ("7", None),
            ("octo/demo#7", Some(github.clone())),
            ("https://github.com/octo/demo/pull/7", Some(github.clone())),
            ("gh:octo/demo/pr/7", Some(github.clone())),
            (
                "gh:octo/demo/pr/7@ghe.example.com",
                Some(ForgeRepository::github("ghe.example.com", "octo", "demo")),
            ),
            (
                "ge:tools/core/pr/7@gerrit.example.org",
                Some(ForgeRepository {
                    kind: ForgeKind::Gerrit,
                    host: "gerrit.example.org".to_string(),
                    owner: "tools".to_string(),
                    name: "core".to_string(),
                }),
            ),
        ];
        for (input, repository) in cases {
            let parsed = parse_open_target(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(parsed.number, 7, "{input}");
            assert_eq!(parsed.repository, repository, "{input}");
        }
    }

    #[test]
    fn should_round_trip_a_session_slug_to_its_repository() {
        use crate::forge::traits::{ForgeKind, ForgeRepository};

        let repositories = [
            ForgeRepository::github("github.com", "octo", "demo"),
            ForgeRepository::github("ghe.example.com", "octo", "demo"),
            ForgeRepository {
                kind: ForgeKind::Gerrit,
                host: "gerrit.example.org".to_string(),
                owner: "tools".to_string(),
                name: "core".to_string(),
            },
        ];
        for repository in repositories {
            let key = PrSessionKey::new(repository.clone(), 7, HEAD_A);
            let slug = Slug::from(&key).to_string();
            let parsed = parse_open_target(&slug).unwrap();
            assert_eq!(parsed.repository, Some(repository), "{slug}");
        }
    }

    #[test]
    fn should_reject_a_hostless_gerrit_slug() {
        let err = parse_open_target("ge:tools/core/pr/7").unwrap_err();
        assert!(matches!(err, TuicrError::InvalidInput(_)), "{err}");
    }

    #[test]
    fn should_fail_without_writing_when_a_bare_number_has_no_forge_remote() {
        // given a directory with no forge remote
        let _dir = with_reviews_dir();
        let checkout = tempdir().unwrap();

        // when review open gets a bare number there
        let err = open_pr_session("7", checkout.path(), &mut Vec::new()).unwrap_err();

        // then it fails before any forge call and writes no session
        assert!(matches!(err, TuicrError::Forge(_)), "{err}");
        assert!(ReviewStore::new().list_all_sessions().unwrap().is_empty());
    }

    #[test]
    fn should_reject_a_repo_that_is_not_a_directory() {
        let err = open_pr_session("7", Path::new("octo/demo"), &mut Vec::new()).unwrap_err();
        assert!(matches!(err, TuicrError::InvalidInput(_)), "{err}");
    }

    // ---- review hunks / mark / unmark ----------------------------------------

    /// A patch of one file holding `hunks`, each given with its `@@` header.
    fn file_patch(path: &str, hunks: &[&str]) -> String {
        format!(
            "diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n{}",
            hunks.concat()
        )
    }

    fn import_hunk(owner: &str) -> String {
        format!("@@ -1,2 +1,3 @@\n use {owner};\n+use std::fmt;\n fn {owner}() {{}}\n")
    }

    /// `src/a.rs` and `src/b.rs` add the same import, `src/c.rs` adds 41
    /// lines, `src/d.rs` has a logic hunk and a unique one.
    fn hunks_pr(head: &str) -> OpenedPullRequest {
        let big: String = (0..41).map(|i| format!("+let v{i} = {i};\n")).collect();
        let patch = [
            file_patch("src/a.rs", &[&import_hunk("a")]),
            file_patch("src/b.rs", &[&import_hunk("b")]),
            file_patch(
                "src/c.rs",
                &[&format!("@@ -1,1 +1,42 @@\n fn c() {{}}\n{big}")],
            ),
            file_patch(
                "src/d.rs",
                &[
                    "@@ -10,3 +10,3 @@\n top();\n-    old();\n+    new();\n bottom();\n",
                    "@@ -50,2 +50,3 @@\n tail();\n+    extra();\n end();\n",
                ],
            ),
        ]
        .concat();
        opened_pr_with_patch(head, &patch)
    }

    fn hunks_json(
        opened: &OpenedPullRequest,
        session: &ReviewSession,
        filter: &HunkFilter,
    ) -> serde_json::Value {
        let output = build_hunks_output(
            Path::new("/sessions/s.json"),
            session,
            &opened.diff_files,
            HEAD_A,
            filter,
        )
        .unwrap();
        serde_json::to_value(output).unwrap()
    }

    fn hunk_of<'a>(json: &'a serde_json::Value, path: &str, hunk: u64) -> &'a serde_json::Value {
        json["hunks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["path"] == path && h["hunk"] == hunk)
            .unwrap_or_else(|| panic!("no hunk {hunk} of {path} in {json}"))
    }

    fn key_of(opened: &OpenedPullRequest, path: &str, hunk_idx: usize) -> String {
        opened
            .diff_files
            .iter()
            .find(|f| f.display_path() == &PathBuf::from(path))
            .unwrap()
            .hunk_review_key(hunk_idx)
            .unwrap()
    }

    #[test]
    fn should_describe_each_hunk_of_the_pr_diff() {
        // given a PR session with no marks
        let opened = hunks_pr(HEAD_A);

        // when the hunks are listed
        let json = hunks_json(&opened, &opened.session, &HunkFilter::default());

        // then they come in diff order with the key-based id, ranges and counts
        assert_eq!(json["session"], "/sessions/s.json");
        assert_eq!(json["head_sha"], HEAD_A);
        assert_eq!(
            json["progress"],
            serde_json::json!({"hunks": 5, "reviewed": 0, "agent_marked": 0})
        );
        let paths: Vec<_> = json["hunks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| (h["path"].as_str().unwrap(), h["hunk"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            paths,
            [
                ("src/a.rs", 1),
                ("src/b.rs", 1),
                ("src/c.rs", 1),
                ("src/d.rs", 1),
                ("src/d.rs", 2)
            ]
        );
        let first = hunk_of(&json, "src/a.rs", 1);
        assert_eq!(
            first["id"],
            format!("src/a.rs@{}", key_of(&opened, "src/a.rs", 0))
        );
        assert_eq!(first["reviewed"], false);
        assert_eq!(first["comments"], 0);
        assert_eq!(
            (first["old_start"].as_u64(), first["old_lines"].as_u64()),
            (Some(1), Some(2))
        );
        assert_eq!(
            (first["new_start"].as_u64(), first["new_lines"].as_u64()),
            (Some(1), Some(3))
        );
        assert_eq!(
            (first["added"].as_u64(), first["removed"].as_u64()),
            (Some(1), Some(0))
        );
        assert!(first.get("reviewed_by").is_none());
        // and the text is the unified diff of the hunk
        assert_eq!(
            first["text"],
            "@@ -1,2 +1,3 @@\n use a;\n+use std::fmt;\n fn a() {}\n"
        );
        let logic = hunk_of(&json, "src/d.rs", 1);
        assert_eq!(
            (logic["added"].as_u64(), logic["removed"].as_u64()),
            (Some(1), Some(1))
        );
        assert!(
            logic["text"]
                .as_str()
                .unwrap()
                .contains("-    old();\n+    new();")
        );
    }

    #[test]
    fn should_group_hunks_that_make_the_same_change_and_only_those() {
        let opened = hunks_pr(HEAD_A);

        let json = hunks_json(&opened, &opened.session, &HunkFilter::default());

        let a = hunk_of(&json, "src/a.rs", 1)["group"].clone();
        assert!(a.as_str().is_some_and(|group| group.len() == 12));
        assert_eq!(hunk_of(&json, "src/b.rs", 1)["group"], a);
        for (path, hunk) in [("src/c.rs", 1), ("src/d.rs", 1), ("src/d.rs", 2)] {
            assert!(hunk_of(&json, path, hunk).get("group").is_none(), "{path}");
        }
    }

    #[test]
    fn should_group_by_changed_lines_ignoring_context_and_surrounding_whitespace() {
        // given two hunks that add the same line with other context and indentation
        let patch = [
            file_patch(
                "src/x.rs",
                &["@@ -1,2 +1,3 @@\n one\n+    shared();\n two\n"],
            ),
            file_patch(
                "src/y.rs",
                &["@@ -7,2 +7,3 @@\n three\n+shared();  \n four\n"],
            ),
        ]
        .concat();
        let opened = opened_pr_with_patch(HEAD_A, &patch);

        let json = hunks_json(&opened, &opened.session, &HunkFilter::default());

        assert_eq!(
            hunk_of(&json, "src/x.rs", 1)["group"],
            hunk_of(&json, "src/y.rs", 1)["group"]
        );
        assert!(hunk_of(&json, "src/x.rs", 1)["group"].is_string());
    }

    #[test]
    fn should_leave_out_the_text_of_a_hunk_with_more_than_forty_changed_lines() {
        let opened = hunks_pr(HEAD_A);

        let json = hunks_json(&opened, &opened.session, &HunkFilter::default());

        let big = hunk_of(&json, "src/c.rs", 1);
        assert_eq!(big["added"], 41);
        assert_eq!(big["truncated"], true);
        assert!(big.get("text").is_none());
        assert!(hunk_of(&json, "src/a.rs", 1).get("truncated").is_none());
    }

    #[test]
    fn should_report_who_marked_each_hunk_reviewed() {
        // given an agent mark, a reviewer mark and a file-level mark
        let opened = hunks_pr(HEAD_A);
        let mut session = opened.session.clone();
        let (a_key, b_key) = (
            key_of(&opened, "src/a.rs", 0),
            key_of(&opened, "src/b.rs", 0),
        );
        session.mark_hunks_by_agent(&PathBuf::from("src/a.rs"), [a_key], "Claude", "Imports");
        session
            .get_file_mut(&PathBuf::from("src/b.rs"))
            .unwrap()
            .toggle_hunk_reviewed(b_key);
        session
            .get_file_mut(&PathBuf::from("src/d.rs"))
            .unwrap()
            .mark_scope_reviewed();

        // when
        let json = hunks_json(&opened, &session, &HunkFilter::default());

        // then
        let a = hunk_of(&json, "src/a.rs", 1);
        assert_eq!(a["reviewed"], true);
        assert_eq!(a["reviewed_by"], "agent");
        assert_eq!(a["agent"], "Claude");
        assert_eq!(a["reason"], "Imports");
        let b = hunk_of(&json, "src/b.rs", 1);
        assert_eq!(
            (&b["reviewed"], &b["reviewed_by"]),
            (&true.into(), &"user".into())
        );
        assert!(b.get("agent").is_none() && b.get("file_reviewed").is_none());
        let d = hunk_of(&json, "src/d.rs", 2);
        assert_eq!(
            (&d["reviewed"], &d["reviewed_by"]),
            (&true.into(), &"user".into())
        );
        assert_eq!(d["file_reviewed"], true);
        assert_eq!(hunk_of(&json, "src/c.rs", 1)["reviewed"], false);
        // and progress counts file-level hunks as reviewed
        assert_eq!(
            json["progress"],
            serde_json::json!({"hunks": 5, "reviewed": 4, "agent_marked": 1})
        );
    }

    #[test]
    fn should_count_local_line_comments_inside_each_hunk_by_side() {
        // given comments in src/d.rs: new side in hunk 1, old side in hunk 1,
        // a range reaching into hunk 2, a dismissed one, and one outside both
        let opened = hunks_pr(HEAD_A);
        let mut session = opened.session.clone();
        let review = session.get_file_mut(&PathBuf::from("src/d.rs")).unwrap();
        let note = |side: LineSide| {
            Comment::new("n".to_string(), CommentType::from_id("note"), Some(side))
        };
        review.add_line_comment(11, note(LineSide::New));
        review.add_line_comment(12, note(LineSide::Old));
        review.add_line_comment(
            51,
            Comment::new_with_range(
                "r".to_string(),
                CommentType::from_id("note"),
                Some(LineSide::New),
                LineRange::new(49, 51),
            ),
        );
        let mut dismissed = note(LineSide::New);
        dismissed.dismissed = true;
        review.add_line_comment(11, dismissed);
        review.add_line_comment(30, note(LineSide::New));
        // new side 12 is inside the new range 10..12, old side 12 inside 10..12,
        // but old side 13 is not
        review.add_line_comment(13, note(LineSide::Old));

        // when
        let json = hunks_json(&opened, &session, &HunkFilter::default());

        // then
        assert_eq!(hunk_of(&json, "src/d.rs", 1)["comments"], 2);
        assert_eq!(hunk_of(&json, "src/d.rs", 2)["comments"], 1);
        assert_eq!(hunk_of(&json, "src/a.rs", 1)["comments"], 0);
    }

    #[test]
    fn should_filter_hunks_by_path_prefix_and_reviewed_state_keeping_whole_pr_progress() {
        let opened = hunks_pr(HEAD_A);
        let mut session = opened.session.clone();
        session.mark_hunks_by_agent(
            &PathBuf::from("src/d.rs"),
            [key_of(&opened, "src/d.rs", 0)],
            "Claude",
            "Imports",
        );

        let by_path = hunks_json(
            &opened,
            &session,
            &HunkFilter {
                path_prefix: Some("src/d"),
                unreviewed: false,
            },
        );
        let unreviewed = hunks_json(
            &opened,
            &session,
            &HunkFilter {
                path_prefix: Some("src/d"),
                unreviewed: true,
            },
        );

        assert_eq!(by_path["hunks"].as_array().unwrap().len(), 2);
        let left = unreviewed["hunks"].as_array().unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0]["hunk"], 2);
        assert_eq!(
            unreviewed["progress"],
            serde_json::json!({"hunks": 5, "reviewed": 1, "agent_marked": 1})
        );
    }

    #[test]
    fn should_fail_when_the_pr_moved_past_the_session_head() {
        let opened = hunks_pr(HEAD_A);

        let err = build_hunks_output(
            Path::new("/sessions/s.json"),
            &opened.session,
            &opened.diff_files,
            HEAD_B,
            &HunkFilter::default(),
        )
        .unwrap_err();

        assert!(matches!(err, TuicrError::InvalidInput(_)), "{err}");
        assert!(err.to_string().contains("tuicr review open"), "{err}");
    }

    #[test]
    fn should_list_hunks_for_pr_sessions_only() {
        let temp = tempdir().unwrap();
        let repo = temp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let store = ReviewStore::with_reviews_dir(temp.path().join("reviews"));
        let session_ref = store.save_review(&test_session(repo.clone())).unwrap();

        let err = run_with_writer(
            ReviewCommand::Hunks {
                session: session_ref.path().display().to_string(),
                repo,
                path: None,
                unreviewed: false,
            },
            &mut Vec::new(),
        )
        .unwrap_err();

        assert!(matches!(err, TuicrError::InvalidInput(_)));
        assert!(err.to_string().contains("PR sessions only"), "{err}");
    }

    fn run_json(command: ReviewCommand) -> serde_json::Value {
        let mut out = Vec::new();
        run_with_writer(command, &mut out).unwrap();
        serde_json::from_slice(&out).unwrap()
    }

    fn mark_command(ids: Vec<String>, reason: &str) -> ReviewCommand {
        ReviewCommand::Mark {
            session: PR_SLUG.to_string(),
            reason: reason.to_string(),
            username: Some("Claude".to_string()),
            repo: PathBuf::from("."),
            ids,
        }
    }

    fn unmark_command(ids: Vec<String>, reason: Option<&str>, all: bool) -> ReviewCommand {
        ReviewCommand::Unmark {
            session: PR_SLUG.to_string(),
            repo: PathBuf::from("."),
            reason: reason.map(str::to_string),
            all,
            ids,
        }
    }

    #[test]
    fn should_mark_and_unmark_hunks_of_a_pr_session_through_the_cli() {
        // given a PR session where the reviewer marked one hunk
        let _dir = with_reviews_dir();
        let opened = hunks_pr(HEAD_A);
        let ensured = ensure_pr_session(hunks_pr(HEAD_A), None).unwrap();
        let a = format!("src/a.rs@{}", key_of(&opened, "src/a.rs", 0));
        let b = format!("src/b.rs@{}", key_of(&opened, "src/b.rs", 0));
        let d1 = format!("src/d.rs@{}", key_of(&opened, "src/d.rs", 0));
        let d2 = format!("src/d.rs@{}", key_of(&opened, "src/d.rs", 1));
        let mut session = storage::load_session(&ensured.path).unwrap();
        session
            .get_file_mut(&PathBuf::from("src/b.rs"))
            .unwrap()
            .toggle_hunk_reviewed(key_of(&opened, "src/b.rs", 0));
        ReviewStore::new().save_review(&session).unwrap();

        // when an agent marks three hunks, one of them the reviewer's, one unknown
        let marked = run_json(mark_command(
            vec![a.clone(), b.clone(), d1.clone(), "src/zzz.rs@k".to_string()],
            "Imports",
        ));

        // then
        assert_eq!(
            marked,
            serde_json::json!({"marked": 2, "already_reviewed": 1, "unknown": ["src/zzz.rs@k"]})
        );
        let saved = storage::load_session(&ensured.path).unwrap();
        let mark = saved
            .agent_hunk_mark(&PathBuf::from("src/a.rs"), &key_of(&opened, "src/a.rs", 0))
            .unwrap();
        assert_eq!(
            (mark.by.as_str(), mark.reason.as_str()),
            ("Claude", "Imports")
        );
        assert_eq!(saved.agent_marked_hunk_count(), 2);

        // and a later mark of another hunk with an unmatched reason
        let again = run_json(mark_command(vec![d2.clone()], "Fixtures"));
        assert_eq!(
            again,
            serde_json::json!({"marked": 1, "already_reviewed": 0})
        );

        // when unmarking by id: one agent mark, the reviewer's mark, a hunk never marked
        let by_id = run_json(unmark_command(
            vec![a.clone(), b.clone(), "src/c.rs@zz".to_string()],
            None,
            false,
        ));
        assert_eq!(
            by_id,
            serde_json::json!({"unmarked": 1, "left_user_marks": 1, "not_marked": 1})
        );
        // by reason, an exact match
        let by_reason = run_json(unmark_command(Vec::new(), Some("Fixtures"), false));
        assert_eq!(by_reason["unmarked"], 1);
        // and all
        let all = run_json(unmark_command(Vec::new(), None, true));
        assert_eq!(all["unmarked"], 1);
        let saved = storage::load_session(&ensured.path).unwrap();
        assert_eq!(saved.agent_marked_hunk_count(), 0);
        assert!(
            saved.is_hunk_reviewed(&PathBuf::from("src/b.rs"), &key_of(&opened, "src/b.rs", 0))
        );
    }

    #[test]
    fn should_reject_a_mark_with_a_long_reason_or_a_malformed_id_without_writing() {
        let _dir = with_reviews_dir();
        let ensured = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        let bytes = fs::read(&ensured.path).unwrap();

        let long = run_with_writer(
            mark_command(vec!["src/same.rs@k".to_string()], &"x".repeat(121)),
            &mut Vec::new(),
        );
        let blank = run_with_writer(
            mark_command(vec!["src/same.rs@k".to_string()], "  "),
            &mut Vec::new(),
        );
        let malformed = run_with_writer(
            mark_command(vec!["src/same.rs".to_string()], "Imports"),
            &mut Vec::new(),
        );
        let no_selector = run_with_writer(unmark_command(Vec::new(), None, false), &mut Vec::new());

        assert!(long.unwrap_err().to_string().contains("short label"));
        assert!(matches!(blank, Err(TuicrError::InvalidInput(_))));
        assert!(matches!(malformed, Err(TuicrError::InvalidInput(_))));
        assert!(matches!(no_selector, Err(TuicrError::InvalidInput(_))));
        assert_eq!(fs::read(&ensured.path).unwrap(), bytes);
    }

    #[test]
    fn should_default_the_agent_name_and_remove_a_session_emptied_by_unmark() {
        // given a session that holds nothing but one agent mark
        let _dir = with_reviews_dir();
        let ensured = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        run_json(ReviewCommand::Mark {
            session: PR_SLUG.to_string(),
            reason: "Imports".to_string(),
            username: None,
            repo: PathBuf::from("."),
            ids: vec!["src/same.rs@k".to_string()],
        });
        let saved = storage::load_session(&ensured.path).unwrap();
        let (_, _, mark) = saved.agent_hunk_marks()[0];
        assert_eq!(mark.by, "agent");
        assert!(saved.has_reviewed_state());

        // when the mark is removed
        run_json(unmark_command(Vec::new(), None, true));

        // then the empty ephemeral session goes, like after `review delete`
        assert!(!ensured.path.exists());
    }

    fn guide_set(input: serde_json::Value) -> ReviewCommand {
        ReviewCommand::Guide {
            command: GuideCommand::Set {
                session: PR_SLUG.to_string(),
                repo: PathBuf::from("."),
                username: Some("Claude".to_string()),
                input: input.to_string(),
            },
        }
    }

    fn guide_show() -> ReviewCommand {
        ReviewCommand::Guide {
            command: GuideCommand::Show {
                session: PR_SLUG.to_string(),
                repo: PathBuf::from("."),
            },
        }
    }

    fn guide_clear() -> ReviewCommand {
        ReviewCommand::Guide {
            command: GuideCommand::Clear {
                session: PR_SLUG.to_string(),
                repo: PathBuf::from("."),
            },
        }
    }

    #[test]
    fn should_set_show_replace_and_clear_a_guide_through_the_cli() {
        // given a PR session
        let _dir = with_reviews_dir();
        let opened = hunks_pr(HEAD_A);
        let ensured = ensure_pr_session(hunks_pr(HEAD_A), None).unwrap();
        let a = format!("src/a.rs@{}", key_of(&opened, "src/a.rs", 0));
        let b = format!("src/b.rs@{}", key_of(&opened, "src/b.rs", 0));
        let stops = serde_json::json!([
            {"title": "Logic", "note": "The core.", "hunks": [b.clone()]},
            {"title": "Wiring", "hunks": [a.clone()]},
        ]);

        assert_eq!(run_json(guide_show()), serde_json::json!({"guide": null}));

        // when a guide is set
        let set = run_json(guide_set(
            serde_json::json!({"overview": " Read b first. ", "stops": stops}),
        ));

        // then
        assert_eq!(
            set,
            serde_json::json!({"stops": 2, "hunks": 2, "replaced": false})
        );
        let shown = run_json(guide_show());
        assert_eq!(
            shown,
            serde_json::json!({"guide": {"by": "Claude", "overview": "Read b first.", "stops": stops}})
        );

        // when it is set again
        let again = run_json(guide_set(serde_json::json!({"stops": [stops[0].clone()]})));
        assert_eq!(
            again,
            serde_json::json!({"stops": 1, "hunks": 1, "replaced": true})
        );

        // when it is cleared
        assert_eq!(
            run_json(guide_clear()),
            serde_json::json!({"cleared": true})
        );
        assert!(!ensured.path.exists(), "a session left empty is removed");
    }

    #[test]
    fn should_reject_a_bad_guide_without_writing() {
        let _dir = with_reviews_dir();
        let opened = hunks_pr(HEAD_A);
        let ensured = ensure_pr_session(hunks_pr(HEAD_A), None).unwrap();
        let a = format!("src/a.rs@{}", key_of(&opened, "src/a.rs", 0));
        run_json(guide_set(
            serde_json::json!({"stops": [{"title": "A", "hunks": [a.clone()]}]}),
        ));
        let bytes = fs::read(&ensured.path).unwrap();

        let unknown_field = run_with_writer(
            guide_set(
                serde_json::json!({"stops": [{"title": "A", "hunks": [a.clone()], "order": 1}]}),
            ),
            &mut Vec::new(),
        );
        let duplicate = run_with_writer(
            guide_set(serde_json::json!({"stops": [
                {"title": "A", "hunks": [a.clone()]},
                {"title": "B", "hunks": [a.clone()]},
            ]})),
            &mut Vec::new(),
        );
        let unknown_path = run_with_writer(
            guide_set(serde_json::json!({"stops": [{"title": "A", "hunks": ["src/zzz.rs@k"]}]})),
            &mut Vec::new(),
        );
        let malformed = run_with_writer(
            guide_set(serde_json::json!({"stops": [{"title": "A", "hunks": ["src/a.rs"]}]})),
            &mut Vec::new(),
        );

        let err = unknown_field.unwrap_err().to_string();
        assert!(err.contains("order"), "{err}");
        let err = duplicate.unwrap_err().to_string();
        assert!(err.contains("is in stops 1 and 2"), "{err}");
        let err = unknown_path.unwrap_err().to_string();
        assert!(err.contains("src/zzz.rs@k"), "{err}");
        assert!(matches!(malformed, Err(TuicrError::InvalidInput(_))));
        assert_eq!(fs::read(&ensured.path).unwrap(), bytes);
    }

    #[test]
    fn should_keep_an_open_session_when_unmark_empties_it() {
        let _dir = with_reviews_dir();
        let ensured = ensure_pr_session(opened_pr(HEAD_A, "first"), None).unwrap();
        run_json(mark_command(vec!["src/same.rs@k".to_string()], "Imports"));
        let reviews = storage::get_reviews_dir().unwrap();
        let session = storage::load_session(&ensured.path).unwrap();
        storage::mark_session_active_in_dir(&session, &ensured.path, &reviews).unwrap();

        run_json(unmark_command(Vec::new(), None, true));

        assert!(ensured.path.exists());
        assert!(
            !storage::load_session(&ensured.path)
                .unwrap()
                .has_reviewed_state()
        );
    }
}
