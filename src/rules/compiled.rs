//! Compile the resolved corpus into a runnable engine:
//! - compile-probe each pattern to Tier 1 (`regex`, joins the shared `RegexSet`)
//!   or Tier 2 (`fancy-regex`, run individually);
//! - build the global Tier-1 `RegexSet` prefilter + per-rule capture regexes;
//! - compile per-rule exclusion regexes (same probe).
use super::Rule;
use anyhow::{bail, Context, Result};
use regex::RegexSetBuilder;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    One,
    Two,
}

/// A capturing matcher in whichever tier the probe selected.
pub enum CapRe {
    T1(regex::Regex),
    T2(fancy_regex::Regex),
}

/// Extracted match: (1-based col, g0, g1, g2, g3).
pub struct Caps {
    pub col: usize,
    pub g0: String,
    pub g1: String,
    pub g2: String,
    pub g3: String,
}

impl CapRe {
    pub fn captures(&self, line: &str) -> Option<Caps> {
        match self {
            CapRe::T1(re) => {
                let c = re.captures(line)?;
                let m0 = c.get(0)?;
                Some(Caps {
                    col: m0.start() + 1,
                    g0: m0.as_str().to_string(),
                    g1: c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default(),
                    g2: c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default(),
                    g3: c.get(3).map(|m| m.as_str().to_string()).unwrap_or_default(),
                })
            }
            CapRe::T2(re) => {
                let c = re.captures(line).ok()??;
                let m0 = c.get(0)?;
                Some(Caps {
                    col: m0.start() + 1,
                    g0: m0.as_str().to_string(),
                    g1: c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default(),
                    g2: c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default(),
                    g3: c.get(3).map(|m| m.as_str().to_string()).unwrap_or_default(),
                })
            }
        }
    }
}

/// An exclusion matcher (presence test only).
pub enum ExRe {
    T1(regex::Regex),
    T2(fancy_regex::Regex),
}

impl ExRe {
    pub fn is_match(&self, line: &str) -> bool {
        match self {
            ExRe::T1(re) => re.is_match(line),
            ExRe::T2(re) => re.is_match(line).unwrap_or(false),
        }
    }
}

pub struct CompiledRule {
    pub cap: CapRe,
    pub excludes: Vec<ExRe>,
}

/// A bounded-size Tier-1 prefilter. One giant `RegexSet` over all ~680 patterns
/// blows up super-linearly (the union lazy-DFA thrashes on the broad char-class
/// secret patterns); several smaller sets are dramatically faster and let a file
/// skip whole chunks that contain no applicable rule.
pub struct Chunk {
    pub set: regex::RegexSet,
    /// set position -> global rules index.
    pub idxs: Vec<usize>,
}

pub struct Engine {
    pub rules: Vec<Rule>,
    pub compiled: Vec<CompiledRule>,
    /// Tier-1 prefilter, partitioned into bounded chunks.
    pub chunks: Vec<Chunk>,
    /// rules indices that must be run individually (Tier 2).
    pub tier2: Vec<usize>,
    /// Rules able to match an empty line. Precomputed so the scanner can handle
    /// blank lines without running the tier machinery; expected to be empty for
    /// the stock corpus (no pattern is nullable).
    pub blank_matchers: Vec<usize>,
}

/// Patterns per Tier-1 chunk. Tunable via `RCQ_CHUNK` for benchmarking.
fn chunk_size() -> usize {
    std::env::var("RCQ_CHUNK")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(16)
}

/// Matching runs against single lines WITHOUT their terminator: `^`/`$` are
/// exactly start/end of line, and boundary intent is expressed in the patterns
/// themselves (`\b`, `(?:^|\W)`, `(?:\W|$)`) rather than by consuming a
/// delimiter character that may not exist (column 0, end of line/file).
///
/// Probe a pattern: try Tier 1 (`regex`), else Tier 2 (`fancy-regex`), else error.
fn probe_cap(pattern: &str, pin: &str) -> Result<(Tier, CapRe)> {
    match pin {
        "fancy" => {
            let re = fancy_regex::Regex::new(pattern)
                .with_context(|| format!("fancy-regex compile failed for pinned pattern {pattern:?}"))?;
            Ok((Tier::Two, CapRe::T2(re)))
        }
        "set" => {
            let re = regex::Regex::new(pattern).with_context(|| {
                format!("pattern pinned engine=\"set\" but is not Tier-1 compatible: {pattern:?}")
            })?;
            Ok((Tier::One, CapRe::T1(re)))
        }
        _ => match regex::Regex::new(pattern) {
            Ok(re) => Ok((Tier::One, CapRe::T1(re))),
            Err(_) => match fancy_regex::Regex::new(pattern) {
                Ok(re) => Ok((Tier::Two, CapRe::T2(re))),
                Err(e) => bail!("pattern compiles in neither tier: {pattern:?}: {e}"),
            },
        },
    }
}

/// Compile an exclusion pattern with the same two-tier probe.
fn probe_exclude(pattern: &str) -> Result<ExRe> {
    match regex::Regex::new(pattern) {
        Ok(re) => Ok(ExRe::T1(re)),
        Err(_) => match fancy_regex::Regex::new(pattern) {
            Ok(re) => Ok(ExRe::T2(re)),
            Err(e) => bail!("exclusion compiles in neither tier: {pattern:?}: {e}"),
        },
    }
}

impl Engine {
    pub fn build(rules: Vec<Rule>) -> Result<Engine> {
        let mut compiled = Vec::with_capacity(rules.len());
        // (global idx, pattern) for every Tier-1 rule, in rule order.
        let mut tier1: Vec<(usize, String)> = Vec::new();
        let mut tier2: Vec<usize> = Vec::new();

        for (idx, rule) in rules.iter().enumerate() {
            let (tier, cap) = probe_cap(&rule.pattern, &rule.engine)
                .with_context(|| format!("compiling rule '{}'", rule.id))?;
            let mut excludes = Vec::with_capacity(rule.exclude.len());
            for ex in &rule.exclude {
                excludes.push(
                    probe_exclude(ex).with_context(|| format!("compiling exclusion for rule '{}'", rule.id))?,
                );
            }
            match tier {
                Tier::One => tier1.push((idx, rule.pattern.clone())),
                Tier::Two => tier2.push(idx),
            }
            compiled.push(CompiledRule { cap, excludes });
        }

        let csize = chunk_size();
        let mut chunks = Vec::new();
        for group in tier1.chunks(csize) {
            let patterns: Vec<&str> = group.iter().map(|(_, p)| p.as_str()).collect();
            let idxs: Vec<usize> = group.iter().map(|(i, _)| *i).collect();
            let set = RegexSetBuilder::new(&patterns)
                .size_limit(1 << 28)
                .build()
                .context("building a Tier-1 RegexSet chunk")?;
            chunks.push(Chunk { set, idxs });
        }

        let blank_matchers: Vec<usize> = compiled
            .iter()
            .enumerate()
            .filter(|(_, cr)| cr.cap.captures("").is_some())
            .map(|(i, _)| i)
            .collect();

        Ok(Engine {
            rules,
            compiled,
            chunks,
            tier2,
            blank_matchers,
        })
    }

    pub fn tier_counts(&self) -> (usize, usize) {
        let t2 = self.tier2.len();
        (self.rules.len() - t2, t2)
    }
}
