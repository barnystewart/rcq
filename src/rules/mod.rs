//! Rule corpus loading: parse the TOML corpus (embedded or from --rules), the
//! defaults (skip lists, extension groups, banned functions), generate the
//! per-C-file `banned_<fn>` rules, and apply id/category/severity filters.
pub mod compiled;

use crate::config::{Config, Confidence, Kind, Severity};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

include!(concat!(env!("OUT_DIR"), "/embedded.rs")); // -> EMBEDDED: &[(&str,&str)]

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DfKind {
    Source,
    Sink,
}

/// A fully-resolved rule (metadata + pattern), before compilation.
#[derive(Clone, Debug)]
pub struct Rule {
    pub id: String,
    pub category: String,
    pub severity: Severity,
    pub confidence: Confidence,
    /// Whether matches are leads (review) or issues (policy violations).
    pub kind: Kind,
    pub pattern: String,
    /// Lowercase `str.endswith` tokens; empty = applies to all files.
    pub extensions: Vec<String>,
    pub exclude: Vec<String>,
    pub format: Option<String>,
    pub cwe: Vec<String>,
    pub tags: Vec<String>,
    /// What a match may indicate (the potential issue).
    pub description: Option<String>,
    /// How a reviewer confirms or refutes a match.
    pub triage: Option<String>,
    /// Optional engine pin: "auto" (default) | "set" | "fancy".
    pub engine: String,
    /// Dataflow grouping, derived from id (`df_<group>_sources/_sinks`).
    pub df: Option<(String, DfKind)>,
}

#[derive(Clone, Debug)]
pub struct FileCheck {
    pub id: String,
    pub filename_pattern: String,
    #[allow(dead_code)]
    pub kind: String,
    pub description: Option<String>,
    pub triage: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Tool {
    pub id: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub glob: Option<String>,
    #[serde(default)]
    pub parser: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub trust: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub triage: Option<String>,
}

fn default_scope() -> String {
    "global".to_string()
}

// ---- raw TOML deserialization structs ----

#[derive(Deserialize, Default)]
struct RawFile {
    #[serde(default)]
    rule: Vec<RawRule>,
    #[serde(default)]
    file_check: Vec<RawFileCheck>,
    #[serde(default)]
    tool: Vec<Tool>,
}

#[derive(Deserialize)]
struct RawRule {
    id: String,
    category: String,
    severity: String,
    confidence: String,
    #[serde(default)]
    kind: Option<String>,
    pattern: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    cwe: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    triage: Option<String>,
    #[serde(default)]
    engine: Option<String>,
}

#[derive(Deserialize)]
struct RawFileCheck {
    id: String,
    filename_pattern: String,
    #[serde(default = "record_kind")]
    kind: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    triage: Option<String>,
}

fn record_kind() -> String {
    "record".to_string()
}

#[derive(Deserialize)]
struct RawDefaults {
    skip: Skip,
    extension_groups: BTreeMap<String, Vec<String>>,
    banned_functions: Banned,
}

#[derive(Deserialize, Clone)]
pub struct Skip {
    pub dirs: Vec<String>,
    pub exts: Vec<String>,
}

#[derive(Deserialize)]
struct Banned {
    c_family: Vec<String>,
}

/// Everything loaded from disk/embedded, ready for compilation.
pub struct Corpus {
    pub rules: Vec<Rule>,
    pub file_checks: Vec<FileCheck>,
    pub tools: Vec<Tool>,
    pub skip: Skip,
    pub c_files: Vec<String>,
    pub all_code_files: Vec<String>,
}

fn derive_df(id: &str) -> Option<(String, DfKind)> {
    if !id.starts_with("df_") {
        return None;
    }
    if let Some(pos) = id.find("_sources") {
        Some((id[..pos].to_string(), DfKind::Source))
    } else {
        id.find("_sinks").map(|pos| (id[..pos].to_string(), DfKind::Sink))
    }
}

fn convert_rule(r: RawRule) -> Result<Rule> {
    let severity: Severity = r.severity.parse().map_err(anyhow::Error::msg)?;
    let confidence: Confidence = r.confidence.parse().map_err(anyhow::Error::msg)?;
    let kind: Kind = match r.kind {
        Some(k) => k.parse().map_err(anyhow::Error::msg)?,
        None => Kind::Lead,
    };
    let df = derive_df(&r.id);
    Ok(Rule {
        df,
        id: r.id,
        category: r.category,
        severity,
        confidence,
        kind,
        pattern: r.pattern,
        extensions: r.extensions.into_iter().map(|e| e.to_lowercase()).collect(),
        exclude: r.exclude,
        format: r.format,
        cwe: r.cwe,
        tags: r.tags,
        description: r.description,
        triage: r.triage,
        engine: r.engine.unwrap_or_else(|| "auto".to_string()),
    })
}

/// Load the corpus from embedded data, or from `--rules <dir>` if given.
/// Defaults (skip/extension-groups/banned) always come from the embedded config
/// unless a `defaults.toml` is present in the override dir. No id/severity
/// filtering is applied here — see [`apply_filters`].
pub fn load(rules_dir: Option<&std::path::Path>) -> Result<Corpus> {
    let mut rules = Vec::new();
    let mut file_checks = Vec::new();
    let mut tools = Vec::new();
    let mut defaults_text: Option<String> = None;

    if let Some(dir) = rules_dir {
        for entry in std::fs::read_dir(dir).with_context(|| format!("reading --rules dir {dir:?}"))? {
            let path = entry?.path();
            if path.extension().map(|e| e == "toml").unwrap_or(false) {
                let text = std::fs::read_to_string(&path)?;
                if path.file_name().map(|n| n == "defaults.toml").unwrap_or(false) {
                    defaults_text = Some(text);
                } else {
                    ingest(&text, &path.display().to_string(), &mut rules, &mut file_checks, &mut tools)?;
                }
            }
        }
    } else {
        for (name, text) in EMBEDDED {
            if name.starts_with("config/") {
                if *name == "config/defaults.toml" {
                    defaults_text = Some(text.to_string());
                }
            } else {
                ingest(text, name, &mut rules, &mut file_checks, &mut tools)?;
            }
        }
    }

    // Defaults: fall back to the embedded copy if not overridden.
    let defaults_text = match defaults_text {
        Some(t) => t,
        None => EMBEDDED
            .iter()
            .find(|(n, _)| *n == "config/defaults.toml")
            .map(|(_, t)| t.to_string())
            .context("embedded config/defaults.toml missing")?,
    };
    let defaults: RawDefaults = toml::from_str(&defaults_text).context("parsing defaults.toml")?;

    let c_files = defaults
        .extension_groups
        .get("C_FILES")
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.to_lowercase())
        .collect::<Vec<_>>();
    let all_code_files = defaults
        .extension_groups
        .get("ALL_CODE_FILES")
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.to_lowercase())
        .collect::<Vec<_>>();

    // Generate banned_<fn> rules for C-family files (dedupe names: the source
    // list contains duplicates, but unique ids are a hard requirement).
    let mut seen = HashSet::new();
    for func in &defaults.banned_functions.c_family {
        if !seen.insert(func.clone()) {
            continue;
        }
        rules.push(Rule {
            id: format!("banned_{func}"),
            category: "memory_safety".to_string(),
            severity: Severity::High,
            confidence: Confidence::Low,
            // Using a banned/deprecated function is a policy violation in itself.
            kind: Kind::Issue,
            // \b: the name must start at a word boundary so `mystrcpy(` never
            // matches, including flush at column 0.
            pattern: format!(r"\b{}\s*\(.{{0,99}}$", regex_escape_literal(func)),
            extensions: c_files.clone(),
            exclude: Vec::new(),
            format: None,
            cwe: vec!["CWE-676".to_string()],
            tags: vec!["banned-function".to_string()],
            description: Some(format!(
                "Use of {func}() — a banned/deprecated or memory-unsafe API (no inherent bounds checking / unsafe-by-design)."
            )),
            triage: Some(
                "Confirm the call is in shipping code (not a comment, string, or test) and operates on a \
                 caller-influenced buffer/length; replace with a bounded, length-checked alternative. \
                 Refute if it is dead code, a safe wrapper, or operates only on fixed-size local data."
                    .to_string(),
            ),
            engine: "auto".to_string(),
            df: None,
        });
    }

    // Enforce unique ids (the original silently merged duplicates).
    let mut id_seen = HashSet::new();
    for r in &rules {
        if !id_seen.insert(r.id.clone()) {
            bail!("duplicate rule id '{}' in corpus", r.id);
        }
    }

    Ok(Corpus {
        rules,
        file_checks,
        tools,
        skip: defaults.skip,
        c_files,
        all_code_files,
    })
}

/// Apply the `--checks`/`--category`/`--min-severity`/`--min-confidence`
/// selectors, returning the active rule subset.
pub fn apply_filters(rules: Vec<Rule>, cfg: &Config) -> Result<Vec<Rule>> {
    let checks_re = match &cfg.checks {
        Some(p) => Some(regex::Regex::new(p).with_context(|| format!("invalid --checks regex {p:?}"))?),
        None => None,
    };
    Ok(rules
        .into_iter()
        .filter(|r| {
            if let Some(re) = &checks_re {
                if !re.is_match(&r.id) {
                    return false;
                }
            }
            if let Some(cats) = &cfg.categories {
                if !cats.iter().any(|c| c == &r.category) {
                    return false;
                }
            }
            if let Some(min) = cfg.min_severity {
                if r.severity < min {
                    return false;
                }
            }
            if let Some(min) = cfg.min_confidence {
                if r.confidence < min {
                    return false;
                }
            }
            true
        })
        .collect())
}

fn ingest(
    text: &str,
    source: &str,
    rules: &mut Vec<Rule>,
    file_checks: &mut Vec<FileCheck>,
    tools: &mut Vec<Tool>,
) -> Result<()> {
    let raw: RawFile = toml::from_str(text).with_context(|| format!("parsing {source}"))?;
    for r in raw.rule {
        rules.push(convert_rule(r).with_context(|| format!("in {source}"))?);
    }
    for fc in raw.file_check {
        file_checks.push(FileCheck {
            id: fc.id,
            filename_pattern: fc.filename_pattern,
            kind: fc.kind,
            description: fc.description,
            triage: fc.triage,
        });
    }
    for t in raw.tool {
        tools.push(t);
    }
    Ok(())
}

/// Escape a banned-function name so regex metacharacters in it are literal.
/// (Names are plain identifiers, but `_` etc. are safe; this is defensive.)
fn regex_escape_literal(s: &str) -> String {
    regex::escape(s)
}
