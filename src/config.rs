//! CLI definition (clap) and the resolved run `Config`.
use clap::Parser;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl FromStr for Severity {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "info" => Ok(Severity::Info),
            "low" => Ok(Severity::Low),
            "medium" | "med" => Ok(Severity::Medium),
            "high" => Ok(Severity::High),
            "critical" | "crit" => Ok(Severity::Critical),
            other => Err(format!("unknown severity '{other}'")),
        }
    }
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
    /// SARIF result.level mapping.
    pub fn sarif_level(self) -> &'static str {
        match self {
            Severity::Critical | Severity::High => "error",
            Severity::Medium => "warning",
            Severity::Low | Severity::Info => "note",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Confidence {
    Info,
    Low,
    Medium,
    High,
}

impl FromStr for Confidence {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "info" => Ok(Confidence::Info),
            "low" => Ok(Confidence::Low),
            "medium" | "med" => Ok(Confidence::Medium),
            "high" => Ok(Confidence::High),
            other => Err(format!("unknown confidence '{other}'")),
        }
    }
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::Info => "info",
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
    Sarif,
}

/// How a rule's matches should be read. A **lead** points a reviewer at a place
/// to check (context decides if it's bad); an **issue** is a policy/deterministic
/// violation where the matched construct is itself the defect (e.g. a banned or
/// deprecated function). Distinct from `finding`, which is a report-level
/// aggregation of one or more issues and is out of scope for this tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Lead,
    Issue,
}

impl std::str::FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lead" => Ok(Kind::Lead),
            "issue" => Ok(Kind::Issue),
            other => Err(format!("unknown kind '{other}' (want lead|issue)")),
        }
    }
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Lead => "lead",
            Kind::Issue => "issue",
        }
    }
    /// SARIF result.kind: leads need human review; issues are policy failures.
    pub fn sarif_kind(self) -> &'static str {
        match self {
            Kind::Lead => "review",
            Kind::Issue => "fail",
        }
    }
}

/// `rcq` — Rust CQ: high-recall regex SAST aid for human reviewers.
#[derive(Parser, Debug)]
#[command(name = "rcq", version, about = "Rust CQ — high-recall regex SAST aid", long_about = None)]
pub struct Cli {
    /// Directory (or file) to scan.
    pub target: PathBuf,

    /// Output directory.
    #[arg(short = 'o', long = "out", default_value = "./rcq-out")]
    pub out: PathBuf,

    /// Output formats: comma list of text,json,sarif.
    #[arg(short = 'f', long = "format", default_value = "text")]
    pub format: String,

    /// Only run rules whose id matches this regex (== old -c).
    #[arg(short = 'c', long = "checks")]
    pub checks: Option<String>,

    /// Only these categories (comma list).
    #[arg(long = "category")]
    pub category: Option<String>,

    /// Drop hits from rules below this severity.
    #[arg(long = "min-severity")]
    pub min_severity: Option<Severity>,

    /// Drop hits from rules below this confidence.
    #[arg(long = "min-confidence")]
    pub min_confidence: Option<Confidence>,

    /// Apply every rule to every file (== old -sa).
    #[arg(long = "scan-all-files")]
    pub scan_all_files: bool,

    /// Apply every rule to all code files (== old -sc).
    #[arg(long = "scan-all-code")]
    pub scan_all_code: bool,

    /// Don't apply skip dirs/exts (== old -ns).
    #[arg(long = "no-skip")]
    pub no_skip: bool,

    /// Scan binaries too; implies --no-skip and --scan-all-files (== old -a).
    #[arg(long = "all")]
    pub all: bool,

    /// Don't honour .gitignore (honoured by default).
    #[arg(long = "no-gitignore")]
    pub no_gitignore: bool,

    /// Load/override rules from this directory instead of the embedded corpus.
    #[arg(long = "rules")]
    pub rules: Option<PathBuf>,

    /// Enable opt-in external tools. Bare flag = all; or a comma list of tool ids.
    #[arg(long = "tools", num_args = 0..=1, default_missing_value = "all")]
    pub tools: Option<String>,

    /// Parallelism (default: all cores).
    #[arg(short = 'j', long = "jobs")]
    pub jobs: Option<usize>,

    /// Print progress.
    #[arg(short = 'p', long = "progress")]
    pub progress: bool,

    /// Quiet (suppress the summary line).
    #[arg(short = 'q', long = "quiet")]
    pub quiet: bool,

    /// Increase verbosity (-v, -vv, -vvv).
    #[arg(short = 'v', long = "verbose", action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Dataflow proximity window (lines).
    #[arg(long = "df-window", default_value_t = 1000)]
    pub df_window: u64,

    /// Opt-in performance cap: skip matching on lines longer than this many
    /// bytes. Default 0 = no limit (full recall, like the original). Setting it
    /// trades recall for speed on pathological megabyte-long minified/data
    /// lines; skipped lines are counted and reported (never silent).
    #[arg(long = "max-line-bytes", default_value_t = 0)]
    pub max_line_bytes: usize,

    /// Batch mode: treat directories this many levels below <TARGET> as separate
    /// projects, each scanned independently with its output mirrored under -o.
    /// 0 (default) = scan <TARGET> itself as a single project.
    #[arg(long = "project-depth", default_value_t = 0)]
    pub project_depth: usize,

    /// Skip the batch-mode confirmation prompt (assume yes). Implied when stdin
    /// is not a terminal.
    #[arg(short = 'y', long = "yes")]
    pub assume_yes: bool,
}

/// The resolved, validated run configuration.
pub struct Config {
    pub target: PathBuf,
    pub out: PathBuf,
    pub formats: Vec<Format>,
    pub checks: Option<String>,
    pub categories: Option<Vec<String>>,
    pub min_severity: Option<Severity>,
    pub min_confidence: Option<Confidence>,
    pub scan_all_files: bool,
    pub scan_all_code: bool,
    pub no_skip: bool,
    pub scan_binaries: bool,
    pub gitignore: bool,
    pub rules_dir: Option<PathBuf>,
    pub tools: Option<Vec<String>>,
    pub jobs: Option<usize>,
    pub progress: bool,
    pub quiet: bool,
    pub verbose: u8,
    pub df_window: u64,
    pub max_line_bytes: usize,
    pub project_depth: usize,
    pub assume_yes: bool,
}

impl Config {
    pub fn from_cli(cli: Cli) -> Result<Config, String> {
        let mut formats = Vec::new();
        for f in cli.format.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            match f.to_ascii_lowercase().as_str() {
                "text" => formats.push(Format::Text),
                "json" => formats.push(Format::Json),
                "sarif" => formats.push(Format::Sarif),
                other => return Err(format!("unknown format '{other}' (want text,json,sarif)")),
            }
        }
        if formats.is_empty() {
            formats.push(Format::Text);
        }

        let categories = cli.category.as_ref().map(|c| {
            c.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        });

        let tools = cli.tools.as_ref().map(|t| {
            t.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        });

        // --all implies no-skip + scan-all-files + scan binaries (original -a semantics).
        let no_skip = cli.no_skip || cli.all;
        let scan_all_files = cli.scan_all_files || cli.all;
        let scan_binaries = cli.all;

        Ok(Config {
            target: cli.target,
            out: cli.out,
            formats,
            checks: cli.checks,
            categories,
            min_severity: cli.min_severity,
            min_confidence: cli.min_confidence,
            scan_all_files,
            scan_all_code: cli.scan_all_code,
            no_skip,
            scan_binaries,
            gitignore: !cli.no_gitignore,
            rules_dir: cli.rules,
            tools,
            jobs: cli.jobs,
            progress: cli.progress,
            quiet: cli.quiet,
            verbose: cli.verbose,
            df_window: cli.df_window,
            max_line_bytes: cli.max_line_bytes,
            project_depth: cli.project_depth,
            assume_yes: cli.assume_yes,
        })
    }
}
