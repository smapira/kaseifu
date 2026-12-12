use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use kaseifu::auth::acquire;
use kaseifu::auth::keychain::{AuthError, KeychainStore, SecretStore};
use kaseifu::auth::prompt;
use kaseifu::classifier::jev::{JevError, JevIntegration, JevResponse, RealJevIntegration};
use kaseifu::classifier::keywords::{KeywordDelivery, KeywordJevIntegration};
use kaseifu::classifier::pipeline;
use kaseifu::cluster::{
    self, ClusterOptions, DestinationBase,
    naming::{GroupNamer, JevNamer, NameSource, TypeNamer},
};
use kaseifu::config::loader::validate_endpoint_value;
use kaseifu::config::{
    ApiKeyOrigin, CliOverrides, KeySourceMode, ResolvedConfig, apply_setting, key_source_setting,
    load_user, resolve, resolve_with_env, save_to,
};
use kaseifu::models::candidate::CandidateOrigin;
use kaseifu::models::decision::DecisionContext;
use kaseifu::operations::{checkout, mover, organize, plan, relocate, select as select_ops, undo};
use kaseifu::platform::macos::fsevents;
use kaseifu::platform::macos::spotlight::scoped_search;
use kaseifu::presentation::renderers::{
    classify as classify_view, discover as discover_view, generic, inspect as inspect_view,
    organize as organize_view, policy as policy_view, select as select_view, skill as skill_view,
    uninstall as uninstall_view, upload as upload_view,
};
use kaseifu::presentation::{OutputFormat, resolve_mode};
use kaseifu::rename::{
    batch::{Applied, BatchItem, BatchOutcome, BatchReport},
    document::classify_document,
    rules::{PRESETS, find_preset, is_date_format},
    service::{
        DirectoryReport, PerceptionReport, PlanOutcome, RenameOptions, VideoReport, plan_rename,
    },
    store::RenameStore,
};
use kaseifu::semantic::Availability;
use kaseifu::semantic::provider::{FoundationModelsProvider, SemanticProvider};
use kaseifu::storage::history::{OperationHistory, journal_path};
use kaseifu::uninstall;
use kaseifu::watch::coordinator::WatchConfig;
use kaseifu::watch::runner;
use kaseifu::{context, discovery, normalize};
use std::future::Future;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;

#[derive(Parser)]
#[command(name = "kaseifu")]
#[command(version, about = "Semantic file organization for macOS")]
#[command(after_help = "\
Policies decide what kaseifu does with a classified file:
  AUTO MOVE  confidence >= 0.85 and margin >= 0.40 (built-in defaults;
             `kaseifu config show` prints the effective thresholds)
  REVIEW     confidence >= 0.60; a person should decide before it moves
  LEAVE      anything else; the file stays where it is

Naming a policy is not a command: they are the three verdicts of the local
policy check. Files are never moved unless you pass --execute.

Scope: image files are classified today (jpg, jpeg, png, heic, heif, hif,
tif, tiff, webp). Video (mp4, mov) is not classified yet and its capture
metadata is not sent to Jev.

Agent skill: the file another repository's agent reads to call kaseifu is
embedded in this binary.
  `kaseifu skill show`        print it (writes nothing)
  `kaseifu skill install --to <DIR> --write`
                              place it at `.github/skills/kaseifu/SKILL.md`")]
struct Cli {
    /// Output format for commands with structured output.
    ///
    /// `json` applies to inspect, classify, organize, move, cluster, upload,
    /// doctor, setup, auth, config, completions --install, uninstall, undo,
    /// skill install, skill check, policy add and policy list. `watch` emits
    /// one JSON object per line with --format json.
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Auto)]
    format: OutputFormat,
    /// Override the Jev endpoint URL (highest priority).
    #[arg(long, global = true)]
    jev_endpoint: Option<String>,
    /// Override the Jev model alias (highest priority).
    #[arg(long, global = true)]
    jev_model: Option<String>,
    /// Subcommand; omitted means print the guidance only (exit 0, no work).
    #[command(subcommand)]
    command: Option<Commands>,
}

/// Where `cluster` takes its folder names from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum ClusterNameSource {
    /// Always the deterministic type name (never calls the model).
    Type,
    /// The model when a key resolves, otherwise the type name.
    Auto,
    /// The model when a key resolves; otherwise the type name, with the reason.
    Model,
}

impl ClusterNameSource {
    /// The report word (`auto` / `type` / `model`).
    fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Type => "type",
            Self::Model => "model",
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Show what kaseifu observes in a file (read-only).
    ///
    /// Prints the observation report behind classification: paths, directory
    /// entries, metadata and Spotlight evidence, as JSON when stdout is not a
    /// terminal. Nothing is moved.
    Inspect {
        path: PathBuf,
        /// Show all directory entries and evidence (default: up to 5).
        #[arg(long)]
        all: bool,
        /// Include full paths, the report schema and raw metadata.
        #[arg(long)]
        verbose: bool,
    },

    /// Decide where a file belongs and show the result (moves only with --execute).
    ///
    /// Builds a move plan from the candidate folders and the classifier
    /// answer, then either reports what would happen (the default) or
    /// performs the move with --execute. Every executed move is journaled and
    /// can be reversed with `undo`.
    ///
    /// A repository can pin a pattern to a destination in `.kaseifu.toml` at
    /// its root: a matching rule decides the file on its own (no classifier
    /// call), and the report names the rule and its reason.
    ///
    /// The target is one regular file: a folder is refused before the policy,
    /// the key and the journal are touched (`kaseifu label <folder>` names
    /// folders, `watch` watches a directory tree).
    Organize {
        file: PathBuf,
        /// Move the file (default is a dry run; cannot be combined with --dry-run).
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        /// Request a dry run explicitly (the default; cannot be combined with --execute).
        #[arg(long)]
        dry_run: bool,
        /// Pick the destination yourself from the candidate folders (needs a terminal).
        #[arg(long, conflicts_with = "explain")]
        select: bool,
        /// Move the file into this directory without asking (non-interactive).
        #[arg(long, value_name = "DIR", conflicts_with_all = ["select", "explain"])]
        to: Option<PathBuf>,
        /// Skip the confirmation prompt when `--select --execute` moves a file.
        #[arg(long, requires = "select")]
        yes: bool,
        /// Show the confidence, margin and effective thresholds behind the verdict.
        #[arg(long)]
        explain: bool,
        /// Extra keywords sent to Jev as decision material (repeatable, non-empty; not search terms; cannot be combined with --select or --to).
        #[arg(long, value_name = "KEY", num_args = 1.., value_parser = keyword_value, conflicts_with_all = ["select", "to"])]
        keywords: Vec<String>,
        /// Scope the Spotlight search to these directories instead of the home directory (repeatable; another volume must be named explicitly).
        #[arg(long, value_name = "DIR", num_args = 1..)]
        roots: Vec<PathBuf>,
    },

    /// Move files or folders into a directory. No decision, no classifier.
    ///
    /// A file *or* a folder goes where you say: `organize` decides where a
    /// file belongs and refuses a folder on purpose, so this is the plain move
    /// for the case you already know the answer to. Nothing is classified, no
    /// key is read and no network is used. Dry run by default (`--execute`
    /// performs it), the moves are journaled as one batch and `kaseifu undo`
    /// reverses them, and the never-a-destination rules still refuse
    /// `~/Library`, caches and system trees. Several paths go in one run;
    /// `--create-dir` creates the destination (and any missing parent) first.
    Move {
        /// Paths to move (one file or folder each).
        #[arg(required = true, value_name = "PATH", num_args = 1..)]
        paths: Vec<PathBuf>,
        /// Directory to move the paths into.
        #[arg(long, value_name = "DIR", required = true)]
        to: PathBuf,
        /// Create the destination directory (and any missing parent) first.
        #[arg(long = "create-dir")]
        create_dir: bool,
        /// Perform the move (default is a dry run; cannot be combined with --dry-run).
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        /// Request a dry run explicitly (the default).
        #[arg(long)]
        dry_run: bool,
    },

    /// Upload files or folders to Amazon S3. The local copy stays. No decision.
    ///
    /// Every path is sent to `<prefix>/<relative path under the path you gave>`:
    /// a file keeps its own name, a folder keeps its own name and everything
    /// below it (`upload ~/Pictures/2024 --to s3://bkt/backup` sends
    /// `backup/2024/a.png` and `backup/2024/sub/b.png`). Nothing is classified
    /// and no date or hash is added to a key. A symbolic link is not followed
    /// and is reported as skipped; a folder with nothing to send is reported
    /// as empty (S3 has no directories).
    ///
    /// Dry run by default, and the dry run is the confirmation: it reads no
    /// credential, builds no client and sends nothing. `--execute` is the only
    /// path that sends a byte. Only `s3://` is implemented.
    ///
    /// An existing object is never replaced: each file is sent with
    /// `If-None-Match: *`, so a key that is already there fails on its own and
    /// the other files still go. `--overwrite` replaces it, and that cannot be
    /// undone. One PUT per file, at most 5 GiB; a larger file fails with the
    /// reason. Buckets are not created.
    ///
    /// Credentials come from the AWS default chain (environment, `~/.aws`,
    /// SSO, instance role): kaseifu never takes a key as a flag and never
    /// prints one. When the chain finds none, one line says what to set. The
    /// region is `--region`, else `AWS_REGION` or `AWS_DEFAULT_REGION`, else
    /// the one your AWS configuration resolves when a transfer starts; the dry
    /// run prints a region only when the flag or the environment gave it.
    ///
    /// The local files are never moved or deleted, nothing is journaled, and
    /// `undo` does not touch a remote object: it only reverses local moves.
    Upload {
        /// Paths to send (a regular file or a folder each).
        #[arg(required = true, value_name = "PATH", num_args = 1..)]
        paths: Vec<PathBuf>,
        /// Destination: s3://<bucket>[/<prefix>].
        #[arg(long, value_name = "URL", required = true)]
        to: String,
        /// Send the files (default is a dry run; cannot be combined with --dry-run).
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        /// Request a dry run explicitly (the default; cannot be combined with --execute).
        #[arg(long)]
        dry_run: bool,
        /// Replace objects that already exist (never the default).
        #[arg(long)]
        overwrite: bool,
        /// AWS region for this run (else AWS_REGION, AWS_DEFAULT_REGION, ~/.aws/config).
        #[arg(long, value_name = "REGION")]
        region: Option<String>,
        /// Endpoint to send to, for a stand-in or an S3-compatible service.
        #[arg(long = "endpoint-url", value_name = "URL")]
        endpoint_url: Option<String>,
    },

    /// File a directory's flat files into the folders they belong in.
    ///
    /// By default nothing is created: every file is filed into an existing
    /// directory - the type folder `<kind root>/<extension>` when it already
    /// exists (`~/Pictures/png`), and the kind root itself otherwise
    /// (`~/Pictures`). The kind root is the OS standard folder for the type:
    /// `~/Pictures` for images, `~/Documents` for documents, `~/Downloads` for
    /// archives, `~/Movies` for video, `~/Music` for audio, and `~/Documents`
    /// for a type the table does not name. A kind root that does not exist is
    /// an error that asks for `--create-dir`.
    ///
    /// `--create-dir` builds the folders instead: membership is grouped by type
    /// and file-name tokens (no model), the name is the type name by default
    /// (`--name-source auto` lets the model pick among deterministic
    /// candidates), and each group is created under the type folder
    /// (`~/Pictures/png/at-screenshot`). A group whose name is the type name
    /// lands flat in the type folder (`~/Movies/mp4`) - a folder called `mp4`
    /// inside `~/Movies/mp4` adds nothing.
    ///
    /// Only regular files directly under <dir> are members. Existing
    /// directories are reported and left alone (`--include-folders` opts in,
    /// `--recursive` walks into them instead). Dry run by default; `--execute`
    /// moves the files as one journal batch, which `undo --batch` reverses.
    ///
    /// `--by-date` is an opt-in third mode that files by date instead of by
    /// name and type: every member goes into `<base>/YYYY-MM-DD`, one folder
    /// per day one level below the base, where the date is the file's own
    /// modification time (its creation time when the modification time is
    /// unusable) as a local calendar day, and `<base>` is the same place the
    /// other modes use (`--to`, `--in-place`, otherwise the kind root). Nothing
    /// is decided by a model - a date folder is named by a date - so the same
    /// files and dates always produce the same paths. It
    /// creates the folders by definition, so `--create-dir` is not needed
    /// (passing it changes nothing). A file with no usable date is left where
    /// it is and reported as `undated`; `now` is never used as a date. Existing
    /// date folders are reused, never duplicated. `--by-type`, `--min`,
    /// `--max`, `--include-folders` and `--name-source auto|model` do not apply
    /// in this mode and are refused. Without `--by-date`, clustering is
    /// unchanged, including its output, JSON keys and journal rows.
    ///
    /// Text output, one block per destination:
    ///   cluster: <name> (<count> files, <size>)          (with --create-dir)
    ///   <type> -> <absolute directory> (<count> files, <size>)
    ///     create directory: <absolute path>              (with --create-dir)
    ///   <n>. <source> -> <absolute destination>
    ///   ungrouped: <count> files                          (with --create-dir)
    ///   undated: <count> files                            (with --by-date)
    ///   already in the destination: <count> files
    ///   directories left alone: <count>
    ///
    /// With `--in-place` the `create directory:` row is left out and the
    /// destination is written relative to <dir> (<name>/<file name>).
    #[command(group =
        clap::ArgGroup::new("creates_folders").args(["create_dir", "by_date"]).multiple(true)
    )]
    Cluster {
        /// Directory whose files are grouped (it is not moved); a leading `~`
        /// means the home directory, even when the shell did not expand it.
        dir: PathBuf,
        /// Group by date instead of by name and type: file every file into a
        /// `YYYY-MM-DD` folder under the usual base (pictures, documents, ...;
        /// --to, or --in-place). Creates the folders by definition; a file with
        /// no usable date stays where it is and is reported.
        #[arg(long = "by-date")]
        by_date: bool,
        /// Create the named folders and file the files into them. Without it a
        /// run only files into directories that already exist.
        #[arg(long = "create-dir")]
        create_dir: bool,
        /// Smallest group kept (default 2); smaller groups are left in place.
        #[arg(
            long,
            value_name = "N",
            requires = "creates_folders",
            conflicts_with = "by_date"
        )]
        min: Option<usize>,
        /// Largest group (default 20); a bigger type is split into several groups.
        #[arg(
            long,
            value_name = "N",
            requires = "creates_folders",
            conflicts_with = "by_date"
        )]
        max: Option<usize>,
        /// Treat the directory's direct child folders as members too.
        #[arg(long = "include-folders", conflicts_with = "by_date")]
        include_folders: bool,
        /// Collect files from subdirectories as well (the directories stay).
        #[arg(long)]
        recursive: bool,
        /// Group by type only (one folder per kind: images, documents, ...).
        #[arg(
            long = "by-type",
            requires = "creates_folders",
            conflicts_with = "by_date"
        )]
        by_type: bool,
        /// Where the folder names come from: type (default; never calls the
        /// model), auto (model when a key resolves, else the type) or model.
        #[arg(
            long = "name-source",
            value_enum,
            default_value = "type",
            requires = "creates_folders"
        )]
        name_source: ClusterNameSource,
        /// File every group under this directory instead of the OS standard
        /// folder for its kind (the parent is created with --create-dir); a
        /// leading `~` means the home directory.
        #[arg(long = "to", value_name = "BASE")]
        to: Option<PathBuf>,
        /// Create the folders inside <dir> instead of in the OS standard
        /// folders; the folders stay where the files were.
        #[arg(long = "in-place", conflicts_with = "to", requires = "creates_folders")]
        in_place: bool,
        /// Create the directories and move the files (default is a dry run).
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        /// Request a dry run explicitly (the default).
        #[arg(long)]
        dry_run: bool,
    },

    /// Restore files moved by earlier runs (newest first).
    ///
    /// Reverses the last successful move; `--last N` reverses up to N moves.
    /// `--batch <id>` reverses exactly the moves of one rename batch (the id
    /// a batch prints when it applies). The original location must be free:
    /// a collision stops the undo instead of overwriting anything.
    Undo {
        #[arg(long, conflicts_with = "batch")]
        last: Option<usize>,
        #[arg(long, value_name = "ID")]
        batch: Option<String>,
    },

    /// List candidate destination directories for one file (diagnostic view).
    ///
    /// Searches for similar files using Spotlight and ranks their parent
    /// directories. This is a diagnostic view of one internal step, not part
    /// of the normal workflow: `classify` runs the same search internally.
    /// Hidden from `--help`.
    #[command(hide = true)]
    Discover {
        file: PathBuf,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        verbose: bool,
        /// Scope the Spotlight search to these directories (repeatable).
        #[arg(long, value_name = "DIR", num_args = 1..)]
        roots: Vec<PathBuf>,
    },

    /// Decide where a file belongs without moving anything.
    ///
    /// Runs the full search-and-classify flow for one file and prints the
    /// decision together with what kaseifu would do about it. This command
    /// never moves the file and never writes to the journal; `--explain`
    /// shows the numbers behind the verdict.
    ///
    /// The target is one regular file, like `organize`: a folder is refused
    /// before any search or model call (`kaseifu label <folder>` names
    /// folders).
    Classify {
        file: PathBuf,
        /// Show all ranked candidates (default: top 5).
        #[arg(long)]
        all: bool,
        /// Show extra detail (full paths, evidence breakdowns).
        #[arg(long)]
        verbose: bool,
        /// Show the confidence, margin and effective thresholds behind the verdict.
        #[arg(long)]
        explain: bool,
        /// Extra keywords sent to Jev as decision material (repeatable, non-empty; not search terms).
        #[arg(long, value_name = "KEY", num_args = 1.., value_parser = keyword_value)]
        keywords: Vec<String>,
        /// Scope the Spotlight search to these directories instead of the home directory (repeatable; another volume must be named explicitly).
        #[arg(long, value_name = "DIR", num_args = 1..)]
        roots: Vec<PathBuf>,
    },

    /// Watch directories and organize changed files automatically.
    ///
    /// Events are filtered, debounced, deduplicated and stability-checked
    /// before the same flow as `organize` runs. Dry run by default; pass
    /// `--execute` to actually move files.
    ///
    /// `--paths` names what is watched and the discovery scope names where the
    /// candidate search looks: the scope is `--roots` when given, else
    /// `[discovery] roots` from the configuration, else the home directory.
    Watch {
        /// Directory to watch (repeatable; there is no default).
        #[arg(long = "path", required = true)]
        paths: Vec<PathBuf>,
        /// Move files (default is a dry run; cannot be combined with --dry-run).
        #[arg(long, conflicts_with = "dry_run")]
        execute: bool,
        /// Request a dry run explicitly (the default; cannot be combined with --execute).
        #[arg(long)]
        dry_run: bool,
        /// Scope the Discovery search to these directories instead of the configured roots or the home directory (repeatable; another volume must be named explicitly).
        #[arg(long, value_name = "DIR", num_args = 1..)]
        roots: Vec<PathBuf>,
    },

    /// First-time setup: save the endpoint, the model and the API key.
    ///
    /// Interactive (needs a terminal). General settings go to the user TOML
    /// file; the API key goes to the macOS Keychain unless
    /// KASEIFU_KEY_SOURCE=env, which points at `.env` instead.
    Setup {
        /// Probe endpoint reachability after saving (uses the network).
        #[arg(long)]
        check_connection: bool,
    },

    /// Manage the Jev API key in the macOS Keychain (not touched in KASEIFU_KEY_SOURCE=env).
    Auth {
        #[command(subcommand)]
        action: AuthCommands,
    },

    /// Show or update user settings (TOML; never secrets).
    Config {
        #[command(subcommand)]
        action: ConfigCommands,
    },

    /// Diagnose configuration and environment (one-page report).
    ///
    /// Checks platform, configuration, API key, endpoint, Spotlight, storage,
    /// journal, the old CWD-relative journal and zsh completions. Every
    /// failing check names the next command to run. The network is only
    /// reached with --check-connection.
    Doctor {
        /// Probe endpoint reachability (uses the network).
        #[arg(long)]
        check_connection: bool,
    },

    /// Remove what kaseifu installed on this machine (dry run by default).
    ///
    /// Deletes the zsh completion script. `--purge` also deletes the user
    /// configuration and the journal (deleting the journal loses the undo
    /// history), and `--remove-key` (or `--purge`) deletes the API key from
    /// the macOS Keychain after a confirmation (`--yes` skips it). Files
    /// kaseifu moved are never touched and kaseifu itself stays installed:
    /// run `cargo uninstall kaseifu` for the command itself.
    Uninstall {
        /// Delete the listed targets (the default is a dry run).
        #[arg(long)]
        execute: bool,
        /// Also delete the user configuration and the journal (loses the undo history).
        #[arg(long)]
        purge: bool,
        /// Also delete the API key from the macOS Keychain (asks first unless --yes).
        #[arg(long)]
        remove_key: bool,
        /// Skip the Keychain confirmation (used with --remove-key or --purge).
        #[arg(long)]
        yes: bool,
    },

    /// Propose a content-based file or folder name (dry run by default).
    ///
    /// Asks the on-device model for a title, applies the naming rule
    /// (--pattern, --template, --preset or the stored default), then either
    /// reports the proposal or renames with --execute. Every executed rename
    /// is journaled and can be reversed with `undo`. Use --patterns to list
    /// the rules. Documents are txt, md, pdf and html; images are jpg, jpeg,
    /// png, heic, heif, tif, tiff and webp, and their scene is described by
    /// on-device Vision labels. Videos are mp4, mov, m4v, 3gp and 3g2: the
    /// container's metadata comes from AVFoundation and the same on-device
    /// classifier labels a few representative frames. Folders are named from
    /// what is inside them (child names, file types and a few child files),
    /// and a folder kaseifu must not touch (system trees, app bundles, the
    /// Library tree, caches, hidden folders, the working directory) is
    /// refused with the reason. With --recursive the folder is not renamed:
    /// everything inside it is, after the whole list has been shown.
    ///
    /// The canonical subcommand name is `label`; `rename` stays as a hidden
    /// transitional alias so existing scripts keep working.
    #[command(name = "label", alias = "rename")]
    Rename(Box<RenameCli>),

    /// Print a shell completion script (only zsh can be installed).
    ///
    /// Without --install the script goes to stdout and nothing is written;
    /// any supported shell can be printed that way. --install writes the zsh
    /// script into the first writable completion directory (`--dir` >
    /// KASEIFU_COMPLETION_DIR > Homebrew / Prezto / XDG candidates); no
    /// `.zshrc` change is needed.
    Completions {
        /// Shell to generate for (`zsh` is the supported, installed shell).
        #[arg(value_enum)]
        shell: clap_complete::Shell,
        /// Write the zsh script into the detected completion directory (zsh only).
        #[arg(long)]
        install: bool,
        /// Explicit target directory for --install.
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
    },

    /// Place, show or check kaseifu's agent skill file (writes only with --write).
    ///
    /// The skill is the file an agent in another repository reads to call
    /// kaseifu. This binary carries it: `show` prints it, `install` places it
    /// in a repository at `.github/skills/kaseifu/SKILL.md`, and `check`
    /// compares an existing copy with it; nothing is written without --write.
    Skill {
        #[command(subcommand)]
        action: SkillCommands,
    },

    /// Add a rule to .kaseifu.toml, or list the rules it holds.
    ///
    /// `add` appends one `[[rule]]` and leaves the bytes already in the file
    /// untouched, so comments, order and quote style survive. Nothing is
    /// written without `--write`, and the file is parsed again before the run
    /// succeeds: a rule that would make the policy unreadable is refused, and a
    /// failed write leaves the previous file in place. `list` prints the rules
    /// `organize` actually loads, so a caller can confirm what it wrote.
    Policy {
        #[command(subcommand)]
        action: PolicyCommands,
    },
}

/// `auth` subcommands (the key itself is never a CLI argument).
#[derive(Subcommand)]
enum AuthCommands {
    /// Read the API key interactively and store it in the Keychain.
    SetKey,
    /// Show whether an API key is stored (never the key itself).
    Status,
    /// Delete the stored API key (asks first unless `--yes`).
    RemoveKey {
        /// Delete without asking for confirmation.
        #[arg(long)]
        yes: bool,
    },
}

/// `config` subcommands.
#[derive(Subcommand)]
enum ConfigCommands {
    /// Show effective settings (secrets are never shown).
    Show,
    /// Set one setting, e.g. `config set jev.model jev-latest`.
    Set {
        /// Setting key (see `config show` for the supported list).
        key: String,
        /// New value.
        value: String,
    },
}

/// `policy` subcommands: the repository policy file `.kaseifu.toml`.
#[derive(Subcommand)]
enum PolicyCommands {
    /// Append one rule to .kaseifu.toml (writes only with --write).
    ///
    /// The rule is appended, never reformatted: the bytes already in the file
    /// stay exactly as they are, and the new block is written with every value
    /// quoted. Without --write the block is printed and nothing is written.
    /// After an append the whole file is parsed again; a failure restores the
    /// previous bytes.
    Add {
        /// Pattern matched against a file's path relative to the policy root.
        #[arg(long, value_name = "PATTERN")]
        glob: String,
        /// Destination directory, relative to the policy root.
        #[arg(long, value_name = "DIR")]
        destination: String,
        /// Label shown in the proposal (also refuses a duplicate).
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Why the rule exists (shown in the proposal).
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
        /// Substring the same relative path must contain (repeatable).
        #[arg(long = "match-contains", value_name = "TEXT")]
        match_contains: Vec<String>,
        /// One literal string the file's own text must contain.
        #[arg(long = "match-text-contains", value_name = "TEXT")]
        match_text_contains: Option<String>,
        /// Policy file to write (default: ./.kaseifu.toml).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Write the rule (the default is a preview that writes nothing).
        #[arg(long)]
        write: bool,
    },
    /// Print the rules of .kaseifu.toml in file order (read-only).
    List {
        /// Policy file to read (default: ./.kaseifu.toml).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },
}

/// `skill` subcommands: the agent skill file this binary carries.
#[derive(Subcommand)]
enum SkillCommands {
    /// Print the embedded skill file (writes nothing).
    ///
    /// The text is exactly what `install --write` places, and it goes to
    /// stdout as Markdown: no report frame, and --format does not apply.
    Show,
    /// Place the embedded skill in a repository (preview by default).
    ///
    /// The file goes to `<repo>/.github/skills/kaseifu/SKILL.md`, and --write
    /// creates the directory chain. A copy that already matches the embedded
    /// skill is left alone whatever the flags say; a copy that differs is
    /// refused unless --force asks for the replacement. `--scan DIR` does the
    /// same for every repository at or below DIR that already holds a copy
    /// (`.git` and symbolic links are never followed).
    #[command(group = clap::ArgGroup::new("target").args(["to", "scan"]).required(true).multiple(false))]
    Install {
        /// Repository directory to place the skill in.
        #[arg(long, value_name = "DIR")]
        to: Option<PathBuf>,
        /// Directory to look through: every repository at or below it that holds a copy.
        #[arg(long, value_name = "DIR")]
        scan: Option<PathBuf>,
        /// Write the file (the default is a preview that writes nothing).
        #[arg(long)]
        write: bool,
        /// Replace a copy that differs from the embedded skill (needs --write).
        #[arg(long, requires = "write")]
        force: bool,
    },
    /// Compare a copy of the skill with the one embedded in this binary.
    ///
    /// Prints `match` or `stale` and exits non-zero for a stale copy, so one
    /// CI step keeps a repository's copy honest.
    Check {
        /// The skill file to compare (for example .github/skills/kaseifu/SKILL.md).
        #[arg(long, value_name = "FILE")]
        path: PathBuf,
    },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            // The same `Error: ...` block and exit code the runtime prints for
            // a `Result` main, followed by one line of next-step advice when the
            // failure is a known shape.
            eprintln!("Error: {error:?}");
            if kaseifu::repo_policy::is_unquoted_string(&error) {
                eprintln!("{}", kaseifu::repo_policy::UNQUOTED_STRING_HINT);
            }
            std::process::ExitCode::FAILURE
        }
    }
}

/// One run of the CLI: parse, complete the shell upkeep, dispatch.
async fn run() -> Result<()> {
    let cli = Cli::parse();
    let format = cli.format;
    let overrides = cli_overrides(&cli);
    // Best-effort completion upkeep before dispatch: `completions` must stay
    // free of side effects, `doctor` must report the state as it is, the
    // no-subcommand guidance stays side-effect free as well (ZC-2), `uninstall`
    // must see (and delete) the completion files as they are right now (ZC-11),
    // and `skill` only places or checks the file the caller names (a CI step
    // runs `skill check`, and a check must write nothing else). `policy` is
    // here for the same reason: its preview promises that nothing is written.
    if !matches!(
        &cli.command,
        None | Some(Commands::Completions { .. })
            | Some(Commands::Doctor { .. })
            | Some(Commands::Uninstall { .. })
            | Some(Commands::Skill { .. })
            | Some(Commands::Policy { .. })
    ) {
        kaseifu::completion::refresh_if_stale(&mut Cli::command());
    }
    dispatch(cli.command, format, &overrides).await
}

/// Run the requested subcommand (kept separate so `main` stays trivial).
async fn dispatch(
    command: Option<Commands>,
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    let Some(cmd) = command else {
        return handle_usage(format);
    };
    if is_support_command(&cmd) {
        return dispatch_support(cmd, format, overrides).await;
    }
    match cmd {
        Commands::Inspect { path, all, verbose } => handle_inspect(&path, all, verbose, format),
        Commands::Organize {
            file,
            execute,
            dry_run,
            select,
            yes,
            explain,
            to,
            keywords,
            roots,
        } => {
            dispatch_organize(
                OrganizeOptions {
                    file,
                    execute,
                    dry_run,
                    select,
                    yes,
                    explain,
                    to,
                    keywords,
                    roots,
                },
                format,
                overrides,
            )
            .await
        }
        Commands::Watch {
            paths,
            execute,
            dry_run,
            roots,
        } => handle_watch(&paths, execute, dry_run, &roots, format, overrides).await,
        Commands::Rename(boxed) => handle_rename(*boxed, format).await,
        Commands::Undo { last, batch } => handle_undo(last, batch.as_deref(), format),
        Commands::Move {
            paths,
            to,
            create_dir,
            execute,
            dry_run,
        } => handle_move(&paths, &to, create_dir, execute, dry_run, format),
        Commands::Upload {
            paths,
            to,
            execute,
            dry_run,
            overwrite,
            region,
            endpoint_url,
        } => {
            handle_upload(
                &paths,
                &to,
                UploadFlags {
                    execute,
                    dry_run,
                    overwrite,
                    region,
                    endpoint_url,
                },
                format,
            )
            .await
        }
        Commands::Cluster {
            dir,
            by_date,
            create_dir,
            min,
            max,
            include_folders,
            recursive,
            by_type,
            name_source,
            to,
            in_place,
            execute,
            dry_run,
        } => {
            handle_cluster(
                &dir,
                min,
                max,
                include_folders,
                recursive,
                by_type,
                name_source,
                cluster_destination(to, in_place),
                create_dir,
                by_date,
                execute,
                dry_run,
                format,
                overrides,
            )
            .await
        }
        Commands::Discover {
            file,
            all,
            verbose,
            roots,
        } => handle_discover(&file, all, verbose, &roots, format),
        Commands::Classify {
            file,
            all,
            verbose,
            explain,
            keywords,
            roots,
        } => {
            handle_classify(
                &file, all, verbose, explain, &keywords, &roots, format, overrides,
            )
            .await
        }
        Commands::Skill { action } => handle_skill(action, format),
        Commands::Policy { action } => handle_policy(action, format),
        _ => unreachable!("support commands route through dispatch_support"),
    }
}

/// True for the environment and setup commands (handled by `dispatch_support`).
fn is_support_command(cmd: &Commands) -> bool {
    matches!(
        cmd,
        Commands::Setup { .. }
            | Commands::Auth { .. }
            | Commands::Config { .. }
            | Commands::Doctor { .. }
            | Commands::Uninstall { .. }
            | Commands::Completions { .. }
    )
}

/// Setup and environment commands (split out so `dispatch` stays small).
async fn dispatch_support(
    cmd: Commands,
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    match cmd {
        Commands::Setup { check_connection } => {
            handle_setup(overrides, check_connection, format).await
        }
        Commands::Auth { action } => handle_auth(action, format),
        Commands::Config { action } => handle_config(action, format),
        Commands::Doctor { check_connection } => {
            handle_doctor(overrides, check_connection, format).await
        }
        Commands::Uninstall {
            execute,
            purge,
            remove_key,
            yes,
        } => handle_uninstall(execute, purge, remove_key, yes, format),
        Commands::Completions {
            shell,
            install,
            dir,
        } => handle_completions(shell, install, dir, format),
        _ => unreachable!("only support commands reach dispatch_support"),
    }
}

/// The parsed `organize` flags, kept together so the dispatch helpers stay
/// within a readable argument count.
struct OrganizeOptions {
    file: PathBuf,
    execute: bool,
    dry_run: bool,
    select: bool,
    yes: bool,
    explain: bool,
    to: Option<PathBuf>,
    keywords: Vec<String>,
    roots: Vec<PathBuf>,
}

/// Value parser for `--keywords`: trim the edges and refuse anything empty.
///
/// Rejection happens at parse time (exit 2, before any file, key or journal
/// is touched), so a stray `--keywords ""` can never become a run that
/// half-happens. Values are stored trimmed; nothing else is normalized.
fn keyword_value(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err("keyword must not be empty".to_string())
    } else {
        Ok(trimmed.to_string())
    }
}

/// Refuse a folder where a command needs one regular file.
///
/// `organize` and `classify` decide the placement of one file: the plan layer
/// already refuses a source that is not a file (`PlanError::SourceNotAFile`),
/// but by then a folder has been through the repository policy, the Spotlight
/// search and the classifier, and the report reads like a real verdict (exit
/// 0, "no move"). The type check belongs at the boundary, before the policy,
/// the key, the journal and the network, and `label` is the command that takes
/// folders.
fn require_regular_file(target: &Path, command: &str) -> Result<()> {
    if target.is_dir() {
        anyhow::bail!(
            "{command} works on one file, and {} is a folder: name a file inside it, \
             or use `kaseifu label <folder>` to name the folder itself",
            target.display()
        );
    }
    Ok(())
}

/// `organize` with or without the interactive selection (ZC-13).
///
/// `--keywords` reaches only the classifier branch: clap rejects the flag
/// together with `--to` or `--select` (both decide without Jev), so those two
/// branches cannot observe it.
async fn dispatch_organize(
    options: OrganizeOptions,
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    require_regular_file(&options.file, "organize")?;
    if let Some(destination) = options.to {
        return handle_organize_to(
            &options.file,
            &destination,
            options.execute,
            options.dry_run,
            format,
        );
    }
    if options.select {
        handle_organize_select(
            &options.file,
            options.execute,
            options.dry_run,
            options.yes,
            &options.roots,
            format,
            overrides,
        )
        .await
    } else {
        handle_organize(
            &options.file,
            options.execute,
            options.dry_run,
            options.explain,
            &options.keywords,
            &options.roots,
            format,
            overrides,
        )
        .await
    }
}

/// `kaseifu` with no subcommand: guidance only (ZC-2).
///
/// Exit code 0, no usage error, and no side effects: no journal, no network,
/// no completion refresh, nothing on stdin. The key state is read the same way
/// `doctor` reads it (user TOML with a default fallback, Keychain through the
/// resolver), so a broken configuration still prints guidance.
fn handle_usage(format: OutputFormat) -> Result<()> {
    let (key_line, key_configured) = usage_key_state();
    let lines = vec![
        "kaseifu organizes files into the folders they belong to (macOS).".to_string(),
        String::new(),
        "  kaseifu classify <file>   decide where a file belongs (nothing moves)".to_string(),
        "  kaseifu organize <file>   plan the move; --execute performs it".to_string(),
        "  kaseifu doctor            check whether kaseifu is ready to use".to_string(),
        String::new(),
        "Files are never moved unless you pass --execute.".to_string(),
        format!("API key: {key_line}"),
        "Run kaseifu --help for every command.".to_string(),
    ];
    let json = serde_json::json!({
        "about": "Semantic file organization for macOS",
        "commands": [
            {"name": "classify", "purpose": "decide where a file belongs (nothing moves)"},
            {"name": "organize", "purpose": "plan the move; --execute performs it"},
            {"name": "doctor", "purpose": "check whether kaseifu is ready to use"},
        ],
        "execute_required": true,
        "api_key_configured": key_configured,
        "help": "kaseifu --help",
    })
    .to_string();
    emit_report(format, "KASEIFU", &lines, &json);
    Ok(())
}

/// Key state line for the no-subcommand guidance (never the key itself).
fn usage_key_state() -> (String, bool) {
    let store = keychain_store();
    let file = load_user().unwrap_or_default();
    match kaseifu::config::resolve_with_env(&CliOverrides::default(), &file, &store) {
        Ok(resolved) if resolved.jev.api_key.is_some() => (
            format!("configured ({})", resolved.api_key_origin.label()),
            true,
        ),
        Ok(resolved) => (usage_missing_key_line(resolved.key_source.mode), false),
        Err(_) => (
            "could not be checked; run kaseifu doctor".to_string(),
            false,
        ),
    }
}

/// What to do when no key is configured, per source mode.
fn usage_missing_key_line(mode: KeySourceMode) -> String {
    match mode {
        KeySourceMode::Auto => {
            "not configured; run kaseifu setup, or enter it when a Jev command asks".to_string()
        }
        KeySourceMode::Env => {
            "not configured (KASEIFU_KEY_SOURCE=env); run kaseifu setup, set JEV_API_KEY in .env, or enter it when a Jev command asks"
                .to_string()
        }
        KeySourceMode::Keychain => {
            "not configured (KASEIFU_KEY_SOURCE=keychain); run kaseifu setup, or enter it when a Jev command asks"
                .to_string()
        }
    }
}

/// `inspect`: one observation pass, Rich or JSON (read-only).
fn handle_inspect(path: &Path, all: bool, verbose: bool, format: OutputFormat) -> Result<()> {
    let mode = resolve_mode(format);
    let ctx = context::builder::build(path)?;
    if mode.rich {
        let normalized = normalize::normalize_with_options(ctx.clone(), &inspect_image_options())?;
        inspect_view::print_rich(&ctx, &normalized, all, verbose, mode.color);
    } else {
        println!("{}", serde_json::to_string_pretty(&ctx)?);
    }
    Ok(())
}

/// Image extraction toggles for read-only commands.
///
/// Best-effort user TOML (falls back to defaults so `inspect` never fails
/// on configuration); honors `[metadata.image]` without touching secrets.
fn inspect_image_options() -> kaseifu::context::image_metadata::MetadataOptions {
    load_user()
        .ok()
        .map(|file| {
            kaseifu::context::image_metadata::MetadataOptions::from_resolved(
                &kaseifu::config::resolve_with_env(
                    &CliOverrides::default(),
                    &file,
                    &KeychainStore::production(),
                )
                .map(|resolved| resolved.metadata)
                .unwrap_or(fallback_metadata()),
            )
        })
        .unwrap_or_default()
}

/// Resolved metadata defaults when configuration cannot load.
fn fallback_metadata() -> kaseifu::config::ResolvedMetadata {
    kaseifu::config::ResolvedMetadata {
        image_enabled: kaseifu::config::defaults::DEFAULT_METADATA_IMAGE_ENABLED,
        spotlight: kaseifu::config::defaults::DEFAULT_METADATA_SPOTLIGHT,
        exif_fallback: kaseifu::config::defaults::DEFAULT_METADATA_EXIF_FALLBACK,
        send_capture_time_to_jev: kaseifu::config::defaults::DEFAULT_SEND_CAPTURE_TIME_TO_JEV,
        send_gps_to_jev: kaseifu::config::defaults::DEFAULT_SEND_GPS_TO_JEV,
        weather_enabled: kaseifu::config::defaults::DEFAULT_WEATHER_ENABLED,
    }
}

/// `organize`: decide, plan, then dry-run or move (journaled).
///
/// `--explain` adds the threshold view (ZC-5); the default output keeps the
/// historical sections. `--keywords` (v112) ride the boundary decorator into
/// the Jev request only; a repository rule wins over them and the report says
/// so instead of dropping them silently.
#[allow(clippy::too_many_arguments)]
async fn handle_organize(
    file: &Path,
    execute: bool,
    dry_run: bool,
    explain: bool,
    keywords: &[String],
    roots: &[PathBuf],
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    let actually_move = execute && !dry_run;

    // A repository policy rule decides before the API key is resolved: a rule
    // hit needs neither Discovery nor Jev, so a governed repository works
    // offline and without credentials. Asking for the rule first also keeps a
    // key-less run from creating the journal before it fails.
    if let Some(hit) = organize::rule_hit(file)? {
        let history = OperationHistory::open(journal_path())?;
        let mut report = organize::rule_report(file, hit, actually_move, &history)?;
        // The rule wins over `--keywords`: nothing was sent to Jev, and the
        // report states that rather than hiding the flag.
        report.keywords = KeywordDelivery::unused(keywords);
        return print_organize_report(
            &report,
            file,
            actually_move,
            explain,
            format,
            kaseifu::policy::decision::Thresholds::default(),
        );
    }

    let resolved = resolve_for_jev_command(overrides)?;
    validate_endpoint_value(&resolved.jev.endpoint)?;
    let real = RealJevIntegration::from_resolved_full(&resolved);
    // The one place `--keywords` enter the decision - the same decorator
    // `classify` uses - which also records whether Jev was consulted at all
    // (no candidates means no call, and the report must say so honestly).
    let jev = KeywordJevIntegration::new(&real, keywords);
    let history = OperationHistory::open(journal_path())?;

    let mut report = organize::organize_file_with_search(
        file,
        &jev,
        &history,
        actually_move,
        policy_thresholds(&resolved),
        &kaseifu::context::image_metadata::MetadataOptions::from_resolved(&resolved.metadata),
        scoped_search(roots),
    )
    .await?;
    report.keywords = jev.delivery();

    print_organize_report(
        &report,
        file,
        actually_move,
        explain,
        format,
        policy_thresholds(&resolved),
    )
}

/// Render one organize report: JSON, Rich panel or plain text.
///
/// `explain` is a classifier view (thresholds and gaps), so a repository rule
/// hit does not add it: the rule is the whole reason.
fn print_organize_report(
    report: &organize::OrganizeReport,
    file: &Path,
    actually_move: bool,
    explain: bool,
    format: OutputFormat,
    thresholds: kaseifu::policy::decision::Thresholds,
) -> Result<()> {
    let explain = explain && report.rule.is_none();
    let mode = resolve_mode(format);
    if format == OutputFormat::Json {
        let explanation = explain.then(|| organize_view::explanation_for(report, thresholds));
        println!(
            "{}",
            serde_json::to_string_pretty(&organize_view::json_report(
                report,
                file,
                actually_move,
                explanation.as_ref(),
            ))?
        );
    } else if mode.rich {
        organize_view::print_rich(report, file, actually_move, mode.color, thresholds, explain);
    } else {
        print!(
            "{}",
            organize_view::render_text_with(report, file, actually_move, thresholds, explain)
        );
    }
    Ok(())
}

/// `organize --select`: pick the destination by hand (ZC-13).
///
/// Discovery only: Jev is never consulted, so this path needs no API key,
/// never reads or writes the Keychain and never opens a network connection.
/// The plan layer re-validates the destination (usable folder, no
/// collision); the move is journaled with NULL candidate/confidence/margin
/// columns so `undo` and `doctor` can tell a human move from a Jev move.
/// `--format json` prints the candidate list instead of prompting.
async fn handle_organize_select(
    file: &Path,
    execute: bool,
    dry_run: bool,
    yes: bool,
    roots: &[PathBuf],
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    let actually_move = execute && !dry_run;
    let mode = resolve_mode(format);

    if format == OutputFormat::Json {
        return print_select_candidates(file, execute, roots, overrides);
    }

    // TTY first: without a terminal the selection must fail before any work
    // (no `mdfind` run, no prompt, nothing read).
    if !std::io::stdin().is_terminal() {
        anyhow::bail!(SELECT_NON_TTY_GUIDANCE);
    }

    let candidates = select_candidates(file, roots, overrides)?;
    if candidates.is_empty() {
        print!("{}", select_view::no_candidates_text(mode.rich, mode.color));
        return Ok(());
    }

    print!(
        "{}",
        select_view::render_menu(file, &candidates, mode.rich, mode.color)
    );
    let Some(chosen) = prompt_select_choice(&candidates)? else {
        println!("{}", select_view::cancelled_line());
        return Ok(());
    };

    run_selected_move(file, &candidates[chosen], actually_move, yes, mode)
}

/// Plan, display and (when requested) perform the chosen manual move.
fn run_selected_move(
    file: &Path,
    candidate: &kaseifu::models::candidate::CandidateDestination,
    actually_move: bool,
    yes: bool,
    mode: kaseifu::presentation::OutputMode,
) -> Result<()> {
    let move_plan = match plan::build_manual_move_plan(file, candidate) {
        Ok(move_plan) => move_plan,
        Err(error) => {
            anyhow::bail!(
                "cannot move this file: {}",
                organize_view::plan_error_message(&error, mode.rich, mode.color)
            );
        }
    };
    // A human picked this destination, so it is allowed even when it is another
    // working copy of the source's repository (issue #17): the report says so in
    // one line instead of refusing.
    let other_checkout = other_checkout_root(file, &candidate.path);
    print!(
        "{}",
        select_view::render_plan(
            &move_plan,
            candidate,
            actually_move,
            mode.rich,
            mode.color,
            other_checkout.as_deref()
        )
    );

    if !actually_move {
        return Ok(());
    }
    if !confirm_manual_move(yes)? {
        println!("{}", select_view::cancelled_line());
        return Ok(());
    }
    execute_manual_move_report(&move_plan, mode.rich, mode.color, other_checkout.as_deref())
}

/// The working-copy root a manual destination belongs to, when it is another
/// working copy of the source's repository (issue #17).
///
/// `None` covers every ordinary case: the same checkout, a different
/// repository, or a path outside git.
fn other_checkout_root(file: &Path, destination: &Path) -> Option<PathBuf> {
    checkout::other_working_copy(file, destination).map(|roots| roots.root)
}

/// Non-TTY guidance for `organize --select` (ZC-13).
///
/// `discover` is deliberately not named: it stays a hidden diagnostic view.
const SELECT_NON_TTY_GUIDANCE: &str = "interactive selection needs a terminal (stdin is not a TTY)\nlist the candidate destinations in JSON: kaseifu organize <file> --select --format json\nmove into a chosen directory without asking: kaseifu organize <file> --to <dir> [--execute]";

/// `organize --to <dir>`: move the file into a named directory (ZC-14).
///
/// Non-interactive by design: the destination comes from the flag, so no
/// terminal is needed and no confirmation is asked (`--execute` is the
/// explicit request, like the batch path). Validation reuses the manual-move
/// plan (excluded destinations, missing sources, collisions), and the move
/// is journaled on the manual path so `undo` reverses it. `--format json`
/// prints one additive `organize_to` document instead of the text plan.
fn handle_organize_to(
    file: &Path,
    destination: &Path,
    execute: bool,
    dry_run: bool,
    format: OutputFormat,
) -> Result<()> {
    let actually_move = execute && !dry_run;
    let mode = resolve_mode(format);
    let json = format == OutputFormat::Json;
    if is_noop_to(file, destination) {
        anyhow::bail!("already in {}; nothing to move", destination.display());
    }
    let candidate = kaseifu::models::candidate::CandidateDestination {
        id: "--to".to_string(),
        path: destination.to_path_buf(),
        score: 0.0,
        evidence_count: 0,
        reasons: vec!["named with --to".to_string()],
        origin: Default::default(),
    };
    let move_plan = match plan::build_manual_move_plan(file, &candidate) {
        Ok(move_plan) => move_plan,
        Err(error) => {
            anyhow::bail!(
                "cannot move this file: {}",
                organize_view::plan_error_message(&error, mode.rich, mode.color)
            );
        }
    };
    // `--to` is a human naming the path, so a destination in another working
    // copy of the same repository is allowed; one warning line says where the
    // file lands (issue #17).
    let other_checkout = other_checkout_root(file, destination);
    if !actually_move {
        if json {
            println!(
                "{}",
                organize_to_json(
                    file,
                    destination,
                    &move_plan,
                    false,
                    None,
                    other_checkout.as_deref()
                )
            );
        } else {
            print!(
                "{}",
                select_view::render_explicit_plan(
                    &move_plan,
                    destination,
                    false,
                    mode.rich,
                    mode.color,
                    other_checkout.as_deref()
                )
            );
        }
        return Ok(());
    }
    let history = OperationHistory::open(journal_path())?;
    match mover::execute_manual_move(&move_plan, &history) {
        Ok(mover::MoveOutcome::Moved { operation_id }) => {
            if json {
                println!(
                    "{}",
                    organize_to_json(
                        file,
                        destination,
                        &move_plan,
                        true,
                        Some(&operation_id),
                        other_checkout.as_deref()
                    )
                );
            } else {
                print!(
                    "{}",
                    select_view::render_explicit_moved(
                        &move_plan,
                        &operation_id,
                        mode.rich,
                        mode.color,
                        other_checkout.as_deref()
                    )
                );
            }
            Ok(())
        }
        Ok(mover::MoveOutcome::WouldMove) => {
            // execute_manual_move always performs the move; this arm only
            // keeps the outcome match exhaustive.
            anyhow::bail!("the move was not performed")
        }
        Err(error) => anyhow::bail!("move failed: {error:?}"),
    }
}

/// True when `--to` names the directory the file already sits in.
///
/// Compared by canonical path so `./docs`, `docs/` and symlinked spellings
/// of the same directory all read as a no-op (a move there would collide
/// with the source itself).
fn is_noop_to(file: &Path, destination: &Path) -> bool {
    let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();
    match (
        std::fs::canonicalize(&parent),
        std::fs::canonicalize(destination),
    ) {
        (Ok(current), Ok(named)) => current == named,
        _ => false,
    }
}

/// The `--to` JSON document (additive shape, only this flag prints it).
///
/// `other_checkout` adds one `checkout` object when the destination is another
/// working copy of the source's repository (issue #17); every historical key
/// keeps its name and type, and a run without that case prints the same
/// document as before.
fn organize_to_json(
    file: &Path,
    destination: &Path,
    plan: &plan::MovePlan,
    executed: bool,
    operation_id: Option<&str>,
    other_checkout: Option<&Path>,
) -> serde_json::Value {
    let mut value = serde_json::json!({
        "organize_to": {
            "file": file.display().to_string(),
            "destination": destination.display().to_string(),
            "destination_path": plan.destination_path.display().to_string(),
            "executed": executed,
            "operation_id": operation_id,
        }
    });
    if let Some(root) = other_checkout {
        let raw = root.display().to_string();
        value["organize_to"]["checkout"] = serde_json::json!({
            "another_working_copy": true,
            "root": raw,
            "notice": select_view::cross_checkout_notice(&raw),
        });
    }
    value
}

/// `--select --format json`: the candidate list, no interaction, no Jev.
fn print_select_candidates(
    file: &Path,
    execute: bool,
    roots: &[PathBuf],
    overrides: &CliOverrides,
) -> Result<()> {
    if execute {
        anyhow::bail!(
            "--format json lists the candidate destinations and does not select; \
             run without --format json to select and move interactively"
        );
    }
    let candidates = select_candidates(file, roots, overrides)?;
    println!("{}", serde_json::to_string_pretty(&candidates)?);
    Ok(())
}

/// Discovery for the selection flow (observe -> normalize -> discover; no Jev).
fn select_candidates(
    file: &Path,
    roots: &[PathBuf],
    overrides: &CliOverrides,
) -> Result<Vec<kaseifu::models::candidate::CandidateDestination>> {
    let resolved = resolve_for(overrides)?;
    let (_, outcome) = pipeline::discover_candidates_with_options(
        file,
        scoped_search(roots),
        &kaseifu::context::image_metadata::MetadataOptions::from_resolved(&resolved.metadata),
    )?;
    Ok(outcome.candidates)
}

/// Ask until a valid answer arrives; `None` means the user cancelled.
fn prompt_select_choice(
    candidates: &[kaseifu::models::candidate::CandidateDestination],
) -> Result<Option<usize>> {
    loop {
        let answer = prompt::prompt_line(select_ops::SELECT_PROMPT, None)?;
        match select_ops::parse_select_command(&answer, candidates.len()) {
            Ok(select_ops::SelectCommand::Quit) => return Ok(None),
            Ok(select_ops::SelectCommand::Choose(index)) => return Ok(Some(index)),
            Err(message) => eprintln!("{message}"),
        }
    }
}

/// `--yes` skips the confirmation; the default is to ask and to cancel.
fn confirm_manual_move(yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    prompt::confirm("Move this file?", false)
}

/// Perform the chosen manual move and report it (journal included).
fn execute_manual_move_report(
    plan: &kaseifu::operations::plan::MovePlan,
    rich: bool,
    color: bool,
    other_checkout: Option<&Path>,
) -> Result<()> {
    let history = OperationHistory::open(journal_path())?;
    match mover::execute_manual_move(plan, &history) {
        Ok(mover::MoveOutcome::Moved { operation_id }) => {
            print!(
                "{}",
                select_view::render_moved(plan, &operation_id, rich, color, other_checkout)
            );
            Ok(())
        }
        Ok(mover::MoveOutcome::WouldMove) => {
            // execute_manual_move always performs the move; this arm only
            // keeps the outcome match exhaustive.
            anyhow::bail!("the move was not performed")
        }
        Err(error) => anyhow::bail!("move failed: {error:?}"),
    }
}

/// `move`: one or more paths into one directory, no decision involved
/// (issues #22 and #25).
///
/// The command exists because `organize` refuses a folder on purpose (#14) and
/// the journal, `undo` and the destination rules already handle folders. Dry
/// run is the default; `--execute` is the only mutation path.
fn handle_move(
    paths: &[PathBuf],
    destination: &Path,
    create_dir: bool,
    execute: bool,
    dry_run: bool,
    format: OutputFormat,
) -> Result<()> {
    let actually_move = execute && !dry_run;
    let batch = relocate::plan_batch(paths, destination, create_dir)
        .map_err(|error| anyhow::anyhow!("cannot move this path: {error}"))?;
    // One path keeps the one-path wording: the reason names that path, not a
    // batch summary.
    if let [item] = batch.items.as_slice()
        && let Err(error) = &item.plan
    {
        anyhow::bail!("cannot move this path: {error}");
    }

    if !actually_move {
        relocate::dry_run_batch(&batch)
            .map_err(|error| anyhow::anyhow!("cannot move this path: {error}"))?;
        print_move_report(&batch, Option::None, false, format);
        return Ok(());
    }

    let history = OperationHistory::open(journal_path())?;
    let outcome = relocate::execute_batch(&batch, &history)
        .map_err(|error| anyhow::anyhow!("move failed: {error}"))?;
    if let [item] = outcome.items.as_slice()
        && let Some(error) = &item.error
    {
        anyhow::bail!("move failed: {error}");
    }
    print_move_report(&batch, Some(&outcome), true, format);

    // A partial failure is reported per path above; the exit code still says
    // that something did not happen.
    let failed = outcome.items.iter().filter(|item| !item.moved()).count();
    if failed > 0 {
        anyhow::bail!(
            "{failed} of {} paths could not be moved",
            outcome.items.len()
        );
    }
    Ok(())
}

/// The `create directory:` row for a batch (issue #25): the leaf that will be
/// made, and how many parent folders come with it.
///
/// One row per destination directory, shared by `move` and `cluster` so both
/// say the same thing about the same creation.
fn create_directory_line(missing: &[PathBuf]) -> Option<String> {
    let leaf = missing.last()?;
    Some(match missing.len() - 1 {
        0 => format!("create directory: {}", leaf.display()),
        1 => format!(
            "create directory: {} (with 1 parent folder)",
            leaf.display()
        ),
        count => format!(
            "create directory: {} (with {count} parent folders)",
            leaf.display()
        ),
    })
}

/// The `move` report: text rows or one `move` JSON document.
///
/// One path keeps the shape it had in issue #22 (`source` / `destination` /
/// `kind` / `operation_id`); several paths add a numbered line per path and a
/// `batch` row. Every new JSON key is additive, and the legacy scalar keys are
/// written whenever there is exactly one path.
fn print_move_report(
    batch: &relocate::MoveBatch,
    outcome: Option<&relocate::BatchOutcome>,
    executed: bool,
    format: OutputFormat,
) {
    let single = batch.items.len() == 1;
    let mut lines = Vec::new();
    lines.extend(create_directory_line(&batch.missing_directories));

    if single {
        let item = &batch.items[0];
        match &item.plan {
            Ok(plan) => {
                lines.push(format!("source: {}", plan.source.display()));
                lines.push(format!("destination: {}", plan.destination_path.display()));
                lines.push(format!("kind: {}", plan.kind.as_str()));
            }
            Err(error) => {
                lines.push(format!("source: {}", item.source.display()));
                lines.push(format!("error: {error}"));
            }
        }
    } else {
        lines.push(format!("paths: {}", batch.items.len()));
        for (index, item) in batch.items.iter().enumerate() {
            let number = index + 1;
            match &item.plan {
                Ok(plan) => lines.push(format!(
                    "{number}. {} -> {}",
                    plan.source.display(),
                    plan.destination_path.display()
                )),
                Err(error) => lines.push(format!(
                    "{number}. {} -> error: {error}",
                    item.source.display()
                )),
            }
        }
    }

    if executed {
        let ids: Vec<&str> = outcome
            .map(|outcome| {
                outcome
                    .items
                    .iter()
                    .filter_map(|item| item.operation_id.as_deref())
                    .collect()
            })
            .unwrap_or_default();
        if single {
            lines.push(format!(
                "operation_id: {}",
                ids.first().copied().unwrap_or_default()
            ));
        } else if let Some(outcome) = outcome {
            lines.push(format!("batch: {}", outcome.batch_id));
            lines.push(format!("operation_id: {}", ids.join(", ")));
        }
        // Only a performed move can be undone; a dry run must not promise it.
        lines.push("undo reverses the move".to_string());
    } else {
        lines.push("mode: dry-run (nothing moved; pass --execute to move)".to_string());
    }

    let json =
        serde_json::json!({ "move": move_report_document(batch, outcome, executed) }).to_string();
    emit_report(format, "Move", &lines, &json);
}

/// The JSON document for one `move` run (additive; see [`print_move_report`]).
fn move_report_document(
    batch: &relocate::MoveBatch,
    outcome: Option<&relocate::BatchOutcome>,
    executed: bool,
) -> serde_json::Value {
    let paths = |paths: &[std::path::PathBuf]| {
        paths
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect::<Vec<_>>()
    };
    let items: Vec<serde_json::Value> = batch
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let item_outcome = outcome.and_then(|outcome| outcome.items.get(index));
            match &item.plan {
                Ok(plan) => serde_json::json!({
                    "source": plan.source.to_string_lossy(),
                    "destination_path": plan.destination_path.to_string_lossy(),
                    "kind": plan.kind.as_str(),
                    "operation_id": item_outcome.and_then(|item| item.operation_id.clone()),
                    "error": item_outcome.and_then(|item| item.error.as_ref().map(|error| error.to_string())),
                }),
                Err(error) => serde_json::json!({
                    "source": item.source.to_string_lossy(),
                    "destination_path": serde_json::Value::Null,
                    "kind": serde_json::Value::Null,
                    "operation_id": serde_json::Value::Null,
                    "error": error.to_string(),
                }),
            }
        })
        .collect();

    let mut document = serde_json::Map::new();
    document.insert(
        "destination_directory".to_string(),
        serde_json::json!(batch.destination_directory.to_string_lossy()),
    );
    document.insert("executed".to_string(), serde_json::json!(executed));
    document.insert(
        "create_directories".to_string(),
        serde_json::json!(paths(&batch.missing_directories)),
    );
    document.insert("items".to_string(), serde_json::json!(items));
    if let Some(outcome) = outcome {
        document.insert("batch_id".to_string(), serde_json::json!(outcome.batch_id));
        document.insert(
            "created_directories".to_string(),
            serde_json::json!(paths(&outcome.created_directories)),
        );
    }
    if let Some(item) = batch.items.first()
        && batch.items.len() == 1
    {
        let item_outcome = outcome.and_then(|outcome| outcome.items.first());
        match &item.plan {
            Ok(plan) => {
                document.insert(
                    "source".to_string(),
                    serde_json::json!(plan.source.to_string_lossy()),
                );
                document.insert(
                    "destination_path".to_string(),
                    serde_json::json!(plan.destination_path.to_string_lossy()),
                );
                document.insert("kind".to_string(), serde_json::json!(plan.kind.as_str()));
            }
            Err(_) => {
                document.insert(
                    "source".to_string(),
                    serde_json::json!(item.source.to_string_lossy()),
                );
                document.insert("destination_path".to_string(), serde_json::Value::Null);
                document.insert("kind".to_string(), serde_json::Value::Null);
            }
        }
        document.insert(
            "operation_id".to_string(),
            serde_json::json!(item_outcome.and_then(|item| item.operation_id.clone())),
        );
    }
    serde_json::Value::Object(document)
}

/// The parsed `upload` flags, grouped so the handler stays readable.
struct UploadFlags {
    execute: bool,
    dry_run: bool,
    overwrite: bool,
    region: Option<String>,
    endpoint_url: Option<String>,
}

/// `upload`: send files and folders to Amazon S3 (issue #68).
///
/// The plan is complete before anything is sent, so the dry run is the whole
/// plan and a duplicate key stops the run with zero transfers. `--execute` is
/// the only path that resolves credentials and builds a client. The local files
/// are never moved, nothing is journaled, and `undo` stays a local operation.
async fn handle_upload(
    paths: &[PathBuf],
    destination: &str,
    flags: UploadFlags,
    format: OutputFormat,
) -> Result<()> {
    let destination = kaseifu::upload::parse_destination(destination)
        .map_err(|error| anyhow::anyhow!("cannot upload to this destination: {error}"))?;
    let mut plan = kaseifu::upload::plan::build_plan(paths, &destination)
        .map_err(|error| anyhow::anyhow!("cannot plan this upload: {error}"))?;
    let executed = flags.execute && !flags.dry_run;
    // What kaseifu can name without the SDK: the flag and the environment. A
    // region that lives in the AWS configuration is resolved by the SDK when a
    // transfer starts, and its answer replaces this one below.
    let mut region = kaseifu::upload::s3::resolve_region(flags.region.as_deref());
    let mut failure = None;
    if executed {
        let options = kaseifu::upload::RunOptions {
            overwrite: flags.overwrite,
            region: flags.region.clone(),
            endpoint_url: flags.endpoint_url.clone(),
        };
        let outcome = kaseifu::upload::s3::upload_all(&mut plan, &options).await;
        region = outcome.region.or(region);
        failure = outcome.error.map(|error| error.to_string());
    }
    let context = upload_view::ReportContext {
        region: region.as_deref(),
        endpoint_url: flags.endpoint_url.as_deref(),
        executed,
        overwrite: flags.overwrite,
        error: failure.as_deref(),
    };
    let lines = upload_view::report_lines(&plan, &context);
    let json = upload_view::report_json(&plan, &context).to_string();
    emit_report(format, "Upload", &lines, &json);

    // The report above states every reason; the exit code states that something
    // did not go. A run that could not start at all names that one reason.
    if let Some(error) = failure {
        anyhow::bail!("{error}");
    }
    let failed = plan.failures();
    if failed > 0 {
        // A dry run sent nothing at all: saying "were not uploaded" of a run
        // that never tried would be a misleading summary of its own report.
        let files = plan.files();
        if executed {
            anyhow::bail!("{failed} of {files} files were not uploaded");
        }
        anyhow::bail!("{failed} of {files} files cannot be uploaded");
    }
    Ok(())
}

/// `cluster`: file a directory's flat files into the folders they belong in
/// (issues #26, #28, #50).
///
/// The plan is always computed first; `--execute` is the only mutation path.
/// Without `--create-dir` nothing is created and no model is asked anything;
/// naming uses the model or the deterministic type name only when the run
/// builds folders. `--by-date` (issue #50) builds folders by definition and
/// names them with dates, so it never asks the model either.
#[allow(clippy::too_many_arguments)]
async fn handle_cluster(
    dir: &Path,
    min: Option<usize>,
    max: Option<usize>,
    include_folders: bool,
    recursive: bool,
    by_type: bool,
    name_source: ClusterNameSource,
    destination: DestinationBase,
    create_dir: bool,
    by_date: bool,
    execute: bool,
    dry_run: bool,
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    let options = cluster_options(
        min,
        max,
        include_folders,
        recursive,
        by_type,
        name_source,
        destination,
        create_dir,
        by_date,
    )?;
    let actually_move = execute && !dry_run;
    // Resolving is local and never prompts. A run that creates nothing never
    // asks the model, so no key is read for it at all, and a date run has no
    // name to ask about.
    let namer = if create_dir && !by_date {
        resolve_for(overrides).ok()
    } else {
        None
    };
    let (namer, mut note) = cluster_namer(namer.as_ref(), name_source);
    let plan = cluster::plan(dir, &options, namer.as_ref()).await?;
    if let Some(reason) = &plan.naming_failure {
        note = Some(reason.clone());
    }
    for group in &plan.groups {
        relocate::dry_run_batch(&group.batch)
            .map_err(|error| anyhow::anyhow!("cannot file '{}': {error}", group.label()))?;
    }

    if !actually_move {
        print_cluster_report(
            &plan,
            Option::None,
            note.as_deref(),
            false,
            format,
            name_source,
        );
        return Ok(());
    }
    if plan.groups.is_empty() {
        anyhow::bail!(nothing_to_file(&plan));
    }

    let history = OperationHistory::open(journal_path())?;
    let outcome = cluster::execute(&plan, &history)?;
    print_cluster_report(
        &plan,
        Some(&outcome),
        note.as_deref(),
        true,
        format,
        name_source,
    );
    match cluster_failure(&outcome) {
        Some(message) => anyhow::bail!(message),
        None => Ok(()),
    }
}

/// Why an executed run has nothing to file.
///
/// The reason is named, not summarised: a run that stopped at `--min`, one
/// whose files are already filed and one whose files carry no usable date need
/// different next steps.
fn nothing_to_file(plan: &cluster::ClusterPlan) -> String {
    if plan.by_date {
        return match (plan.already_placed.len(), plan.undated.len()) {
            (0, undated) => format!(
                "nothing to file: {undated} file(s) have no readable date ({}); they were left in place",
                cluster::date::UNDATED
            ),
            (placed, 0) => {
                format!("nothing to file: {placed} file(s) are already in the destination")
            }
            (placed, undated) => format!(
                "nothing to file: {placed} file(s) are already in the destination, {undated} have no readable date ({})",
                cluster::date::UNDATED
            ),
        };
    }
    match (plan.already_placed.len(), plan.ungrouped.len()) {
        (0, left) => {
            format!("no group reached --min; nothing to file ({left} file(s) left in place)")
        }
        (placed, 0) => format!("nothing to file: {placed} file(s) are already in the destination"),
        (placed, left) => format!(
            "nothing to file: {placed} file(s) are already in the destination, {left} left in place"
        ),
    }
}

/// Where a run creates its folders (issue #27): the OS standard folder for
/// each kind unless `--to` or `--in-place` says otherwise.
fn cluster_destination(to: Option<PathBuf>, in_place: bool) -> DestinationBase {
    match (to, in_place) {
        (Some(base), _) => DestinationBase::Directory(base),
        (None, true) => DestinationBase::InPlace,
        (None, false) => DestinationBase::DefaultDirs,
    }
}

/// The validated run options (`--min`/`--max` bounds, and the flags that do
/// not apply to a date run).
#[allow(clippy::too_many_arguments)]
fn cluster_options(
    min: Option<usize>,
    max: Option<usize>,
    include_folders: bool,
    recursive: bool,
    by_type: bool,
    name_source: ClusterNameSource,
    destination: DestinationBase,
    create_dir: bool,
    by_date: bool,
) -> Result<ClusterOptions> {
    // A date folder is named by a date, so a model-named folder would be a
    // promise this mode cannot keep (issue #50 decision 12). `type` is clap's
    // default value and names nothing here either, so it stays accepted.
    if by_date && name_source != ClusterNameSource::Type {
        anyhow::bail!(
            "--by-date names its folders with dates, so --name-source {} does not apply",
            name_source.as_str()
        );
    }
    let options = ClusterOptions {
        min: min.unwrap_or(2),
        max: max.unwrap_or(20),
        include_folders,
        recursive,
        by_type,
        destination,
        create_dir,
        by_date,
    };
    if options.min == 0 {
        anyhow::bail!("--min must be at least 1");
    }
    if options.max < options.min {
        anyhow::bail!("--max must not be smaller than --min");
    }
    Ok(options)
}

/// The namer for this run and the reason it is deterministic, when it is.
fn cluster_namer(
    resolved: Option<&ResolvedConfig>,
    mode: ClusterNameSource,
) -> (Box<dyn GroupNamer>, Option<String>) {
    let jev = resolved.and_then(JevNamer::from_resolved);
    match (mode, jev) {
        // Explicitly deterministic: the model is never called (and never asked
        // for a key), which is the predictable choice for folder names.
        (ClusterNameSource::Type, _) => (Box::new(TypeNamer), None),
        (_, Some(namer)) => (Box::new(namer), None),
        (ClusterNameSource::Auto | ClusterNameSource::Model, None) => {
            (Box::new(TypeNamer), Some("no Jev key".to_string()))
        }
    }
}

/// A summary of what an executed run failed to do, if anything.
fn cluster_failure(outcome: &cluster::ClusterOutcome) -> Option<String> {
    let groups = outcome
        .groups
        .iter()
        .filter(|group| group.error.is_some())
        .count();
    let items: usize = outcome
        .groups
        .iter()
        .map(|group| group.items.iter().filter(|item| !item.moved()).count())
        .sum();
    match (groups, items) {
        (0, 0) => None,
        (0, items) => Some(format!("{items} file(s) could not be filed")),
        (groups, 0) => Some(format!("{groups} group(s) could not be filed")),
        (groups, items) => Some(format!(
            "{groups} group(s) and {items} file(s) could not be filed"
        )),
    }
}

/// The one-line naming summary of a run.
fn cluster_naming_line(plan: &cluster::ClusterPlan, note: Option<&str>) -> String {
    // A date run has no name to choose: the folder is the date (issue #50).
    if plan.by_date {
        return format!(
            "naming: date ({} from each file's modified date, local time)",
            cluster::date::SHAPE
        );
    }
    if !plan.creates_directory {
        return "naming: none (no folder is created)".to_string();
    }
    if plan.groups.is_empty() {
        return "naming: none (no group to name)".to_string();
    }
    let jev = plan
        .groups
        .iter()
        .filter(|group| group.source == NameSource::Jev)
        .count();
    let fallback = plan.groups.len() - jev;
    match (jev, fallback) {
        (_, 0) => "naming: jev".to_string(),
        (0, _) => match note {
            Some(note) => format!("naming: fallback (type-based names: {note})"),
            None => "naming: type-based".to_string(),
        },
        _ => format!("naming: jev {jev} group(s), fallback {fallback} group(s)"),
    }
}

/// Where a run that creates nothing files its members.
fn cluster_destination_line(plan: &cluster::ClusterPlan) -> String {
    match &plan.destination {
        DestinationBase::Directory(base) => {
            format!("destination: {} (no directory is created)", base.display())
        }
        _ => "destination: OS standard folders (no directory is created)".to_string(),
    }
}

/// The `cluster` report: text blocks or one `cluster` JSON document.
fn print_cluster_report(
    plan: &cluster::ClusterPlan,
    outcome: Option<&cluster::ClusterOutcome>,
    note: Option<&str>,
    executed: bool,
    format: OutputFormat,
    name_source: ClusterNameSource,
) {
    let mut lines = Vec::new();
    if !plan.creates_directory {
        lines.push(cluster_destination_line(plan));
    }
    let mut number = 0;
    lines.extend(cluster_group_lines(plan, outcome, &mut number));
    lines.extend(cluster_note_lines(plan));
    lines.push(cluster_naming_line(plan, note));
    lines.extend(cluster_tail_lines(outcome, executed));

    let json = serde_json::json!({
        "cluster": cluster_report_document(plan, outcome, note, executed, name_source)
    })
    .to_string();
    // Plain lines, no panel: this report is a list meant to be read in a pipe
    // and parsed by a script, and a panel wraps long paths mid-word.
    if format == OutputFormat::Json {
        println!("{json}");
    } else {
        for line in &lines {
            println!("{line}");
        }
    }
}

/// One block per destination: header, examples, numbered assignments,
/// failures.
///
/// A run that creates a folder names it (`cluster: <name> (...)`) and announces
/// it with the `create directory:` row that `move` prints. A run that files into
/// an existing directory has no name to show, so the header says the type and
/// where it goes (`images -> /Users/me/Pictures (...)`).
fn cluster_group_lines(
    plan: &cluster::ClusterPlan,
    outcome: Option<&cluster::ClusterOutcome>,
    number: &mut usize,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, group) in plan.groups.iter().enumerate() {
        let counts = format!(
            "{} files, {}",
            group.members.len(),
            human_bytes(group.bytes())
        );
        match &group.name {
            Some(name) => lines.push(format!("cluster: {name} ({counts})")),
            None => lines.push(format!(
                "{} -> {} ({counts})",
                group.label(),
                group.directory.display()
            )),
        }
        let examples = group.examples();
        if !examples.is_empty() {
            lines.push(format!("  examples: {}", examples.join(", ")));
        }
        if let Some(line) = create_directory_line(&group.batch.missing_directories) {
            lines.push(format!("  {line}"));
        }
        for member in &group.members {
            *number += 1;
            lines.push(format!(
                "{number}. {} -> {}",
                member.source.display(),
                group.directory.join(&member.name).display()
            ));
        }
        lines.extend(cluster_item_error_lines(plan, outcome, index));
        if let Some(error) = outcome
            .and_then(|outcome| outcome.groups.get(index))
            .and_then(|group| group.error.as_ref())
        {
            lines.push(format!("  ! group failed: {error}"));
        }
    }
    lines
}

/// The `!` lines for a group's failed items.
///
/// A dry run has no outcome to read, so the plan's own refusals (a name already
/// taken at the destination) are reported from the batch: nothing is moved and
/// the reason is still visible.
fn cluster_item_error_lines(
    plan: &cluster::ClusterPlan,
    outcome: Option<&cluster::ClusterOutcome>,
    index: usize,
) -> Vec<String> {
    if let Some(group) = outcome.and_then(|outcome| outcome.groups.get(index)) {
        return group
            .items
            .iter()
            .filter_map(|item| item.error.as_ref())
            .map(|error| format!("  ! {error}"))
            .collect();
    }
    let Some(group) = plan.groups.get(index) else {
        return Vec::new();
    };
    group
        .batch
        .items
        .iter()
        .filter_map(|item| item.plan.as_ref().err())
        .map(|error| format!("  ! {error}"))
        .collect()
}

/// The ungrouped, undated, already-placed, left-alone and skipped sections.
fn cluster_note_lines(plan: &cluster::ClusterPlan) -> Vec<String> {
    let mut lines = Vec::new();
    if !plan.undated.is_empty() {
        lines.push(format!("undated: {} files", plan.undated.len()));
        for member in &plan.undated {
            lines.push(format!(
                "  - {} (left in place: no usable date)",
                member.source.display()
            ));
        }
    }
    if !plan.ungrouped.is_empty() {
        lines.push(format!("ungrouped: {} files", plan.ungrouped.len()));
        for member in &plan.ungrouped {
            lines.push(format!("  - {} (left in place)", member.source.display()));
        }
    }
    if !plan.already_placed.is_empty() {
        lines.push(format!(
            "already in the destination: {} files",
            plan.already_placed.len()
        ));
        for member in &plan.already_placed {
            lines.push(format!("  - {} (left in place)", member.source.display()));
        }
    }
    if !plan.directories.is_empty() {
        lines.push(format!(
            "directories left alone: {}",
            plan.directories.len()
        ));
        for directory in &plan.directories {
            lines.push(format!("  {}", directory.display()));
        }
    }
    if !plan.skipped.is_empty() {
        lines.push(format!("skipped: {}", plan.skipped.len()));
        for path in &plan.skipped {
            lines.push(format!("  {}", path.display()));
        }
    }
    lines
}

/// The closing rows: the batch id and next step, or the dry-run note.
fn cluster_tail_lines(outcome: Option<&cluster::ClusterOutcome>, executed: bool) -> Vec<String> {
    if !executed {
        return vec![
            "mode: dry-run (nothing moved; pass --execute to file these groups)".to_string(),
        ];
    }
    let mut lines = Vec::new();
    if let Some(outcome) = outcome {
        lines.push(format!("batch: {}", outcome.batch_id));
    }
    lines.push("undo reverses the moves".to_string());
    lines
}

/// The JSON document for one `cluster` run.
fn cluster_report_document(
    plan: &cluster::ClusterPlan,
    outcome: Option<&cluster::ClusterOutcome>,
    note: Option<&str>,
    executed: bool,
    name_source: ClusterNameSource,
) -> serde_json::Value {
    let paths = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect::<Vec<_>>()
    };
    let groups: Vec<serde_json::Value> = plan
        .groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let group_outcome = outcome.and_then(|outcome| outcome.groups.get(index));
            let destination_directory = &group.directory;
            let assignments: Vec<serde_json::Value> = group
                .members
                .iter()
                .enumerate()
                .map(|(item_index, member)| {
                    let item = group_outcome.and_then(|group| group.items.get(item_index));
                    let planned = group.batch.items.get(item_index);
                    serde_json::json!({
                        "source": member.source.to_string_lossy(),
                        "destination": destination_directory.join(&member.name).to_string_lossy(),
                        "operation_id": item.and_then(|item| item.operation_id.clone()),
                        "error": item
                            .and_then(|item| item.error.as_ref().map(|error| error.to_string()))
                            .or_else(|| planned.and_then(|item| item.plan.as_ref().err().map(|error| error.to_string()))),
                    })
                })
                .collect();
            serde_json::json!({
                "name": group.name,
                "date": group.date,
                "kind": group.kind,
                "extension": group.extension,
                "directory": destination_directory.to_string_lossy(),
                "destination_base": group.base.to_string_lossy(),
                "create_directories": paths(&group.batch.missing_directories),
                "file_count": group.members.len(),
                "bytes": group.bytes(),
                "examples": group.examples(),
                "candidates": group.candidates,
                "name_source": group.source.as_str(),
                "assignments": assignments,
                "error": group_outcome.and_then(|group| group.error.clone()),
            })
        })
        .collect();

    serde_json::json!({
        "directory": plan.root.to_string_lossy(),
        "destination_mode": plan.destination.as_str(),
        "destination_base": match &plan.destination {
            DestinationBase::Directory(base) => serde_json::json!(base.to_string_lossy()),
            DestinationBase::DefaultDirs | DestinationBase::InPlace => serde_json::Value::Null,
        },
        "executed": executed,
        "creates_directory": plan.creates_directory,
        "by_date": plan.by_date,
        "groups": groups,
        "ungrouped": plan.ungrouped.iter().map(|member| member.source.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "undated": plan.undated.iter().map(|member| member.source.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "already_in_destination": plan.already_placed.iter().map(|member| member.source.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "directories_left_alone": paths(&plan.directories),
        "skipped": paths(&plan.skipped),
        "naming": {
            // A date run chooses no name at all, and saying `type` there would
            // describe a step that did not happen (issue #50).
            "mode": if plan.by_date { "date" } else { name_source.as_str() },
            "note": note,
            "jev_groups": plan.groups.iter().filter(|group| group.source == NameSource::Jev).count(),
            "fallback_groups": plan.groups.iter().filter(|group| group.source == NameSource::Fallback).count(),
        },
        "batch_id": outcome.map(|outcome| outcome.batch_id.clone()),
    })
}

/// Bytes as a short human-readable string (decimal units; the report is text).
fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let value = bytes as f64;
    if bytes < 1_000 {
        format!("{bytes} B")
    } else if value < MB {
        format!("{:.1} KB", value / KB)
    } else if value < GB {
        format!("{:.1} MB", value / MB)
    } else {
        format!("{:.1} GB", value / GB)
    }
}

/// `watch`: validate roots, then run the debounced FSEvents loop.
async fn handle_watch(
    paths: &[PathBuf],
    execute: bool,
    dry_run: bool,
    roots: &[PathBuf],
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    let actually_move = execute && !dry_run;

    for path in paths {
        if !path.is_dir() {
            anyhow::bail!("watch path is not a directory: {}", path.display());
        }
    }

    let resolved = resolve_for_jev_command(overrides)?;
    validate_endpoint_value(&resolved.jev.endpoint)?;
    let jev = RealJevIntegration::from_resolved_full(&resolved);
    let history = OperationHistory::open(journal_path())?;
    // The scope is where Discovery searches; the watched paths above are what
    // the loop monitors. `--roots` > `[discovery] roots` > the home directory
    // (issue #23), and an external volume is only searched when it is named.
    let scope = discovery::resolve_scope(roots, &resolved.discovery_roots);

    let (sender, receiver) = std::sync::mpsc::channel();
    let _watcher = fsevents::spawn(paths, sender)?;

    print_watch_start(paths, &scope, actually_move, format);
    runner::run_loop_with(
        receiver,
        &jev,
        &history,
        actually_move,
        WatchConfig::default(),
        policy_thresholds(&resolved),
        runner::WatchRunOptions {
            image_options: &kaseifu::context::image_metadata::MetadataOptions::from_resolved(
                &resolved.metadata,
            ),
            json: format == OutputFormat::Json,
            discovery_roots: &scope,
        },
    )
    .await?;
    Ok(())
}

/// `watch` start banner (the mode is always stated, ZC-9).
///
/// With `--format json` the banner is one JSON object (JSON Lines: the loop
/// that follows prints one object per line). The watched paths and the search
/// scope are stated separately, because they are different things: a watched
/// tree is monitored, a scope is searched.
fn print_watch_start(
    paths: &[PathBuf],
    scope: &[PathBuf],
    actually_move: bool,
    format: OutputFormat,
) {
    let scope_text: Vec<String> = scope
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    if format == OutputFormat::Json {
        let roots = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>();
        println!(
            "{}",
            generic::watch_start_json(&roots, &scope_text, !actually_move)
        );
        return;
    }
    let roots = paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mode = resolve_mode(format);
    println!(
        "{}",
        generic::watch_line("start", &roots, !actually_move, mode.color)
    );
    let search = if scope_text.is_empty() {
        "(unscoped: the home directory could not be resolved)".to_string()
    } else {
        scope_text.join(", ")
    };
    println!("{}", generic::status_line("search", &search, mode.color));
}

/// `undo`: restore up to `last` moves, newest first.
///
/// With `--format json` the whole run is one parseable document (the pending
/// warning moves to stderr so stdout stays parseable); otherwise the
/// historical per-step lines are printed unchanged.
fn handle_undo(last: Option<usize>, batch: Option<&str>, format: OutputFormat) -> Result<()> {
    let json = format == OutputFormat::Json;
    let history = OperationHistory::open(journal_path())?;
    let warnings = pending_warning_lines(&history);
    if json {
        for line in &warnings {
            eprintln!("{line}");
        }
    } else {
        let mode = resolve_mode(format);
        if mode.rich {
            println!("{}", generic::header("KASEIFU / UNDO", mode.color));
        }
        for line in &warnings {
            println!("{line}");
        }
    }

    let steps = match batch {
        Some(batch_id) => undo_batch_steps(&history, batch_id),
        None => undo_last_steps(&history, last.unwrap_or(1)),
    };
    emit_undo_steps(&steps, !warnings.is_empty(), json);
    Ok(())
}

/// Up to `last` newest-first steps, stopping at the first refusal.
fn undo_last_steps(history: &OperationHistory, last: usize) -> Vec<UndoStep> {
    let mut steps = Vec::new();
    for _ in 0..last {
        let step = undo_step(history);
        let stop = !matches!(step, UndoStep::Restored { .. });
        steps.push(step);
        if stop {
            break;
        }
    }
    steps
}
/// Every move of one batch, newest first, stopping at the first refusal.
///
/// An unknown batch id (or a batch whose rows are all undone) reads as
/// nothing to undo, exactly like an empty journal.
fn undo_batch_steps(history: &OperationHistory, batch_id: &str) -> Vec<UndoStep> {
    let entries = history
        .successful_moves_in_batch(batch_id)
        .unwrap_or_default();
    if entries.is_empty() {
        return vec![UndoStep::NothingLeft];
    }
    let mut steps = Vec::new();
    for entry in &entries {
        let step = entry_step(history, entry);
        let stop = !matches!(step, UndoStep::Restored { .. });
        steps.push(step);
        if stop {
            break;
        }
    }
    steps
}

/// Report collected steps: the historical per-step lines, or one JSON
/// document when asked (the same shape for `--last` and `--batch`).
fn emit_undo_steps(steps: &[UndoStep], pending_warning: bool, json: bool) {
    let mut restored: Vec<serde_json::Value> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for step in steps {
        match step {
            UndoStep::Restored {
                to,
                undone_move_id,
                operation_id,
                removed,
            } => {
                if json {
                    restored.push(serde_json::json!({
                        "to": to,
                        "undone_move_id": undone_move_id,
                        "operation_id": operation_id,
                        "removed_directories": removed,
                    }));
                } else {
                    println!("restored: {to}\n  (undid {undone_move_id})");
                    for directory in removed {
                        println!("removed created directory: {directory}");
                    }
                }
            }
            UndoStep::NothingLeft => {
                if json {
                    failures.push("nothing left to undo".to_string());
                } else {
                    println!("nothing left to undo");
                }
            }
            UndoStep::Failed { error } => {
                if json {
                    failures.push(error.clone());
                } else {
                    println!("undo failed: {error}");
                }
            }
        }
    }
    if json {
        // No stop and no restore means nothing was asked (`--last 0`) or
        // nothing was journaled: both read as empty, never as failed.
        let status = if restored.is_empty() && failures.is_empty() {
            "empty"
        } else if restored.is_empty() {
            if failures == ["nothing left to undo".to_string()] {
                "empty"
            } else {
                "failed"
            }
        } else if failures.is_empty() {
            "restored"
        } else {
            "partial"
        };
        println!(
            "{}",
            serde_json::json!({
                "undo": {
                    "restored": restored,
                    "failures": failures
                        .iter()
                        .map(|error| serde_json::json!({ "error": error }))
                        .collect::<Vec<_>>(),
                    "status": status,
                    "pending_warning": pending_warning,
                }
            })
        );
    }
}

/// Parsed `rename` arguments (boxed: the struct form keeps `Commands` small).
#[derive(clap::Args, Debug)]
struct RenameCli {
    /// File or folder to rename (a document, an image, a video, or a folder).
    target: Option<PathBuf>,
    /// Rename the file (default is a dry run; cannot be combined with --dry-run).
    #[arg(long, conflicts_with = "dry_run")]
    execute: bool,
    /// Request a dry run explicitly (the default; cannot be combined with --execute).
    #[arg(long)]
    dry_run: bool,
    /// Rename everything inside this folder (bounded), not the folder itself.
    #[arg(long)]
    recursive: bool,
    /// Answer yes to the batch confirmation (used with --recursive --execute).
    #[arg(long, requires = "recursive")]
    yes: bool,
    /// Naming pattern: a P01-P12 id or slug (ai, date-title, ...).
    #[arg(long, value_name = "PATTERN")]
    pattern: Option<String>,
    /// Custom template with {variables} (overrides --pattern).
    #[arg(long, value_name = "TEMPLATE")]
    template: Option<String>,
    /// Stored preset to apply.
    #[arg(long, value_name = "NAME")]
    preset: Option<String>,
    /// Fixed prefix for the {prefix} variable.
    #[arg(long, value_name = "TEXT")]
    prefix: Option<String>,
    /// Fixed suffix for the {suffix} variable.
    #[arg(long, value_name = "TEXT")]
    suffix: Option<String>,
    /// Project for the {project} variable (defaults to the model value).
    #[arg(long, value_name = "TEXT")]
    project: Option<String>,
    /// Sequence number for the {seq} variable.
    #[arg(long, value_name = "N")]
    seq: Option<u32>,
    /// Date format (YYYY-MM-DD, YYYYMMDD, YYYY-MM, YYYY, or Japanese YMD).
    #[arg(long, value_name = "FORMAT")]
    date_format: Option<String>,
    /// List builtin patterns and stored presets.
    #[arg(long)]
    patterns: bool,
    /// List stored presets only.
    #[arg(long)]
    list_presets: bool,
    /// Save --template/--pattern/--preset as the stored preset NAME.
    #[arg(long, value_name = "NAME")]
    save_preset: Option<String>,
    /// Delete the stored preset NAME.
    #[arg(long, value_name = "NAME")]
    delete_preset: Option<String>,
    /// Show the default rule.
    #[arg(long)]
    show_default: bool,
    /// Set the default rule (pattern id, slug, preset name or preset:NAME).
    #[arg(long, value_name = "RULE")]
    set_default: Option<String>,
}

/// `rename`: management flags, or a document dry-run / execution.
async fn handle_rename(args: RenameCli, format: OutputFormat) -> Result<()> {
    // Nothing is opened before the request is understood: a run that only prints
    // the guidance, or that combines a management flag with a target, must not
    // create the journal database behind the caller's back (the no-subcommand
    // guidance behaves the same way, ZC-2). The store is opened only where it
    // is actually read or written.
    if has_management(&args) {
        if args.target.is_some() {
            anyhow::bail!("management flags cannot be combined with a target file");
        }
        let store = RenameStore::open(journal_path())?;
        return rename_management(&store, &args, format);
    }
    let Some(target) = args.target.as_deref() else {
        return rename_guidance(format);
    };
    let store = RenameStore::open(journal_path())?;
    if args.recursive {
        return rename_batch(&store, target, &args, format).await;
    }
    rename_file(&store, target, &args, format).await
}

/// True when any preset/default management flag is present.
fn has_management(args: &RenameCli) -> bool {
    args.patterns
        || args.list_presets
        || args.save_preset.is_some()
        || args.delete_preset.is_some()
        || args.show_default
        || args.set_default.is_some()
}

/// Run the first matching management action (split out for complexity).
fn rename_management(store: &RenameStore, args: &RenameCli, format: OutputFormat) -> Result<()> {
    if args.patterns || args.list_presets {
        return rename_list(store, args.patterns, format);
    }
    if let Some(name) = args.save_preset.as_deref() {
        return rename_save(store, name, args, format);
    }
    if let Some(name) = args.delete_preset.as_deref() {
        return rename_delete(store, name, format);
    }
    if let Some(rule) = args.set_default.as_deref() {
        return rename_set_default(store, rule, format);
    }
    if args.show_default {
        return rename_show_default(store, format);
    }
    rename_guidance(format)
}

/// `rename` without a target or management flag: print guidance only.
fn rename_guidance(format: OutputFormat) -> Result<()> {
    emit_report(
        format,
        "Label",
        &[
            "usage: kaseifu label <file-or-folder> [--pattern PATTERN] [--execute]".to_string(),
            "batch: kaseifu label <folder> --recursive [--execute]".to_string(),
            "documents: txt, md, pdf, html".to_string(),
            "images: jpg, jpeg, png, heic, heif, tif, tiff, webp".to_string(),
            "videos: mp4, mov, m4v, 3gp, 3g2".to_string(),
            "folders: named from what is inside them, never from their own name".to_string(),
            "run `kaseifu label --patterns` to list the naming rules".to_string(),
        ],
        &serde_json::json!({"rename": {"status": "guidance"}}).to_string(),
    );
    Ok(())
}

/// `rename --patterns` / `rename --list-presets`.
fn rename_list(store: &RenameStore, with_builtin: bool, format: OutputFormat) -> Result<()> {
    let mut lines = Vec::new();
    if with_builtin {
        for preset in PRESETS {
            lines.push(format!(
                "{} {} {} - {}",
                preset.id, preset.slug, preset.template, preset.description
            ));
        }
    }
    let stored = store
        .list_presets()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    for preset in &stored {
        lines.push(format!(
            "preset:{} {} ({})",
            preset.name, preset.template, preset.date_format
        ));
    }
    if lines.is_empty() {
        lines.push("no stored presets (builtins are hidden by --list-presets)".to_string());
    }
    let json = serde_json::json!({
        "rename": {
            "status": "patterns",
            "builtin": with_builtin,
            "presets": stored.iter().map(|preset| serde_json::json!({
                "name": preset.name,
                "template": preset.template,
                "date_format": preset.date_format,
            })).collect::<Vec<_>>(),
        }
    })
    .to_string();
    emit_report(format, "Label patterns", &lines, &json);
    Ok(())
}

/// `rename --save-preset NAME` from --template, --pattern or --preset.
fn rename_save(
    store: &RenameStore,
    name: &str,
    args: &RenameCli,
    format: OutputFormat,
) -> Result<()> {
    if args.target.is_some() {
        anyhow::bail!("--save-preset cannot be combined with a target file");
    }
    let (template, date_format) = rename_save_template(store, args)?;
    store
        .save_preset(name, &template, &date_format)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let line = format!("saved preset:{name} {template} ({date_format})");
    let json =
        serde_json::json!({"rename": {"status": "saved", "preset": name, "template": template}})
            .to_string();
    emit_report(format, "Label preset", &[line], &json);
    Ok(())
}

/// Resolve the template and date format a preset save should store.
fn rename_save_template(store: &RenameStore, args: &RenameCli) -> Result<(String, String)> {
    let date_format = args
        .date_format
        .clone()
        .unwrap_or_else(|| "YYYY-MM-DD".to_string());
    if !is_date_format(&date_format) {
        anyhow::bail!("unknown date format: {date_format}");
    }
    if let Some(template) = args.template.as_deref() {
        return Ok((template.to_string(), date_format));
    }
    if let Some(spec) = args.pattern.as_deref() {
        let preset = find_preset(spec).ok_or_else(|| anyhow::anyhow!("unknown pattern: {spec}"))?;
        if preset.id == "P12" {
            anyhow::bail!("P12 custom needs --template");
        }
        return Ok((preset.template.to_string(), date_format));
    }
    if let Some(name) = args.preset.as_deref() {
        let stored = store
            .get_preset(name)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let Some(preset) = stored else {
            anyhow::bail!("unknown preset: {name}");
        };
        return Ok((preset.template, preset.date_format));
    }
    anyhow::bail!("--save-preset needs --template, --pattern or --preset")
}

/// `rename --delete-preset NAME`.
fn rename_delete(store: &RenameStore, name: &str, format: OutputFormat) -> Result<()> {
    let deleted = store
        .delete_preset(name)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if !deleted {
        anyhow::bail!("unknown preset: {name}");
    }
    let line = format!("deleted preset:{name}");
    let json = serde_json::json!({"rename": {"status": "deleted", "preset": name}}).to_string();
    emit_report(format, "Label preset", &[line], &json);
    Ok(())
}

/// `rename --set-default RULE`.
fn rename_set_default(store: &RenameStore, rule: &str, format: OutputFormat) -> Result<()> {
    store
        .set_default(rule)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let current = store
        .get_default()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let line = format!("default rule: {current}");
    let json = serde_json::json!({"rename": {"status": "default", "default": current}}).to_string();
    emit_report(format, "Label default", &[line], &json);
    Ok(())
}

/// `rename --show-default`.
fn rename_show_default(store: &RenameStore, format: OutputFormat) -> Result<()> {
    let current = store
        .get_default()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let line = format!("default rule: {current}");
    let json = serde_json::json!({"rename": {"status": "default", "default": current}}).to_string();
    emit_report(format, "Label default", &[line], &json);
    Ok(())
}

/// One `rename` file report (text lines plus the fixed JSON shape).
struct RenameReport<'a> {
    current_name: &'a str,
    proposal: Option<&'a str>,
    pattern: &'a str,
    date_source: &'a str,
    status: &'a str,
    reason: Option<&'a str>,
    operation_id: Option<&'a str>,
    target: &'a Path,
    perception: Option<&'a PerceptionReport>,
    video: Option<&'a VideoReport>,
    directory: Option<&'a DirectoryReport>,
}

/// The `perception` object for the JSON report (images and videos).
///
/// The `text` key is an addition: reports without OCR text carry an empty
/// array, and every older key keeps its shape.
fn perception_json(report: &PerceptionReport) -> serde_json::Value {
    match report {
        PerceptionReport::Labels { labels, text } => serde_json::json!({
            "status": "labels",
            "labels": labels
                .iter()
                .map(|entry| serde_json::json!({
                    "label": entry.label,
                    "confidence": entry.confidence,
                }))
                .collect::<Vec<_>>(),
            "text": text,
        }),
        PerceptionReport::Unavailable(reason) => serde_json::json!({
            "status": "unavailable",
            "reason": reason,
        }),
    }
}

/// The `video` object for the JSON report (videos only).
///
/// Only keys the container actually reported are present; the frame count is
/// how many representative frames were classified. Every key is an addition:
/// no image or document report changes shape.
fn video_json(report: &VideoReport) -> serde_json::Value {
    let mut value = serde_json::json!({ "frames": report.frames });
    let info = &report.info;
    if let Some(duration) = info.duration_seconds {
        value["duration_seconds"] = serde_json::json!(duration);
    }
    if let Some(width) = info.width {
        value["width"] = serde_json::json!(width);
    }
    if let Some(height) = info.height {
        value["height"] = serde_json::json!(height);
    }
    if let Some(rate) = info.frame_rate {
        value["frame_rate"] = serde_json::json!(rate);
    }
    if let Some(recorded) = info.creation_date.as_deref() {
        value["creation_date"] = serde_json::json!(recorded);
    }
    value
}

/// The `directory` object for the JSON report (folders only).
///
/// Every key is an addition: no document, image or video report changes shape.
/// The child names are not repeated here (they are in the request, not in the
/// report); the user sees the counts and the file types.
fn directory_json(report: &DirectoryReport) -> serde_json::Value {
    let facts = &report.facts;
    serde_json::json!({
        "total_entries": facts.total_entries,
        "file_count": facts.file_count,
        "directory_count": facts.directory_count,
        "truncated": facts.truncated,
        "extensions": facts
            .extensions
            .iter()
            .map(|entry| serde_json::json!({
                "extension": entry.extension,
                "count": entry.count,
            }))
            .collect::<Vec<_>>(),
    })
}

/// Emit a `rename` file report (text lines plus the fixed JSON shape).
fn emit_rename_report(format: OutputFormat, report: &RenameReport) {
    let mut lines = vec![
        format!("target: {}", report.target.display()),
        format!("current: {}", report.current_name),
        format!("pattern: {}", report.pattern),
    ];
    if let Some(proposal) = report.proposal {
        lines.push(format!("proposal: {proposal}"));
    }
    if !report.date_source.is_empty() {
        lines.push(format!("date_source: {}", report.date_source));
    }
    if let Some(reason) = report.reason {
        lines.push(format!("reason: {reason}"));
    }
    if let Some(video) = report.video {
        lines.push(format!("video: {}", video.summary()));
    }
    if let Some(perception) = report.perception {
        lines.push(format!("perception: {}", perception.summary()));
    }
    if let Some(directory) = report.directory {
        lines.push(format!("directory: {}", directory.summary()));
    }
    if let Some(operation_id) = report.operation_id {
        lines.push(format!("operation_id: {operation_id}"));
    }
    lines.push(format!("status: {}", report.status));
    if report.status == "proposed" {
        lines.push("mode: dry-run (pass --execute to rename)".to_string());
    }
    let json = serde_json::json!({
        "rename": {
            "target": report.target.display().to_string(),
            "current_name": report.current_name,
            "proposal": report.proposal,
            "status": report.status,
            "reason": report.reason,
            "pattern": report.pattern,
            "date_source": report.date_source,
            "operation_id": report.operation_id,
            "perception": report.perception.map(perception_json),
            "video": report.video.map(video_json),
            "directory": report.directory.map(directory_json),
        }
    })
    .to_string();
    emit_report(format, "Label", &lines, &json);
}

/// `rename <file>`: dry-run proposal or `--execute` rename.
/// Reject rename targets that are neither documents, images, videos nor folders.
///
/// Unknown types fail fast here with the message that names what the command
/// accepts, so no extraction or model call is spent on them. Folders are
/// accepted by filesystem type (a folder called `notes.png` is a folder); the
/// folder-specific refusals (system trees, bundles, the Library tree, caches,
/// hidden folders, the working directory) are applied by the planner, which
/// compares canonical paths.
fn reject_foreign_rename_target(target: &Path) -> Result<()> {
    if target.is_dir()
        || kaseifu::context::image_metadata::is_image_file(target)
        || kaseifu::context::video::is_video_file(target)
    {
        return Ok(());
    }
    classify_document(target)
        .map(|_| ())
        .map_err(|error| anyhow::anyhow!("{error}"))
}

async fn rename_file(
    store: &RenameStore,
    target: &Path,
    args: &RenameCli,
    format: OutputFormat,
) -> Result<()> {
    // Classify the extension before touching the model: documents, images
    // and videos are renamed here; unknown types fail fast with the message
    // that names what the command accepts.
    reject_foreign_rename_target(target)?;
    let options = rename_options(args);
    let provider =
        FoundationModelsProvider::production().with_language(effective_rename_language());
    let history = OperationHistory::open(journal_path())?;
    let outcome = plan_rename(&provider, store, target, &options)
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    match outcome {
        PlanOutcome::Ready(plan) => rename_ready(
            &plan,
            &history,
            args.execute && !args.dry_run,
            format,
            target,
        ),
        PlanOutcome::Noop {
            current_name,
            rule_label,
        } => {
            emit_rename_report(
                format,
                &RenameReport {
                    current_name: &current_name,
                    proposal: Option::None,
                    pattern: &rule_label,
                    date_source: "",
                    status: "noop",
                    reason: Some("name is already current"),
                    operation_id: Option::None,
                    target,
                    perception: Option::None,
                    video: Option::None,
                    directory: Option::None,
                },
            );
            Ok(())
        }
        PlanOutcome::Held {
            current_name,
            rule_label,
            reason,
            facts,
        } => {
            emit_rename_report(
                format,
                &RenameReport {
                    current_name: &current_name,
                    proposal: Option::None,
                    pattern: &rule_label,
                    // The resolved date's provenance when the plan had already
                    // resolved it; `""` means the hold came first, never that
                    // resolution failed (issue #21).
                    date_source: facts.date_source.unwrap_or(""),
                    status: "held",
                    reason: Some(&reason),
                    operation_id: Option::None,
                    target,
                    perception: facts.perception.as_ref(),
                    video: Option::None,
                    directory: Option::None,
                },
            );
            Ok(())
        }
    }
}

/// Rename response language for this invocation: the configured tag, or
/// English when unset or unreadable (a corrupt TOML never breaks rename).
fn effective_rename_language() -> String {
    let file = load_user().unwrap_or_default();
    kaseifu::config::loader::effective_language(&file)
}

/// Report a ready plan: preview it, or execute and report the journal id.
/// The naming options one `rename` invocation carries.
fn rename_options(args: &RenameCli) -> RenameOptions {
    RenameOptions {
        pattern: args.pattern.clone(),
        template: args.template.clone(),
        preset: args.preset.clone(),
        prefix: args.prefix.clone(),
        suffix: args.suffix.clone(),
        project: args.project.clone(),
        seq: args.seq,
        date_format: args.date_format.clone(),
    }
}

/// `rename <folder> --recursive`: preview or apply a bounded batch.
///
/// Planning is sequential and bounded: at most
/// [`kaseifu::rename::batch::MAX_BATCH_TARGETS`] targets, one on-device
/// generation each (original spec section 11.2). A target the single-target
/// rules hold or refuse becomes a held item instead of failing the run (section
/// 12), and two items that would write one name are held together before
/// anything is applied.
async fn rename_batch(
    store: &RenameStore,
    root: &Path,
    args: &RenameCli,
    format: OutputFormat,
) -> Result<()> {
    if !root.is_dir() {
        anyhow::bail!("--recursive needs a folder: {}", root.display());
    }
    let provider =
        FoundationModelsProvider::production().with_language(effective_rename_language());
    let options = rename_options(args);
    let walk = kaseifu::rename::batch::walk(root)?;
    // An empty folder is an empty batch: nothing to plan means nothing to ask
    // the model for, so the model is only required when there is work.
    if !walk.targets.is_empty() {
        require_model(&provider)?;
    }
    let mut report = kaseifu::rename::batch::plan(&provider, store, &walk, root, &options).await;
    let execute = args.execute && !args.dry_run;
    // The confirmation question exists only on a terminal and never for machine
    // output: a run without one must not block, and one invocation must stay one
    // parseable JSON document (original spec section 8.5 with this tool's
    // non-TTY rule).
    let prompt =
        execute && !args.yes && format != OutputFormat::Json && std::io::stdin().is_terminal();
    if !execute {
        emit_batch_report(format, &report, BatchPhase::Preview);
        return Ok(());
    }
    if prompt {
        emit_batch_report(format, &report, BatchPhase::Awaiting);
    }
    if !confirmed_by_prompt(prompt)? {
        println!("aborted: nothing was renamed");
        return Ok(());
    }
    let history = OperationHistory::open(journal_path())?;
    kaseifu::rename::batch::apply(&mut report, &history);
    emit_batch_report(format, &report, BatchPhase::Result);
    Ok(())
}

/// Fail the whole run when the on-device model cannot start at all.
///
/// A batch is not a place for the same failure repeated per target: the
/// acceptance criteria ask for a safe exit (original spec section 15), so an
/// unavailable model is reported once, before any planning is spent.
fn require_model(provider: &FoundationModelsProvider) -> Result<()> {
    match provider.availability() {
        Ok(Availability::Available) => Ok(()),
        Ok(Availability::Unavailable { reason, detail }) => {
            let detail = detail.map(|text| format!(": {text}")).unwrap_or_default();
            anyhow::bail!(
                "the on-device model is not available ({reason}{detail}); nothing was renamed"
            )
        }
        Err(error) => {
            anyhow::bail!("the on-device model is not available ({error}); nothing was renamed")
        }
    }
}

/// Ask the confirmation question, when there is one to ask.
///
/// Answering `true` without reading anything is the behaviour for every run
/// without a terminal: `--execute` is already the explicit request, and a
/// pipeline must never wait for input.
fn confirmed_by_prompt(prompt: bool) -> Result<bool> {
    if !prompt {
        return Ok(true);
    }
    print!("Apply changes? [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Which part of a batch run a report describes.
///
/// The summary has to say the right thing at each step: a dry run is not an
/// execution waiting for its confirmation, and neither is the result of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchPhase {
    /// Nothing will be applied unless `--execute` is passed.
    Preview,
    /// `--execute` was passed and the answer to the question is pending.
    Awaiting,
    /// The ready proposals were applied (or refused) and the batch is over.
    Result,
}

/// Emit a batch report: one summary panel plus one line per item, or one JSON
/// document.
///
/// The item lines stay plain in every mode: a panel would wrap them, and the
/// list is the part the user reads (original spec section 8.5).
fn emit_batch_report(format: OutputFormat, report: &BatchReport, phase: BatchPhase) {
    if format == OutputFormat::Json {
        println!("{}", batch_json(report, phase));
        return;
    }
    let mode = resolve_mode(format);
    let lines = batch_summary_lines(report, phase);
    if mode.rich {
        print!(
            "{}",
            kaseifu::presentation::components::panel::frame("Label (batch)", &lines, mode.color)
        );
    } else {
        for line in &lines {
            println!("{line}");
        }
    }
    for line in batch_item_lines(report) {
        println!("{line}");
    }
}

/// The summary a batch prints above its item list.
fn batch_summary_lines(report: &BatchReport, phase: BatchPhase) -> Vec<String> {
    let mut lines = vec![
        format!("folder: {}", report.root.display()),
        format!("proposals: {}", report.proposals()),
        format!("conflicts: {}", report.conflicts()),
        format!("held: {}", report.held()),
        format!("noop: {}", report.noop()),
    ];
    if report.truncated {
        lines.push(format!(
            "bounded: the folder holds more than {} targets; only those were planned",
            kaseifu::rename::batch::MAX_BATCH_TARGETS
        ));
    }
    lines.push(format!("status: {}", batch_status(report, phase)));
    match phase {
        BatchPhase::Preview => lines.push("mode: dry-run (pass --execute to rename)".to_string()),
        BatchPhase::Awaiting => {
            lines.push("mode: execute (waiting for confirmation)".to_string());
        }
        BatchPhase::Result => {
            lines.push("order: applied children before parents (deepest first)".to_string());
            let recorded = report.recorded();
            if recorded > 0 {
                lines.push(format!("undo: kaseifu undo --last {recorded}"));
            }
            if recorded > 0
                && let Some(batch_id) = report.batch_id.as_deref()
            {
                lines.push(format!("batch: kaseifu undo --batch {batch_id}"));
            }
        }
    }
    lines
}

/// The word for what a batch report shows.
fn batch_status(report: &BatchReport, phase: BatchPhase) -> &'static str {
    if phase != BatchPhase::Result {
        return "proposed";
    }
    let ready = report.proposals();
    let recorded = report.recorded();
    if ready > 0 && recorded == ready {
        "applied"
    } else if recorded == 0 {
        "not applied"
    } else {
        "partially applied"
    }
}

/// One numbered line per item, in the order the batch planned them.
fn batch_item_lines(report: &BatchReport) -> Vec<String> {
    report
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| format!("{}. {}", index + 1, batch_item_line(item)))
        .collect()
}

/// What one item line says.
fn batch_item_line(item: &BatchItem) -> String {
    let mut line = match item.plan() {
        Some(plan) => format!("{} -> {}", item.current_name, plan.proposal),
        None => item.current_name.clone(),
    };
    if let Some(note) = batch_item_note(item) {
        line.push_str("  [");
        line.push_str(&note);
        line.push(']');
    }
    line
}

/// The bracketed note of one item (why it is held, or what applying did).
fn batch_item_note(item: &BatchItem) -> Option<String> {
    if let Some(applied) = &item.applied {
        return Some(match applied {
            Applied::Executed(id) => format!("renamed {id}"),
            Applied::Failed(reason) => format!("failed: {reason}"),
        });
    }
    match &item.outcome {
        BatchOutcome::Propose(_) => None,
        BatchOutcome::Conflict { reason } => Some(format!("conflict: {reason}")),
        BatchOutcome::Held { reason } => Some(format!("held: {reason}")),
        BatchOutcome::Noop => Some("noop: name is already current".to_string()),
    }
}

/// The batch JSON document.
///
/// A batch is its own shape, so nothing the single-target form already answers
/// loses a key; the item objects reuse the single-target key names.
fn batch_json(report: &BatchReport, phase: BatchPhase) -> serde_json::Value {
    serde_json::json!({
        "rename": {
            "status": batch_status(report, phase),
            "target": report.root.display().to_string(),
            "proposals": report.proposals(),
            "conflicts": report.conflicts(),
            "held": report.held(),
            "noop": report.noop(),
            "truncated": report.truncated,
            "applied": report.recorded(),
            "undo_last": report.recorded(),
            "undo_batch": report.batch_id,
            "items": report.items.iter().map(batch_item_json).collect::<Vec<_>>(),
        }
    })
}

/// One batch item in the JSON report.
fn batch_item_json(item: &BatchItem) -> serde_json::Value {
    serde_json::json!({
        "target": item.target.display().to_string(),
        "current_name": item.current_name,
        "proposal": item.plan().map(|plan| plan.proposal.clone()),
        "pattern": item.plan().map(|plan| plan.rule_label.clone()),
        "date_source": item.plan().map(|plan| plan.date_source),
        "status": batch_item_status(item),
        "reason": batch_item_note(item).filter(|_| item.plan().is_none()),
        "operation_id": match &item.applied {
            Some(Applied::Executed(id)) => Some(id.clone()),
            _ => Option::None,
        },
    })
}

/// The word for one item's state.
fn batch_item_status(item: &BatchItem) -> &'static str {
    match &item.applied {
        Some(Applied::Executed(_)) => "executed",
        Some(Applied::Failed(_)) => "failed",
        None => match &item.outcome {
            BatchOutcome::Propose(_) => "proposed",
            BatchOutcome::Conflict { .. } => "conflict",
            BatchOutcome::Held { .. } => "held",
            BatchOutcome::Noop => "noop",
        },
    }
}

fn rename_ready(
    plan: &kaseifu::rename::service::RenamePlan,
    history: &OperationHistory,
    execute: bool,
    format: OutputFormat,
    target: &Path,
) -> Result<()> {
    if !execute {
        emit_rename_report(
            format,
            &RenameReport {
                current_name: &plan.current_name,
                proposal: Some(&plan.proposal),
                pattern: &plan.rule_label,
                date_source: plan.date_source,
                status: "proposed",
                reason: Option::None,
                operation_id: Option::None,
                target,
                perception: plan.perception.as_ref(),
                video: plan.video.as_ref(),
                directory: plan.directory.as_ref(),
            },
        );
        return Ok(());
    }
    let operation_id = kaseifu::rename::service::execute_plan(plan, history)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    emit_rename_report(
        format,
        &RenameReport {
            current_name: &plan.current_name,
            proposal: Some(&plan.proposal),
            pattern: &plan.rule_label,
            date_source: plan.date_source,
            status: "executed",
            reason: Option::None,
            operation_id: Some(&operation_id),
            target,
            perception: plan.perception.as_ref(),
            video: plan.video.as_ref(),
            directory: plan.directory.as_ref(),
        },
    );
    Ok(())
}

/// Pending-row warning lines, without touching the rows.
///
/// A pending row means a mutation was recorded but its result was never
/// written: the process was interrupted, or another process is performing the
/// operation right now. Neither case is auto-recoverable from the journal
/// alone, so this only makes the situation visible and leaves the decision
/// to the user. Building the lines separately lets `--format json` move them
/// to stderr while stdout stays one parseable document.
fn pending_warning_lines(history: &OperationHistory) -> Vec<String> {
    let Ok(entries) = history.pending_entries() else {
        return Vec::new();
    };
    if entries.is_empty() {
        return Vec::new();
    }
    let moves = entries
        .iter()
        .filter(|entry| entry.operation == "move")
        .count();
    let undos = entries
        .iter()
        .filter(|entry| entry.operation == "undo")
        .count();
    let noun = if entries.len() == 1 { "row" } else { "rows" };
    vec![
        format!(
            "warning: {} pending journal {} ({} move, {} undo); interrupted moves may already be at the destination",
            entries.len(),
            noun,
            moves,
            undos
        ),
        "  (not recovered automatically; run `kaseifu doctor` to inspect)".to_string(),
    ]
}

/// One undo step, without printing: the caller decides text vs JSON.
///
/// The text rendering of each variant is byte-identical to the historical
/// `apply_single_undo` lines.
enum UndoStep {
    Restored {
        to: String,
        undone_move_id: String,
        operation_id: String,
        /// Directories kaseifu created and this undo removed (issue #25).
        removed: Vec<String>,
    },
    NothingLeft,
    Failed {
        error: String,
    },
}

/// Run one undo step; the `NothingLeft` and `Failed` variants stop the loop.
fn undo_step(history: &OperationHistory) -> UndoStep {
    to_step(undo::undo_last_move(history))
}

/// One batch row as a step (shares the text/JSON rendering with `undo_step`).
fn entry_step(
    history: &OperationHistory,
    entry: &kaseifu::storage::history::HistoryEntry,
) -> UndoStep {
    to_step(undo::undo_entry(history, entry))
}

/// Shared rendering of one undo outcome (text lines stay byte-identical).
fn to_step(result: Result<undo::UndoOutcome, undo::UndoError>) -> UndoStep {
    match result {
        Ok(outcome) => UndoStep::Restored {
            to: outcome.restored_to.display().to_string(),
            undone_move_id: outcome.undone_move_id,
            operation_id: outcome.operation_id,
            removed: outcome
                .removed_directories
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
        },
        Err(undo::UndoError::NothingToUndo) => UndoStep::NothingLeft,
        Err(error) => UndoStep::Failed {
            error: error.to_string(),
        },
    }
}

/// `discover`: similar-file search plus scored directory aggregation.
fn handle_discover(
    file: &Path,
    all: bool,
    verbose: bool,
    roots: &[PathBuf],
    format: OutputFormat,
) -> Result<()> {
    let mode = resolve_mode(format);
    let ctx = context::builder::build(file)?;
    let target_name = ctx.target.filename.clone();
    let normalized = normalize::normalize_with_options(ctx, &inspect_image_options())?;
    // The diagnostic view shows the same candidate set the pipeline uses,
    // standard-folder prior included (issue #18).
    let candidates = discovery::discover_with_priors_and_search(normalized, scoped_search(roots))?;

    if mode.rich {
        discover_view::print_rich(&target_name, &candidates, all, verbose, mode.color);
    } else {
        println!("{}", serde_json::to_string_pretty(&candidates)?);
    }
    Ok(())
}

/// `classify`: full pipeline without any move (execution is a later phase).
///
/// `--keywords` (v112) ride the same boundary decorator as `organize`; the
/// decision object gains the additive `keywords` key when the flag is given.
#[allow(clippy::too_many_arguments)]
async fn handle_classify(
    file: &Path,
    all: bool,
    verbose: bool,
    explain: bool,
    keywords: &[String],
    roots: &[PathBuf],
    format: OutputFormat,
    overrides: &CliOverrides,
) -> Result<()> {
    require_regular_file(file, "classify")?;
    let resolved = resolve_for_jev_command(overrides)?;
    validate_endpoint_value(&resolved.jev.endpoint)?;
    let real = RealJevIntegration::from_resolved_full(&resolved);
    let observer = ObservingJevIntegration {
        inner: &real,
        verbose,
    };
    // Decorator outside the observer: the verbose view then prints the
    // keywords too, exactly as Jev will receive them.
    let jev = KeywordJevIntegration::new(&observer, keywords);

    let mut report = pipeline::classify_report_with_search_and_options(
        file,
        &jev,
        scoped_search(roots),
        &kaseifu::context::image_metadata::MetadataOptions::from_resolved(&resolved.metadata),
    )
    .await?;
    report.keywords = jev.delivery();
    // Rust Policy verdict: Jev's `move_to` selection is never shown
    // as a move permission; AutoMove/Review/Leave comes from here.
    let policy =
        kaseifu::policy::decision::evaluate_with(&report.decision, policy_thresholds(&resolved));
    let mode = resolve_mode(format);
    if mode.rich {
        classify_view::print_rich(
            &report,
            &policy,
            all,
            verbose,
            mode.color,
            policy_thresholds(&resolved),
            explain,
        );
    } else {
        // Additive only: the decision object keeps every existing key and
        // gains `keywords` when --keywords was given (v112) and, with
        // --explain, the explanation (ZC-5).
        let mut value = serde_json::to_value(&report.decision)?;
        if let Some(object) = value.as_object_mut() {
            if !report.keywords.is_empty() {
                object.insert("keywords".to_string(), report.keywords.to_json());
            }
            if explain {
                object.insert(
                    "explanation".to_string(),
                    classify_view::decision_explanation(
                        &report,
                        &policy,
                        policy_thresholds(&resolved),
                    )
                    .to_json(),
                );
            }
        }
        println!("{}", serde_json::to_string_pretty(&value)?);
    }
    Ok(())
}

/// Minimal decision observability for the `classify` entry point: notes the
/// `DecisionContext` handed to Jev and the raw response, then delegates.
/// Contains no business logic. Diagnostics go to stderr and only with
/// `--verbose`, so Rich/JSON on stdout is never polluted.
struct ObservingJevIntegration<'a> {
    inner: &'a dyn JevIntegration,
    verbose: bool,
}

impl JevIntegration for ObservingJevIntegration<'_> {
    fn decide(
        &self,
        context: &DecisionContext,
    ) -> Pin<Box<dyn Future<Output = Result<JevResponse, JevError>> + Send + '_>> {
        if self.verbose {
            eprintln!("== Target ==");
            eprintln!("  filename:  {}", context.target().filename);
            eprintln!("  extension: {:?}", context.target().extension);
            eprintln!("  file_type: {:?}", context.target().file_type);
            // Privacy: coordinates never reach stderr; only a masked summary.
            if let Some(meta) = context.image_metadata() {
                let capture = if meta.has_capture_time() {
                    "available"
                } else {
                    "not available"
                };
                eprintln!("  capture:   {capture}");
                eprintln!(
                    "  location:  {}",
                    kaseifu::context::image_metadata::masked_location(meta)
                );
            }

            eprintln!("== Semantic signals ==");
            for signal in context.semantic_signals() {
                eprintln!("  {signal}");
            }

            // v112: user input stays visible next to the derived signals it
            // was sent with (the decorator attached it before this view ran).
            if !context.user_keywords().is_empty() {
                eprintln!("== User keywords ==");
                for keyword in context.user_keywords() {
                    eprintln!("  {keyword}");
                }
            }

            eprintln!("== Candidates sent to Jev ==");
            for candidate in context.candidates() {
                // A prior (issue #18) has no evidence rows to count; printing
                // `0 related files` for it would repeat the misreading issue
                // #24 is about, in the one view built for explaining a
                // decision.
                let basis = match candidate.origin {
                    CandidateOrigin::Prior => "standard folder for the file's type".to_string(),
                    CandidateOrigin::Spotlight => {
                        format!("{} related files", candidate.evidence_count)
                    }
                };
                eprintln!("  {}: {} ({basis})", candidate.id, candidate.path);
            }
        }

        let inner = self.inner;
        let context = context.clone();

        Box::pin(async move {
            let response = inner.decide(&context).await;

            match &response {
                Ok(response) => {
                    if self.verbose {
                        eprintln!("== Jev response ==");
                        eprintln!("  selection:     {:?}", response.destination_id);
                        eprintln!("  probabilities: {:?}", response.probabilities);
                    }
                }
                Err(error) => eprintln!("== Jev error ==\n  {error}"),
            }

            response
        })
    }
}

/// CLI overrides carried by the global flags (never secrets).
fn cli_overrides(cli: &Cli) -> CliOverrides {
    CliOverrides {
        endpoint: cli.jev_endpoint.clone(),
        model: cli.jev_model.clone(),
    }
}

/// Resolve settings for this invocation.
///
/// Priority: CLI overrides > environment (including the project-local `.env`
/// for developers) > user TOML plus Keychain > application defaults.
/// The API key source itself is selected by `KASEIFU_KEY_SOURCE`
/// (`auto`/`env`/`keychain`; debug builds default to `env`, releases to
/// `auto`). Credentials are never printed and never stored anywhere else.
fn resolve_for(overrides: &CliOverrides) -> Result<ResolvedConfig> {
    let store = KeychainStore::production();
    resolve(overrides, &store)
}

/// Resolve settings for a Jev-calling command, acquiring a missing key
/// interactively when a terminal is available (ZC-1).
///
/// With a TTY the key is read through the existing masked prompt and stored
/// where the selected `KASEIFU_KEY_SOURCE` mode keeps keys (the macOS Keychain
/// for `auto`/`keychain`, the project-local `.env` for `env`), then resolved
/// again from that location so the process never uses a second, unverified
/// copy. Without a TTY the command fails before doing any work (non-zero exit)
/// and names the commands that need no key (`inspect`, `doctor`) plus `setup`.
/// An empty entry, or an interrupted read, stores nothing.
fn resolve_for_jev_command(overrides: &CliOverrides) -> Result<ResolvedConfig> {
    let resolved = resolve_for(overrides)?;
    if resolved.jev.api_key.is_some() {
        return Ok(resolved);
    }
    if !std::io::stdin().is_terminal() {
        anyhow::bail!("{}", acquire::non_tty_guidance(resolved.key_source.mode));
    }
    let target = acquire::prompt_and_store_key(
        resolved.key_source.mode,
        &keychain_store(),
        Path::new(acquire::DOTENV_FILE),
        &|| prompt::prompt_secret("Jev API key"),
    )?;
    let refreshed = resolve_for(overrides)?;
    if refreshed.jev.api_key.is_none() {
        // Rare: the write succeeded but resolution still finds nothing (an
        // empty JEV_API_KEY in the environment or .env masks a stored key, or
        // the Keychain denied the read-back). Say what to check next instead
        // of leaving a half-explained failure.
        anyhow::bail!(
            "the API key was saved to {} but did not resolve; check the source with kaseifu doctor \
             (an empty JEV_API_KEY in the environment or .env can mask a stored key)",
            target.label()
        );
    }
    // stderr keeps stdout (including `--format json`) free of extra lines.
    eprintln!("API key saved to {}", target.label());
    Ok(refreshed)
}

/// Policy thresholds from resolved configuration (user TOML may tune them).
fn policy_thresholds(resolved: &ResolvedConfig) -> kaseifu::policy::decision::Thresholds {
    kaseifu::policy::decision::Thresholds {
        auto_move_confidence: resolved.auto_move_confidence,
        auto_move_margin: resolved.auto_move_margin,
        review_confidence: resolved.review_confidence,
    }
}

// ---------------------------------------------------------------------------
// Setup / auth / config / doctor (v3.3 user-facing configuration)
// ---------------------------------------------------------------------------

/// Emit a command report: JSON for `--format json`, an ASCII panel for Rich,
/// plain `label: value` lines otherwise. Secrets must never be in `lines`.
fn emit_report(format: OutputFormat, title: &str, lines: &[String], json: &str) {
    if format == OutputFormat::Json {
        println!("{json}");
        return;
    }
    let mode = resolve_mode(format);
    if mode.rich {
        print!(
            "{}",
            kaseifu::presentation::components::panel::frame(title, lines, mode.color)
        );
    } else {
        for line in lines {
            println!("{line}");
        }
    }
}

/// Status word for a boolean check (ASCII only).
fn check_word(ok: bool) -> &'static str {
    if ok { "ok" } else { "FAIL" }
}

// --- setup ---------------------------------------------------------------

/// Answers collected by the setup wizard (the key is only a new value).
struct SetupInputs {
    endpoint: String,
    model: String,
    api_key: Option<String>,
}

/// `setup`: interactive first-time configuration.
///
/// `env` mode (the debug default) never touches the Keychain: the key step is
/// replaced by guidance and the TOML settings are still saved.
async fn handle_setup(
    overrides: &CliOverrides,
    check_connection: bool,
    format: OutputFormat,
) -> Result<()> {
    let store = KeychainStore::production();
    let file = load_user().unwrap_or_default();
    let current = resolve_with_env(overrides, &file, &store)?;
    // The Keychain is not even read when the mode forbids it.
    let keychain_has_key = current.key_source.mode.keychain_allowed() && store.get().is_ok();

    emit_setup_intro(&current, keychain_has_key, format);
    let inputs = prompt_setup_inputs(&current, keychain_has_key)?;
    apply_setup_inputs(&inputs, &store)?;

    let verified = resolve_for(overrides)?;
    let report = kaseifu::doctor::diagnose(&verified, check_connection).await;
    emit_setup_summary(&verified, &report, format);
    Ok(())
}

fn emit_setup_intro(current: &ResolvedConfig, keychain_has_key: bool, format: OutputFormat) {
    let key_state = if current.api_key_from_env {
        "provided via environment or .env"
    } else if keychain_has_key {
        "stored"
    } else {
        "not configured"
    };
    let mut lines = vec![
        "Welcome to kaseifu".to_string(),
        format!("Jev API endpoint: {}", current.jev.endpoint),
        format!("Model: {}", current.jev.model),
        format!("API key: {key_state}"),
        format!("Key source: {}", current.key_source.label()),
    ];
    if !current.key_source.mode.keychain_allowed() {
        lines.extend(env_mode_keychain_lines());
    }
    emit_report(
        format,
        "KASEIFU / SETUP",
        &lines,
        &setup_json(current, keychain_has_key),
    );
}

fn setup_json(current: &ResolvedConfig, keychain_has_key: bool) -> String {
    let configured = current.jev.api_key.is_some();
    serde_json::json!({
        "endpoint": current.jev.endpoint,
        "model": current.jev.model,
        "api_key_configured": configured,
        "api_key_in_keychain": keychain_has_key,
        "api_key_source": current.api_key_origin.label(),
        "key_source_mode": current.key_source.mode.label(),
        "key_source_default": !current.key_source.explicit,
    })
    .to_string()
}

fn prompt_setup_inputs(current: &ResolvedConfig, keychain_has_key: bool) -> Result<SetupInputs> {
    let endpoint = prompt_endpoint(&current.jev.endpoint)?;
    let model = prompt_model(&current.jev.model)?;
    // env mode: no key prompt and no Keychain write (guidance is in the intro).
    let api_key = if current.key_source.mode.keychain_allowed() {
        prompt_setup_key(keychain_has_key)?
    } else {
        None
    };
    Ok(SetupInputs {
        endpoint,
        model,
        api_key,
    })
}

fn prompt_endpoint(current: &str) -> Result<String> {
    let input = prompt::prompt_line("Jev API endpoint", Some(current))?;
    let endpoint = or_current(input, current);
    validate_endpoint_value(&endpoint)?;
    Ok(endpoint)
}

fn prompt_model(current: &str) -> Result<String> {
    let input = prompt::prompt_line("Model", Some(current))?;
    let model = or_current(input, current);
    if model.trim().is_empty() {
        anyhow::bail!("invalid model (must not be empty)");
    }
    Ok(model)
}

fn or_current(input: String, current: &str) -> String {
    if input.trim().is_empty() {
        current.to_string()
    } else {
        input
    }
}

fn prompt_setup_key(keychain_has_key: bool) -> Result<Option<String>> {
    if keychain_has_key && !prompt::confirm("Replace the stored API key?", false)? {
        return Ok(None);
    }
    let secret = prompt::prompt_secret("Jev API key")?;
    if secret.trim().is_empty() {
        anyhow::bail!("API key must not be empty");
    }
    Ok(Some(secret))
}

fn apply_setup_inputs(inputs: &SetupInputs, store: &dyn SecretStore) -> Result<()> {
    let mut file = load_user().unwrap_or_default();
    file.jev.endpoint = Some(inputs.endpoint.clone());
    file.jev.model = Some(inputs.model.clone());
    save_to(&kaseifu::config::user_config_path(), &file)?;
    if let Some(secret) = &inputs.api_key {
        store
            .set(secret)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    }
    Ok(())
}

fn emit_setup_summary(
    verified: &ResolvedConfig,
    report: &kaseifu::doctor::DoctorReport,
    format: OutputFormat,
) {
    let key_state = status_word(verified.jev.api_key.is_some());
    let mut lines = vec![
        setup_key_summary_line(verified),
        format!("{} Configuration saved", check_word(true)),
        format!("Endpoint: {}", verified.jev.endpoint),
        format!("Model: {}", verified.jev.model),
        format!("API key: {key_state}"),
        format!("Setup {}", setup_verdict(report)),
    ];
    lines.push(format!(
        "Jev connectivity: {}",
        connectivity_word(&report.connectivity)
    ));
    let json = serde_json::json!({
        "endpoint": verified.jev.endpoint,
        "model": verified.jev.model,
        "api_key_configured": verified.jev.api_key.is_some(),
        "connectivity": connectivity_word(&report.connectivity),
    })
    .to_string();
    emit_report(format, "KASEIFU / SETUP", &lines, &json);
}

fn setup_key_summary_line(verified: &ResolvedConfig) -> String {
    if verified.key_source.mode.keychain_allowed() {
        format!("{} API key saved to macOS Keychain", check_word(true))
    } else {
        format!(
            "{} API key stays in env/.env (KASEIFU_KEY_SOURCE=env; the Keychain was not written)",
            check_word(true)
        )
    }
}

/// Guidance shown when `env` mode forbids the Keychain (development/tests).
fn env_mode_keychain_lines() -> Vec<String> {
    vec![
        "env mode (KASEIFU_KEY_SOURCE=env): the macOS Keychain is not used".to_string(),
        "Development and tests use JEV_API_KEY in `.env` or the environment.".to_string(),
        "Run the release-build kaseifu (or KASEIFU_KEY_SOURCE=auto) to register the key in the Keychain."
            .to_string(),
    ]
}

fn setup_verdict(report: &kaseifu::doctor::DoctorReport) -> &'static str {
    if report.checks.iter().all(|check| check.ok) {
        "complete"
    } else {
        "complete with warnings (run doctor)"
    }
}

fn status_word(configured: bool) -> &'static str {
    if configured {
        "Configured"
    } else {
        "Not configured"
    }
}

fn connectivity_word(connectivity: &kaseifu::doctor::Connectivity) -> String {
    match connectivity {
        kaseifu::doctor::Connectivity::NotTested => "Not tested".to_string(),
        kaseifu::doctor::Connectivity::Reachable => "Reachable".to_string(),
        kaseifu::doctor::Connectivity::Unreachable(detail) => format!("Unreachable ({detail})"),
    }
}

// --- auth ----------------------------------------------------------------

/// `auth`: dispatch to the Keychain subcommands.
fn handle_auth(action: AuthCommands, format: OutputFormat) -> Result<()> {
    match action {
        AuthCommands::SetKey => handle_auth_set_key(format),
        AuthCommands::Status => handle_auth_status(format),
        AuthCommands::RemoveKey { yes } => handle_auth_remove_key(yes, format),
    }
}

fn keychain_store() -> KeychainStore {
    KeychainStore::production()
}

fn handle_auth_set_key(format: OutputFormat) -> Result<()> {
    // Gate first: in env mode not a single Keychain call may happen.
    let setting = key_source_setting()?;
    if !setting.mode.keychain_allowed() {
        let json = serde_json::json!({
            "stored": false,
            "reason": "env-mode",
            "key_source_mode": setting.mode.label(),
        })
        .to_string();
        emit_report(format, "KASEIFU / AUTH", &env_mode_keychain_lines(), &json);
        return Ok(());
    }
    let store = keychain_store();
    if store.get().is_ok() && !prompt::confirm("Replace the stored API key?", false)? {
        let lines = vec!["API key unchanged".to_string()];
        emit_report(
            format,
            "KASEIFU / AUTH",
            &lines,
            r#"{"stored":false,"unchanged":true}"#,
        );
        return Ok(());
    }
    let secret = prompt::prompt_secret("Jev API key")?;
    if secret.trim().is_empty() {
        anyhow::bail!("API key must not be empty");
    }
    store
        .set(&secret)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let lines = vec!["API key saved to macOS Keychain".to_string()];
    emit_report(format, "KASEIFU / AUTH", &lines, r#"{"stored":true}"#);
    Ok(())
}

fn handle_auth_status(format: OutputFormat) -> Result<()> {
    let store = keychain_store();
    let file = load_user().unwrap_or_default();
    let cli = CliOverrides::default();
    let resolved = kaseifu::config::resolve_with_env(&cli, &file, &store)?;
    let lines = vec![
        "Jev Authentication".to_string(),
        "Provider: Jev".to_string(),
        format!("API Key: {}", key_state(&resolved)),
        format!("Source: {}", key_source_line(&resolved)),
        format!("KASEIFU_KEY_SOURCE: {}", resolved.key_source.label()),
        format!("Endpoint: {}", resolved.jev.endpoint),
    ];
    let json = serde_json::json!({
        "provider": "jev",
        "api_key_configured": resolved.jev.api_key.is_some(),
        "storage": key_storage(&resolved),
        "api_key_source": resolved.api_key_origin.label(),
        "key_source_mode": resolved.key_source.mode.label(),
        "key_source_default": !resolved.key_source.explicit,
        "endpoint": resolved.jev.endpoint,
    })
    .to_string();
    emit_report(format, "KASEIFU / AUTH", &lines, &json);
    Ok(())
}

/// Key presence for display (never the key itself).
///
/// The origin comes from resolution, so no display path ever re-reads the
/// Keychain (this is what keeps `env` mode free of Keychain calls).
fn key_state(resolved: &ResolvedConfig) -> &'static str {
    if resolved.jev.api_key.is_some() {
        "Configured"
    } else if matches!(resolved.api_key_origin, ApiKeyOrigin::Unavailable(_)) {
        "Unknown"
    } else {
        "Not configured"
    }
}

/// JSON `storage` value (kept compatible with earlier releases).
fn key_storage(resolved: &ResolvedConfig) -> String {
    match &resolved.api_key_origin {
        ApiKeyOrigin::Environment | ApiKeyOrigin::Dotenv => "Environment".to_string(),
        ApiKeyOrigin::Keychain => "macOS Keychain".to_string(),
        ApiKeyOrigin::Missing => "-".to_string(),
        ApiKeyOrigin::Unavailable(message) => message.clone(),
    }
}

/// `Source:` line: the origin that resolved the key (`env` / `.env` / ...).
fn key_source_line(resolved: &ResolvedConfig) -> String {
    match &resolved.api_key_origin {
        ApiKeyOrigin::Unavailable(message) => format!("unavailable ({message})"),
        origin => origin.label().to_string(),
    }
}

fn handle_auth_remove_key(yes: bool, format: OutputFormat) -> Result<()> {
    // Gate first: in env mode not a single Keychain call may happen.
    let setting = key_source_setting()?;
    if !setting.mode.keychain_allowed() {
        let lines = vec![
            "env mode (KASEIFU_KEY_SOURCE=env): the macOS Keychain is not touched".to_string(),
            "Nothing was removed. Run the release-build kaseifu (or KASEIFU_KEY_SOURCE=auto) to manage the Keychain entry."
                .to_string(),
        ];
        let json = serde_json::json!({
            "removed": false,
            "reason": "env-mode",
            "key_source_mode": setting.mode.label(),
        })
        .to_string();
        emit_report(format, "KASEIFU / AUTH", &lines, &json);
        return Ok(());
    }
    let store = keychain_store();
    if matches!(store.get(), Err(AuthError::NotFound)) {
        let lines = vec!["No API key is stored".to_string()];
        emit_report(
            format,
            "KASEIFU / AUTH",
            &lines,
            r#"{"removed":false,"reason":"not-found"}"#,
        );
        return Ok(());
    }
    if !yes && !prompt::confirm("Delete the stored API key?", false)? {
        let lines = vec!["API key unchanged".to_string()];
        emit_report(
            format,
            "KASEIFU / AUTH",
            &lines,
            r#"{"removed":false,"reason":"cancelled"}"#,
        );
        return Ok(());
    }
    match store.delete() {
        Ok(()) => {
            let lines = vec!["API key deleted from macOS Keychain".to_string()];
            emit_report(format, "KASEIFU / AUTH", &lines, r#"{"removed":true}"#);
        }
        Err(AuthError::NotFound) => {
            let lines = vec!["No API key is stored".to_string()];
            emit_report(
                format,
                "KASEIFU / AUTH",
                &lines,
                r#"{"removed":false,"reason":"not-found"}"#,
            );
        }
        Err(error) => return Err(anyhow::anyhow!(error.to_string())),
    }
    Ok(())
}

// --- config --------------------------------------------------------------

/// `config`: dispatch to the TOML subcommands.
fn handle_config(action: ConfigCommands, format: OutputFormat) -> Result<()> {
    match action {
        ConfigCommands::Show => handle_config_show(format),
        ConfigCommands::Set { key, value } => handle_config_set(&key, &value, format),
    }
}

fn handle_config_show(format: OutputFormat) -> Result<()> {
    let store = keychain_store();
    let file = load_user().unwrap_or_default();
    let cli = CliOverrides::default();
    let resolved = kaseifu::config::resolve_with_env(&cli, &file, &store)?;
    let state = key_state(&resolved);
    let lines = vec![
        "[jev]".to_string(),
        format!("endpoint = {}", resolved.jev.endpoint),
        format!("model = {}", resolved.jev.model),
        "[classifier.thresholds]".to_string(),
        format!("auto_move_confidence = {}", resolved.auto_move_confidence),
        format!("auto_move_margin = {}", resolved.auto_move_margin),
        format!("review_confidence = {}", resolved.review_confidence),
        "[operations]".to_string(),
        format!(
            "dry_run = {} (inactive; moves are controlled by --execute)",
            resolved.dry_run
        ),
        format!(
            "enable_undo = {} (inactive; every executed move is journaled)",
            resolved.enable_undo
        ),
        "[metadata.image]".to_string(),
        format!("enabled = {}", resolved.metadata.image_enabled),
        format!("spotlight = {}", resolved.metadata.spotlight),
        format!("exif_fallback = {}", resolved.metadata.exif_fallback),
        "[metadata.privacy]".to_string(),
        format!(
            "send_capture_time_to_jev = {}",
            resolved.metadata.send_capture_time_to_jev
        ),
        format!("send_gps_to_jev = {}", resolved.metadata.send_gps_to_jev),
        format!("language = {}", resolved.language),
        "[discovery]".to_string(),
        format!(
            "roots = {}",
            discovery_roots_line(&resolved.discovery_roots)
        ),
        format!("API key: {state}"),
    ];
    let json = serde_json::json!({
        "jev": {"endpoint": resolved.jev.endpoint, "model": resolved.jev.model},
        "classifier": {"thresholds": {
            "auto_move_confidence": resolved.auto_move_confidence,
            "auto_move_margin": resolved.auto_move_margin,
            "review_confidence": resolved.review_confidence,
        }},
        "operations": {"dry_run": resolved.dry_run, "enable_undo": resolved.enable_undo},
        "inactive_settings": [
            "operations.dry_run",
            "operations.enable_undo",
        ],
        "language": resolved.language,
        "discovery": {"roots": resolved.discovery_roots},
        "metadata": {
            "image": {
                "enabled": resolved.metadata.image_enabled,
                "spotlight": resolved.metadata.spotlight,
                "exif_fallback": resolved.metadata.exif_fallback,
            },
            "privacy": {
                "send_capture_time_to_jev": resolved.metadata.send_capture_time_to_jev,
                "send_gps_to_jev": resolved.metadata.send_gps_to_jev,
            },
            "weather": {"enabled": resolved.metadata.weather_enabled},
        },
        "api_key_configured": resolved.jev.api_key.is_some(),
    })
    .to_string();
    emit_report(format, "KASEIFU / CONFIG", &lines, &json);
    Ok(())
}

/// The `[discovery] roots` value as one line: the directories, or the default.
///
/// An empty list is not "broken": it is the home directory, which is what every
/// run did before the key existed (issue #23).
fn discovery_roots_line(roots: &[PathBuf]) -> String {
    if roots.is_empty() {
        return "(none configured; Discovery searches the home directory)".to_string();
    }
    roots
        .iter()
        .map(|root| root.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn handle_config_set(key: &str, value: &str, format: OutputFormat) -> Result<()> {
    let mut file = load_user().unwrap_or_default();
    apply_setting(&mut file, key, value)?;
    save_to(&kaseifu::config::user_config_path(), &file)?;
    let lines = vec![format!("Updated {key}")];
    let json = serde_json::json!({"updated": key}).to_string();
    emit_report(format, "KASEIFU / CONFIG", &lines, &json);
    Ok(())
}

// --- doctor --------------------------------------------------------------

/// `doctor`: local diagnostics plus optional connectivity probing.
async fn handle_doctor(
    overrides: &CliOverrides,
    check_connection: bool,
    format: OutputFormat,
) -> Result<()> {
    let store = keychain_store();
    let file = load_user().unwrap_or_default();
    let resolved = resolve_with_env(overrides, &file, &store)?;
    let report = kaseifu::doctor::diagnose(&resolved, check_connection).await;
    emit_doctor_report(&report, format);
    Ok(())
}

/// `doctor` report: one page answering "can I use kaseifu right now?".
///
/// The verdict comes first, each FAIL row carries the next action (ZC-4), and
/// the JSON adds `ready` / `failing` / `checks[].next` without touching the
/// existing keys.
fn emit_doctor_report(report: &kaseifu::doctor::DoctorReport, format: OutputFormat) {
    let failing: Vec<&str> = report
        .checks
        .iter()
        .filter(|check| !check.ok)
        .map(|check| check.name)
        .collect();
    let ready = failing.is_empty();
    let mut lines: Vec<String> = vec![doctor_verdict_line(&failing)];
    lines.extend(report.checks.iter().map(check_line));
    lines.push(format!(
        "Jev connectivity: {}",
        connectivity_word(&report.connectivity)
    ));
    let json = serde_json::json!({
        "ready": ready,
        "failing": failing,
        "checks": report.checks.iter().map(|check| serde_json::json!({
            "name": check.name,
            "ok": check.ok,
            "detail": check.detail,
            "next": check.next,
        })).collect::<Vec<_>>(),
        "connectivity": connectivity_word(&report.connectivity),
        "endpoint": report.endpoint,
    })
    .to_string();
    emit_report(format, "KASEIFU / DOCTOR", &lines, &json);
}

/// First line of the report: whether every check passed.
fn doctor_verdict_line(failing: &[&str]) -> String {
    if failing.is_empty() {
        "Ready: yes".to_string()
    } else {
        format!(
            "Ready: no ({} check(s) failed: {})",
            failing.len(),
            failing.join(", ")
        )
    }
}

/// One check row; a FAIL row always carries its next action.
fn check_line(check: &kaseifu::doctor::CheckResult) -> String {
    match (&check.next, check.ok) {
        (Some(next), false) => format!(
            "{} {}: {} (next: {})",
            check_word(check.ok),
            check.name,
            check.detail,
            next
        ),
        _ => format!("{} {}: {}", check_word(check.ok), check.name, check.detail),
    }
}

// --- completions -----------------------------------------------------------

/// `completions`: print a script, or install the zsh one.
///
/// Printing is pure: the script is the only thing on stdout and `--format`
/// does not apply. `--install` reports through the usual `emit_report` shapes.
fn handle_completions(
    shell: clap_complete::Shell,
    install: bool,
    dir: Option<PathBuf>,
    format: OutputFormat,
) -> Result<()> {
    let mut cmd = Cli::command();
    if !install {
        let script = kaseifu::completion::render(shell, &mut cmd);
        let mut stdout = std::io::stdout();
        stdout.write_all(&script)?;
        stdout.flush()?;
        return Ok(());
    }
    if shell != clap_complete::Shell::Zsh {
        anyhow::bail!("--install supports zsh only (requested: {shell})");
    }
    let target = kaseifu::completion::install_dir(dir.as_deref())?;
    let outcome = kaseifu::completion::install(&target, &mut cmd)?;
    let path = target.join(kaseifu::completion::FILE_NAME);
    let (line, status) = match outcome {
        kaseifu::completion::WriteOutcome::Written => (
            format!("Installed zsh completions: {}", path.display()),
            "installed",
        ),
        kaseifu::completion::WriteOutcome::Unchanged => (
            format!("zsh completions already up to date: {}", path.display()),
            "unchanged",
        ),
    };
    let json = serde_json::json!({
        "shell": "zsh",
        "path": path.display().to_string(),
        "status": status,
    })
    .to_string();
    emit_report(format, "KASEIFU / COMPLETIONS", &[line], &json);
    Ok(())
}

// --- policy ------------------------------------------

/// `policy`: append one rule to `.kaseifu.toml`, or list what it holds.
///
/// Only the file the caller names is involved: `add` appends and verifies, and
/// `list` reads. Neither moves a file, and nothing is written without
/// `--write`.
fn handle_policy(action: PolicyCommands, format: OutputFormat) -> Result<()> {
    match action {
        PolicyCommands::Add {
            glob,
            destination,
            name,
            reason,
            match_contains,
            match_text_contains,
            file,
            write,
        } => {
            let file = policy_file(file);
            let rule = kaseifu::repo_policy::NewRule {
                name,
                match_glob: glob,
                destination,
                reason,
                match_contains,
                match_text_contains,
            };
            let report = kaseifu::repo_policy::add_rule(&file, &rule, write)?;
            let lines = policy_view::add_lines(&report);
            emit_report(
                format,
                "KASEIFU / POLICY",
                &lines,
                &policy_view::add_json(&report).to_string(),
            );
            Ok(())
        }
        PolicyCommands::List { file } => {
            let file = policy_file(file);
            let rules = kaseifu::repo_policy::list_rules(&file)?;
            let lines = policy_view::list_lines(&file, &rules);
            emit_report(
                format,
                "KASEIFU / POLICY",
                &lines,
                &policy_view::list_json(&file, &rules).to_string(),
            );
            Ok(())
        }
    }
}

/// The policy file a `policy` run reads or writes (`./.kaseifu.toml`).
fn policy_file(file: Option<PathBuf>) -> PathBuf {
    file.unwrap_or_else(|| PathBuf::from(kaseifu::repo_policy::POLICY_FILE_NAME))
}

// --- skill -------------------------------------------

/// `skill`: show, place or check the agent skill file this binary carries.
///
/// The embedded file and the path the caller names are the only inputs
/// (`show` prints the embedded file, `--to` one repository, `--scan` every
/// repository below one, `--path` one file): the command never moves a file,
/// and it writes nothing anywhere else.
fn handle_skill(action: SkillCommands, format: OutputFormat) -> Result<()> {
    match action {
        SkillCommands::Show => handle_skill_show(),
        SkillCommands::Install {
            to,
            scan,
            write,
            force,
        } => match (to, scan) {
            (Some(repo), None) => handle_skill_install(&repo, write, force, format),
            (None, Some(parent)) => handle_skill_scan(&parent, write, force, format),
            // clap requires exactly one of the two and refuses both; this arm
            // only keeps the match exhaustive.
            _ => anyhow::bail!(
                "--to names one repository, --scan looks through a directory (give exactly one)"
            ),
        },
        SkillCommands::Check { path } => handle_skill_check(&path, format),
    }
}

/// `skill show`: print the embedded skill, exactly as `install --write`
/// places it.
///
/// The bytes come from the binary, not from a repository copy: an edited or
/// stale `.github/skills/kaseifu/SKILL.md` cannot change the answer. stdout is
/// the only effect, and --format does not apply because the file itself is the
/// output.
fn handle_skill_show() -> Result<()> {
    let mut stdout = std::io::stdout();
    stdout.write_all(kaseifu::skill::embedded().as_bytes())?;
    stdout.flush()?;
    Ok(())
}

/// `skill install --to`: one repository. A refusal is reported as a result (the
/// report says what the copy is) and still fails the run, because a caller that
/// asked for a write did not get one.
fn handle_skill_install(repo: &Path, write: bool, force: bool, format: OutputFormat) -> Result<()> {
    let report = kaseifu::skill::install(repo, write, force)?;
    emit_report(
        format,
        "KASEIFU / SKILL",
        &skill_view::install_lines(&report),
        &skill_view::install_json(&report).to_string(),
    );
    if report.status == kaseifu::skill::InstallStatus::Refused {
        anyhow::bail!(
            "the skill at {} differs from the embedded one: refusing to overwrite it (`--force` replaces it)",
            report.target.display()
        );
    }
    Ok(())
}

/// `skill install --scan`: every repository at or below `parent` that already
/// holds a copy. The report names each one; the exit code states the worst
/// outcome among them.
fn handle_skill_scan(parent: &Path, write: bool, force: bool, format: OutputFormat) -> Result<()> {
    let report = kaseifu::skill::scan(parent, write, force)?;
    emit_report(
        format,
        "KASEIFU / SKILL",
        &skill_view::scan_lines(&report),
        &skill_view::scan_json(&report).to_string(),
    );
    let failed = report
        .targets
        .iter()
        .filter(|target| skill_target_failed(target))
        .count();
    if failed > 0 {
        anyhow::bail!(
            "{failed} of {} repository copy/copies were refused or could not be read (the report above names each one)",
            report.targets.len()
        );
    }
    Ok(())
}

/// True when one scan target either refused the write or could not be read.
fn skill_target_failed(target: &kaseifu::skill::ScanTarget) -> bool {
    match &target.outcome {
        Ok(report) => report.status == kaseifu::skill::InstallStatus::Refused,
        Err(_) => true,
    }
}

/// `skill check`: compare one copy with the embedded skill.
///
/// The exit code is the report a CI step reads: 0 when the copy matches, 1 when
/// it is stale (a failure, not an error: the report already states both
/// digests), and 3 when there is no file at all, which is not the same repair
/// as a stale copy.
fn handle_skill_check(path: &Path, format: OutputFormat) -> Result<()> {
    let report = match kaseifu::skill::check(path)? {
        kaseifu::skill::CheckOutcome::Compared(report) => report,
        kaseifu::skill::CheckOutcome::Missing(missing) => exit_with_code(
            3,
            &format!(
                "the skill {} does not exist (place it with `kaseifu skill install --to <repo> --write`)",
                missing.display()
            ),
        ),
    };
    emit_report(
        format,
        "KASEIFU / SKILL",
        &skill_view::check_lines(&report),
        &skill_view::check_json(&report).to_string(),
    );
    if !report.matches {
        anyhow::bail!(
            "the skill at {} is stale: refresh it with `kaseifu skill install --to <repo> --write --force`",
            report.path.display()
        );
    }
    Ok(())
}

/// Report a failure with an exit code of its own and stop.
///
/// Every other failure leaves the process with exit 1 through `anyhow`; only
/// `skill check` needs a third code, because the CI step that runs it reads the
/// code rather than the text. stdout is flushed first: `process::exit` runs no
/// destructors, so nothing buffered may be left behind.
fn exit_with_code(code: i32, message: &str) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    eprintln!("Error: {message}");
    std::process::exit(code)
}

// --- uninstall -----------------------------------------------------------

/// `uninstall`: delete only what kaseifu installed, and nothing else (ZC-11).
///
/// Dry run by default: the plan only reads the filesystem, is printed, and
/// `--execute` is required for any deletion. The Keychain is never touched in
/// `KASEIFU_KEY_SOURCE=env`, and its confirmation prompt is checked for a
/// terminal before the first deletion, so a non-TTY `--execute` with
/// `--remove-key` (or `--purge`) and without `--yes` fails with nothing
/// removed.
fn handle_uninstall(
    execute: bool,
    purge: bool,
    remove_key: bool,
    yes: bool,
    format: OutputFormat,
) -> Result<()> {
    let key_source = key_source_setting()?;
    let mut plan = uninstall::plan(
        &uninstall::UninstallOptions {
            execute,
            purge,
            remove_key,
        },
        &uninstall_paths(),
        key_source.mode,
    );
    if execute {
        if key_prompt_needed(&plan, yes) && !std::io::stdin().is_terminal() {
            anyhow::bail!(UNINSTALL_NON_TTY_KEY_GUIDANCE);
        }
        let store = keychain_store();
        uninstall::execute(
            &mut plan,
            &store,
            key_source.mode.keychain_allowed(),
            &|| {
                if yes {
                    Ok(true)
                } else {
                    prompt::confirm("Delete the stored API key?", false)
                }
            },
        );
    }
    emit_report(
        format,
        "KASEIFU / UNINSTALL",
        &uninstall_view::report_lines(&plan, &key_source),
        &uninstall_view::json_report(&plan, &key_source).to_string(),
    );
    Ok(())
}

/// Locations `uninstall` inspects: the completion override (or the detected
/// directories), the user config, the journal and the legacy CWD journal.
fn uninstall_paths() -> uninstall::UninstallPaths {
    uninstall::UninstallPaths {
        completion_dirs: kaseifu::completion::RefreshPlan::from_env().candidates,
        config: kaseifu::config::user_config_path(),
        journal: journal_path(),
        legacy_journal: PathBuf::from(kaseifu::storage::history::LEGACY_DATABASE_PATH),
    }
}

/// True when the Keychain step would ask for a confirmation.
fn key_prompt_needed(plan: &uninstall::UninstallPlan, yes: bool) -> bool {
    !yes && plan.entries.iter().any(|entry| {
        entry.kind == uninstall::TargetKind::Keychain
            && entry.action == uninstall::TargetAction::Remove
    })
}

/// Non-TTY guidance for `uninstall --execute --remove-key` (ZC-11).
const UNINSTALL_NON_TTY_KEY_GUIDANCE: &str = "deleting the Keychain API key asks for confirmation, and that needs a terminal (stdin is not a TTY)\n\
pass --yes to delete it without asking, or drop --remove-key/--purge to keep it";
