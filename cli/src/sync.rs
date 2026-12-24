//! `nut sync`: a one-shot sync of a local folder with a Nextcloud folder.
//!
//! Each local folder + remote folder + account combination is a folder pair with its own
//! state database under `<config dir>/sync/`, and a lock file that keeps two runs of the
//! same pair from overlapping.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, IsTerminal, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clap::{ArgMatches, Args, ValueEnum};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use nextcloud_client::{CredentialStore, NextcloudError};
use nextcloud_sync::{
    Action, ActionOutcome, CancelFlag, ConflictPolicy, DeletePolicy, EventCallback, FilterRule,
    FolderPair, PlanCounts, RunSummary, StateDb, StdFs, SyncError, SyncEvent, SyncMode,
    SyncOptions, sync_pair,
};
use serde::Serialize;

/// Exit status when every action was done.
pub const EXIT_OK: i32 = 0;
/// Exit status when the run could not start or stopped early (bad arguments, no account,
/// a scan or database error, a missing root folder).
pub const EXIT_FATAL: i32 = 1;
/// Exit status when some actions failed or were skipped; the next run retries them.
pub const EXIT_PARTIAL: i32 = 3;
/// Exit status when everything else worked but conflicts are left for you to resolve.
pub const EXIT_CONFLICTS: i32 = 4;
/// Exit status when another `nut sync` of the same folder pair is running.
pub const EXIT_LOCKED: i32 = 5;
/// Exit status when the run was cancelled with Ctrl-C.
pub const EXIT_CANCELLED: i32 = 130;

#[derive(Args, Debug, PartialEq)]
pub struct SyncArgs {
    /// Local folder to sync
    #[arg(value_name = "LOCAL")]
    pub local: PathBuf,

    /// Remote folder, relative to your Nextcloud files (e.g. "Photos/Phone")
    #[arg(value_name = "REMOTE")]
    pub remote: String,

    /// Account ID, label, or username to use (defaults to the active account)
    #[arg(short, long)]
    pub account: Option<String>,

    /// Which way changes flow
    #[arg(short, long, value_enum, default_value_t = ModeArg::TwoWay)]
    pub mode: ModeArg,

    /// Delete files on the other side when they are deleted on one side (in the directions
    /// the mode syncs). Without it, deleted files are copied back
    #[arg(long)]
    pub delete: bool,

    /// What to do when a file changed on both sides since the last sync
    #[arg(long, value_enum, value_name = "POLICY", default_value_t = ConflictArg::KeepBoth)]
    pub conflict: ConflictArg,

    /// Show what would be done without changing anything
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// List each change as it is made
    #[arg(short, long, conflicts_with = "quiet")]
    pub itemize_changes: bool,

    /// Skip paths matching PATTERN (repeatable; rules are checked in command-line order and
    /// the first match wins)
    #[arg(long, value_name = "PATTERN")]
    pub exclude: Vec<String>,

    /// Sync paths matching PATTERN even if a later --exclude matches them (repeatable)
    #[arg(long, value_name = "PATTERN")]
    pub include: Vec<String>,

    /// Read exclude patterns from FILE, one per line ("+ PATTERN" includes, "#" comments)
    #[arg(long, value_name = "FILE")]
    pub exclude_from: Vec<PathBuf>,

    /// Do not skip temporary, lock, and OS metadata files by default
    #[arg(long)]
    pub no_default_excludes: bool,

    /// Print the result as JSON
    #[arg(long, conflicts_with_all = ["quiet", "itemize_changes"])]
    pub json: bool,

    /// Print nothing unless something went wrong
    #[arg(short, long)]
    pub quiet: bool,

    /// Disable the terminal progress display
    #[arg(long)]
    pub no_progress: bool,
}

/// `--mode` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ModeArg {
    /// Copy local changes to the server; ignore server changes
    Upload,
    /// Copy server changes to the local folder; ignore local changes
    Download,
    /// Copy changes in both directions
    TwoWay,
    /// Make the server folder match the local folder, replacing server-side changes
    UploadMirror,
    /// Make the local folder match the server folder, replacing local changes
    DownloadMirror,
}

impl From<ModeArg> for SyncMode {
    fn from(mode: ModeArg) -> Self {
        match mode {
            ModeArg::Upload => SyncMode::UploadOnly,
            ModeArg::Download => SyncMode::DownloadOnly,
            ModeArg::TwoWay => SyncMode::TwoWay,
            ModeArg::UploadMirror => SyncMode::UploadMirror,
            ModeArg::DownloadMirror => SyncMode::DownloadMirror,
        }
    }
}

/// `--conflict` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ConflictArg {
    /// Keep both versions; one is renamed to a conflict copy
    KeepBoth,
    /// The local version wins
    PreferLocal,
    /// The server version wins
    PreferRemote,
    /// The version modified last wins (both are kept when that is unclear)
    NewestWins,
    /// Change nothing and report the conflict
    Defer,
}

impl From<ConflictArg> for ConflictPolicy {
    fn from(policy: ConflictArg) -> Self {
        match policy {
            ConflictArg::KeepBoth => ConflictPolicy::KeepBoth,
            ConflictArg::PreferLocal => ConflictPolicy::PreferLocal,
            ConflictArg::PreferRemote => ConflictPolicy::PreferRemote,
            ConflictArg::NewestWins => ConflictPolicy::NewestWins,
            ConflictArg::Defer => ConflictPolicy::Defer,
        }
    }
}

/// A failure that ends the command with a specific exit status.
#[derive(Debug)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    fn fatal(message: impl Into<String>) -> Self {
        Self {
            code: EXIT_FATAL,
            message: message.into(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<SyncError> for Failure {
    fn from(err: SyncError) -> Self {
        Self::fatal(err.to_string())
    }
}

impl From<NextcloudError> for Failure {
    fn from(err: NextcloudError) -> Self {
        Self::fatal(err.to_string())
    }
}

impl From<io::Error> for Failure {
    fn from(err: io::Error) -> Self {
        Self::fatal(err.to_string())
    }
}

/// The JSON printed by `--json`.
#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    account: &'a str,
    local: &'a str,
    remote: &'a str,
    mode: SyncMode,
    state_db: String,
    exit_code: i32,
    summary: &'a RunSummary,
}

/// Runs `nut sync` and returns the process exit status. Errors are printed here (as JSON
/// with `--json`).
pub async fn run(args: SyncArgs, matches: &ArgMatches) -> i32 {
    match sync(&args, matches).await {
        Ok(code) => code,
        Err(failure) => {
            if args.json {
                let report = serde_json::json!({
                    "error": failure.message,
                    "exit_code": failure.code,
                });
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                eprintln!("\x1b[1;31mError:\x1b[0m {failure}");
            }
            failure.code
        }
    }
}

async fn sync(args: &SyncArgs, matches: &ArgMatches) -> Result<i32, Failure> {
    let filters = filter_rules(matches)?;

    let (client, account_id) = match args.account.as_deref() {
        Some(query) => {
            let client = CredentialStore::create_client_for_account(query)?;
            let account = CredentialStore::find_account(query)?
                .ok_or_else(|| Failure::fatal(format!("Account '{query}' not found")))?;
            (client, account.id)
        }
        None => {
            let client = CredentialStore::create_client_for_default()?;
            let (account, _) = CredentialStore::get_default_credentials()?
                .ok_or_else(|| Failure::fatal("No default account configured"))?;
            (client, account.id)
        }
    };

    let local_root = resolve_local_root(&args.local)?;
    if local_root.exists() && !local_root.is_dir() {
        return Err(Failure::fatal(format!(
            "'{}' is not a folder",
            local_root.display()
        )));
    }
    let local_str = local_root
        .to_str()
        .ok_or_else(|| {
            Failure::fatal(format!(
                "The local path '{}' is not valid UTF-8",
                local_root.display()
            ))
        })?
        .to_string();

    let mut pair = FolderPair::new("", &account_id, &local_str, &args.remote);
    pair.id = pair_id(&account_id, &local_str, &pair.remote_root);
    pair.mode = args.mode.into();
    pair.delete_policy = if args.delete {
        DeletePolicy::Propagate
    } else {
        DeletePolicy::Never
    };
    pair.conflict_policy = args.conflict.into();
    pair.filters = filters;
    pair.use_default_filters = !args.no_default_excludes;
    pair.filter_set()?;

    let sync_dir = CredentialStore::config_dir()?.join("sync");
    fs::create_dir_all(&sync_dir)?;
    let _lock = acquire_lock(&sync_dir.join(format!("{}.lock", pair.id)))?;
    let db_path = sync_dir.join(format!("{}.db", pair.id));
    let db = StateDb::open(&db_path)?;
    db.save_pair(&pair)?;

    let human = !args.json && !args.quiet;
    if human {
        println!(
            "\x1b[1;34m==>\x1b[0m {} {} '{}' ({}, account {})",
            if args.dry_run {
                "Planning sync of"
            } else {
                "Syncing"
            },
            local_str,
            pair.remote_root,
            mode_label(pair.mode),
            account_id
        );
    }

    let show_progress = human && !args.dry_run && !args.no_progress && io::stderr().is_terminal();
    let bar = show_progress.then(progress_bar);
    let cancel = CancelFlag::new();
    watch_for_ctrl_c(cancel.clone());

    let options = SyncOptions {
        dry_run: args.dry_run,
        events: Some(event_handler(
            bar.clone(),
            args.itemize_changes && !args.dry_run,
        )),
        cancel,
        ..Default::default()
    };
    let result = sync_pair(
        &client,
        Arc::new(StdFs::new(&local_root)),
        &db,
        &pair,
        &options,
    )
    .await;
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }
    let summary = result?;
    let code = exit_code(&summary);

    if args.json {
        let report = JsonReport {
            account: &account_id,
            local: &local_str,
            remote: &pair.remote_root,
            mode: pair.mode,
            state_db: db_path.display().to_string(),
            exit_code: code,
            summary: &summary,
        };
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else if human {
        print!("{}", summary.report());
        if code == EXIT_CONFLICTS {
            println!(
                "Conflicts were left unresolved; rerun with --conflict keep-both, prefer-local or prefer-remote to settle them."
            );
        }
    } else if code != EXIT_OK {
        // Quiet mode stays silent on success, which suits cron (it mails any output).
        eprint!("{}", summary.report());
    }
    io::stdout().flush()?;
    Ok(code)
}

/// The exit status for a finished run.
pub fn exit_code(summary: &RunSummary) -> i32 {
    if summary.cancelled {
        return EXIT_CANCELLED;
    }
    let conflict_failed = summary.conflicts.iter().any(|c| {
        matches!(
            c.outcome,
            ActionOutcome::Failed { .. } | ActionOutcome::Skipped { .. }
        )
    });
    if !summary.errors.is_empty()
        || !summary.skipped.is_empty()
        || summary.not_started > 0
        || conflict_failed
    {
        EXIT_PARTIAL
    } else if summary
        .conflicts
        .iter()
        .any(|c| c.outcome == ActionOutcome::Deferred)
    {
        EXIT_CONFLICTS
    } else {
        EXIT_OK
    }
}

/// One `-i` line for a finished action, or `None` for state-only bookkeeping.
pub fn itemize_line(action: &Action, outcome: &ActionOutcome) -> Option<String> {
    if matches!(
        action,
        Action::RecordState { .. } | Action::ForgetState { .. }
    ) {
        return None;
    }
    let suffix = match outcome {
        ActionOutcome::Done => String::new(),
        ActionOutcome::Deferred => " [left for you to resolve]".into(),
        ActionOutcome::Skipped { reason } => format!(" [skipped: {reason}]"),
        ActionOutcome::Failed { error } => format!(" [failed: {error}]"),
    };
    Some(format!("{action}{suffix}"))
}

fn event_handler(bar: Option<ProgressBar>, itemize: bool) -> EventCallback {
    Arc::new(move |event| match event {
        SyncEvent::Planned { counts } => {
            if let Some(bar) = &bar {
                bar.set_length(total_actions(&counts));
                bar.set_position(0);
            }
        }
        SyncEvent::ActionStarted { action } => {
            if let Some(bar) = &bar {
                bar.set_message(action.path().to_string());
            }
        }
        SyncEvent::ActionFinished { action, outcome } => {
            if let Some(bar) = &bar {
                bar.inc(1);
            }
            if itemize && let Some(line) = itemize_line(&action, &outcome) {
                match &bar {
                    Some(bar) => bar.suspend(|| println!("{line}")),
                    None => println!("{line}"),
                }
            }
        }
        SyncEvent::Transfer { .. } | SyncEvent::Finished { .. } => {}
    })
}

fn total_actions(c: &PlanCounts) -> u64 {
    (c.create_folders
        + c.uploads
        + c.downloads
        + c.delete_local
        + c.delete_remote
        + c.conflicts
        + c.state_only) as u64
}

fn progress_bar() -> ProgressBar {
    let bar = ProgressBar::new(0);
    bar.set_draw_target(ProgressDrawTarget::stderr());
    bar.set_style(
        ProgressStyle::default_bar()
            .template("    {spinner} [{pos}/{len}] {wide_msg}")
            .unwrap(),
    );
    bar.set_message("Scanning…");
    bar.enable_steady_tick(Duration::from_millis(120));
    bar
}

/// The first Ctrl-C stops new actions (running ones finish); a second one quits at once.
fn watch_for_ctrl_c(cancel: CancelFlag) {
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            cancel.cancel();
            eprintln!(
                "\nCancelling: waiting for running transfers to finish (press Ctrl-C again to quit now)"
            );
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(EXIT_CANCELLED);
            }
        }
    });
}

fn mode_label(mode: SyncMode) -> &'static str {
    match mode {
        SyncMode::UploadOnly => "upload",
        SyncMode::DownloadOnly => "download",
        SyncMode::TwoWay => "two-way",
        SyncMode::UploadMirror => "upload mirror",
        SyncMode::DownloadMirror => "download mirror",
    }
}

/// The filter rules from `--include`, `--exclude` and `--exclude-from`, in the order they
/// were given on the command line.
pub fn filter_rules(matches: &ArgMatches) -> Result<Vec<FilterRule>, Failure> {
    enum Source<'a> {
        Include(&'a String),
        Exclude(&'a String),
        File(&'a PathBuf),
    }
    fn indexed<'a, T: Clone + Send + Sync + 'static>(
        matches: &'a ArgMatches,
        id: &str,
    ) -> Vec<(usize, &'a T)> {
        match (matches.indices_of(id), matches.get_many::<T>(id)) {
            (Some(indices), Some(values)) => indices.zip(values).collect(),
            _ => Vec::new(),
        }
    }

    let mut sources: Vec<(usize, Source)> = Vec::new();
    sources.extend(
        indexed::<String>(matches, "include")
            .into_iter()
            .map(|(i, p)| (i, Source::Include(p))),
    );
    sources.extend(
        indexed::<String>(matches, "exclude")
            .into_iter()
            .map(|(i, p)| (i, Source::Exclude(p))),
    );
    sources.extend(
        indexed::<PathBuf>(matches, "exclude_from")
            .into_iter()
            .map(|(i, p)| (i, Source::File(p))),
    );
    sources.sort_by_key(|(i, _)| *i);

    let mut rules = Vec::new();
    for (_, source) in sources {
        match source {
            Source::Include(p) => rules.push(FilterRule::include(p.as_str())),
            Source::Exclude(p) => rules.push(FilterRule::exclude(p.as_str())),
            Source::File(path) => {
                let text = fs::read_to_string(path).map_err(|e| {
                    Failure::fatal(format!(
                        "Cannot read --exclude-from file '{}': {e}",
                        path.display()
                    ))
                })?;
                rules.extend(parse_exclude_file(&text));
            }
        }
    }
    Ok(rules)
}

/// Parses an `--exclude-from` file: one pattern per line, excluded unless written as
/// `+ PATTERN`; `- PATTERN` is an explicit exclude. Blank lines and lines starting with `#`
/// or `;` are ignored.
pub fn parse_exclude_file(text: &str) -> Vec<FilterRule> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with(';'))
        .map(|line| {
            if let Some(pattern) = line.strip_prefix("+ ") {
                FilterRule::include(pattern.trim_start())
            } else if let Some(pattern) = line.strip_prefix("- ") {
                FilterRule::exclude(pattern.trim_start())
            } else {
                FilterRule::exclude(line)
            }
        })
        .collect()
}

/// An absolute, canonical form of the local folder that does not depend on how it was
/// typed, so the same folder always maps to the same state. A folder that does not exist
/// yet is resolved through its nearest existing parent.
pub fn resolve_local_root(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if let Ok(canonical) = absolute.canonicalize() {
        return Ok(canonical);
    }
    // Something is missing, so resolve `.` and `..` by name first.
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    let absolute = normalized;
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            let mut resolved = canonical;
            for name in missing.iter().rev() {
                resolved.push(name);
            }
            return Ok(resolved);
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_os_string());
                existing = parent;
            }
            _ => return Ok(absolute),
        }
    }
}

/// The folder pair's ID: a stable hash of the account, local folder and remote folder.
pub fn pair_id(account: &str, local: &str, remote: &str) -> String {
    // FNV-1a: stable across Rust versions and platforms, unlike `DefaultHasher`.
    // Each part is prefixed with its length, so no two different triples hash the same
    // input.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [account, local, remote] {
        let len = (part.len() as u64).to_le_bytes();
        for byte in len.iter().chain(part.as_bytes()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// Takes the pair's lock file, which the OS releases when the process exits (even if it
/// crashes), so a stale lock never blocks later runs.
pub fn acquire_lock(path: &Path) -> Result<File, Failure> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let holder = fs::read_to_string(path).unwrap_or_default();
            let holder = holder.trim();
            return Err(Failure {
                code: EXIT_LOCKED,
                message: if holder.is_empty() {
                    "Another 'nut sync' of this folder pair is already running".into()
                } else {
                    format!(
                        "Another 'nut sync' of this folder pair is already running (process {holder})"
                    )
                },
            });
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    file.set_len(0)?;
    write!(file, "{}", std::process::id())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cli, Commands};
    use clap::{CommandFactory, Parser};
    use nextcloud_sync::{
        ConflictKind, ConflictReport, EntryKind, FilterAction, PathMessage, Resolution,
    };

    fn parse(args: &[&str]) -> SyncArgs {
        match Cli::try_parse_from(args).unwrap().command {
            Commands::Sync(args) => args,
            other => panic!("expected sync, got {other:?}"),
        }
    }

    fn rules_for(args: &[&str]) -> Vec<FilterRule> {
        let matches = Cli::command().try_get_matches_from(args).unwrap();
        filter_rules(matches.subcommand_matches("sync").unwrap()).unwrap()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nut-sync-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_are_two_way_without_deletes() {
        let args = parse(&["nut", "sync", "./pics", "Photos/Phone"]);
        assert_eq!(args.local, PathBuf::from("./pics"));
        assert_eq!(args.remote, "Photos/Phone");
        assert_eq!(args.mode, ModeArg::TwoWay);
        assert!(!args.delete);
        assert_eq!(args.conflict, ConflictArg::KeepBoth);
        assert!(!args.dry_run && !args.itemize_changes && !args.json && !args.quiet);
    }

    #[test]
    fn parses_every_mode_and_policy() {
        let modes = [
            ("upload", SyncMode::UploadOnly),
            ("download", SyncMode::DownloadOnly),
            ("two-way", SyncMode::TwoWay),
            ("upload-mirror", SyncMode::UploadMirror),
            ("download-mirror", SyncMode::DownloadMirror),
        ];
        for (name, mode) in modes {
            let args = parse(&["nut", "sync", "-m", name, "l", "r"]);
            assert_eq!(SyncMode::from(args.mode), mode, "{name}");
        }
        let policies = [
            ("keep-both", ConflictPolicy::KeepBoth),
            ("prefer-local", ConflictPolicy::PreferLocal),
            ("prefer-remote", ConflictPolicy::PreferRemote),
            ("newest-wins", ConflictPolicy::NewestWins),
            ("defer", ConflictPolicy::Defer),
        ];
        for (name, policy) in policies {
            let args = parse(&["nut", "sync", "--conflict", name, "l", "r"]);
            assert_eq!(ConflictPolicy::from(args.conflict), policy, "{name}");
        }
        let args = parse(&[
            "nut", "sync", "-n", "-i", "--delete", "-a", "work", "l", "r",
        ]);
        assert!(args.dry_run && args.itemize_changes && args.delete);
        assert_eq!(args.account.as_deref(), Some("work"));
    }

    #[test]
    fn rejects_conflicting_output_flags() {
        for flags in [["--json", "-q"], ["--json", "-i"], ["-q", "-i"]] {
            let mut args = vec!["nut", "sync"];
            args.extend(flags);
            args.extend(["l", "r"]);
            assert!(Cli::try_parse_from(&args).is_err(), "{flags:?}");
        }
        assert!(Cli::try_parse_from(["nut", "sync", "--mode", "sideways", "l", "r"]).is_err());
        assert!(Cli::try_parse_from(["nut", "sync", "only-one"]).is_err());
    }

    #[test]
    fn filter_rules_keep_command_line_order() {
        let dir = temp_dir("filters");
        let file = dir.join("excludes.txt");
        fs::write(
            &file,
            "# comment\n\n*.log\n+ keep.log\n; also a comment\n- /build\n",
        )
        .unwrap();
        let file = file.to_str().unwrap();

        let rules = rules_for(&[
            "nut",
            "sync",
            "--include",
            "important.tmp",
            "--exclude",
            "*.tmp",
            "--exclude-from",
            file,
            "--exclude",
            "cache/",
            "l",
            "r",
        ]);
        let expected = vec![
            FilterRule::include("important.tmp"),
            FilterRule::exclude("*.tmp"),
            FilterRule::exclude("*.log"),
            FilterRule::include("keep.log"),
            FilterRule::exclude("/build"),
            FilterRule::exclude("cache/"),
        ];
        assert_eq!(rules, expected);
        assert!(rules_for(&["nut", "sync", "l", "r"]).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_exclude_file_is_an_error() {
        let matches = Cli::command()
            .try_get_matches_from(["nut", "sync", "--exclude-from", "/no/such/file", "l", "r"])
            .unwrap();
        let err = filter_rules(matches.subcommand_matches("sync").unwrap()).unwrap_err();
        assert_eq!(err.code, EXIT_FATAL);
        assert!(err.message.contains("/no/such/file"), "{}", err.message);
    }

    #[test]
    fn exclude_file_lines() {
        let rules = parse_exclude_file("  *.bak  \n+ a b.txt\n-  spaced\n#x\n;y\n");
        assert_eq!(
            rules,
            vec![
                FilterRule::exclude("*.bak"),
                FilterRule::include("a b.txt"),
                FilterRule::exclude("spaced"),
            ]
        );
        assert!(rules.iter().all(|r| !r.pattern.is_empty()));
        assert_eq!(rules[1].action, FilterAction::Include);
    }

    fn conflict(outcome: ActionOutcome) -> ConflictReport {
        ConflictReport {
            path: "a.txt".into(),
            kind: ConflictKind::BothModified,
            resolution: Resolution::Defer,
            outcome,
            conflict_copy: None,
        }
    }

    #[test]
    fn exit_codes() {
        let ok = RunSummary::default();
        assert_eq!(exit_code(&ok), EXIT_OK);

        let deferred = RunSummary {
            conflicts: vec![
                conflict(ActionOutcome::Done),
                conflict(ActionOutcome::Deferred),
            ],
            ..Default::default()
        };
        assert_eq!(exit_code(&deferred), EXIT_CONFLICTS);

        let message = PathMessage {
            path: "x".into(),
            message: "boom".into(),
        };
        let failed = RunSummary {
            errors: vec![message.clone()],
            ..deferred.clone()
        };
        assert_eq!(exit_code(&failed), EXIT_PARTIAL, "errors beat conflicts");
        let skipped = RunSummary {
            skipped: vec![message],
            ..Default::default()
        };
        assert_eq!(exit_code(&skipped), EXIT_PARTIAL);
        let failed_conflict = RunSummary {
            conflicts: vec![conflict(ActionOutcome::Failed { error: "e".into() })],
            ..Default::default()
        };
        assert_eq!(exit_code(&failed_conflict), EXIT_PARTIAL);
        let cancelled = RunSummary {
            cancelled: true,
            not_started: 3,
            ..Default::default()
        };
        assert_eq!(exit_code(&cancelled), EXIT_CANCELLED);
    }

    #[test]
    fn itemized_lines() {
        let upload = Action::Upload {
            path: "docs/a.txt".into(),
            size: 1_500,
        };
        assert_eq!(
            itemize_line(&upload, &ActionOutcome::Done).unwrap(),
            "> upload        docs/a.txt (1.5 KB)"
        );
        let delete = Action::DeleteRemote {
            path: "old".into(),
            kind: EntryKind::Folder,
        };
        assert_eq!(
            itemize_line(
                &delete,
                &ActionOutcome::Skipped {
                    reason: "changed".into()
                }
            )
            .unwrap(),
            "- delete remote old/ [skipped: changed]"
        );
        let download = Action::Download {
            path: "b".into(),
            size: 0,
        };
        assert!(
            itemize_line(
                &download,
                &ActionOutcome::Failed {
                    error: "404".into()
                }
            )
            .unwrap()
            .ends_with(" [failed: 404]")
        );
        let record = Action::RecordState {
            path: "same".into(),
            kind: EntryKind::File,
        };
        assert_eq!(itemize_line(&record, &ActionOutcome::Done), None);
        assert_eq!(
            itemize_line(
                &Action::ForgetState {
                    path: "gone".into()
                },
                &ActionOutcome::Done
            ),
            None
        );
    }

    #[test]
    fn pair_ids_are_stable_and_distinct() {
        let id = pair_id("tom@cloud", "/home/tom/Pics", "/Photos");
        assert_eq!(id, pair_id("tom@cloud", "/home/tom/Pics", "/Photos"));
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(id, pair_id("bob@cloud", "/home/tom/Pics", "/Photos"));
        assert_ne!(id, pair_id("tom@cloud", "/home/tom/Pics2", "/Photos"));
        assert_ne!(id, pair_id("tom@cloud", "/home/tom/Pics", "/Photos/2"));
        // Different splits of the same text give different IDs.
        assert_ne!(pair_id("a", "b\nc", "d"), pair_id("a\nb", "c", "d"));
    }

    #[test]
    fn local_root_is_canonical_even_when_missing() {
        let dir = temp_dir("root");
        fs::create_dir(dir.join("b")).unwrap();
        let canonical = dir.canonicalize().unwrap();

        assert_eq!(
            resolve_local_root(&dir.join("a/../b")).unwrap(),
            canonical.join("b")
        );
        assert_eq!(
            resolve_local_root(&dir.join("b/new/deeper")).unwrap(),
            canonical.join("b/new/deeper")
        );
        let relative = resolve_local_root(Path::new(".")).unwrap();
        assert_eq!(
            relative,
            std::env::current_dir().unwrap().canonicalize().unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lock_blocks_a_second_run_until_released() {
        let dir = temp_dir("lock");
        let path = dir.join("pair.lock");
        let first = acquire_lock(&path).unwrap();
        let err = acquire_lock(&path).unwrap_err();
        assert_eq!(err.code, EXIT_LOCKED);
        assert!(err.message.contains("already running"), "{}", err.message);
        drop(first);
        // Windows does not let anyone read the file while it is locked.
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            std::process::id().to_string()
        );
        drop(acquire_lock(&path).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}
