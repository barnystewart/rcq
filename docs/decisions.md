# Decision log

Significant design decisions and their justifications, most recent last. Add an
entry whenever a decision (a) forecloses alternatives someone might reasonably
re-propose, or (b) would be expensive to reverse. Keep entries short; link out
for detail.

Format: **Context** (the problem), **Decision**, **Justification**,
**Alternatives considered**, **Consequences**. Entries marked *(retrospective)*
record decisions made before this log existed, reconstructed from
[`SPEC.md`](SPEC.md), [`PROMPT.md`](PROMPT.md), and git history.

---

## D1 — Implement in Rust — 2026-06 *(retrospective; locked in SPEC B.1)*

**Context.** Reimplementing the pure-Python `cq` scanner for speed and
robustness. The workload is regex-heavy (~700 patterns × every line of a
repository), parallel, and ships to users as a tool.

**Decision.** Rust, single static binary.

**Justification** (as recorded in SPEC B.1): the crate ecosystem provides
exactly the machinery the design needs —

- `regex` gives linear-time matching and **`RegexSet`**: compile many patterns
  into one automaton and learn *which subset* matched a line in a single pass.
  This is the core optimisation that kills the O(lines × rules) cost.
- `ignore` (ripgrep's walker): parallel, gitignore-aware directory walking.
- `rayon` (data-parallel scanning), `memchr`/`bstr` (fast line splitting over
  arbitrary bytes), `serde`/`clap` (output formats, CLI).
- `fancy-regex` covers the Tier-2 minority of patterns needing
  backreferences/look-around (see D2).

**Alternatives considered.** The SPEC records no explicit comparison, but the
implicit case against **Go** (made explicit here, 2026-07-22): Go's stdlib
`regexp` is RE2-based and shares the exact backreference limitation, so the
two-tier engine would still be required — yet Go has no mature `fancy-regex`
equivalent (the options are cgo PCRE bindings or weaker pure-Go engines), no
stdlib `RegexSet`-style "which patterns matched" API, and no ripgrep-grade
walker library. Go would have bought the same constraints with worse tools for
working around them. **Python** (optimising the original in place) was rejected
by the project's premise: the O(files × lines × rules) pure-Python loop was the
problem.

**Consequences.** Two-tier engine required (D2); contributors need Rust;
single-binary distribution with embedded corpus (D3) falls out naturally.

## D2 — Two-tier regex engine with compile-probe tiering — 2026-06 *(retrospective; SPEC B.1.1)*

**Context.** A handful of corpus patterns use backreferences/look-around,
which linear-time engines (Rust `regex`, RE2) cannot support.

**Decision.** Probe each pattern at load: if the `regex` crate accepts it, it
joins the Tier-1 `RegexSet` prefilter; otherwise it compiles under
`fancy-regex` and runs individually (Tier 2). The tier is *detected*, never
hand-tagged in the rule files.

**Justification.** Keeps ~98% of rules on the fast path with zero authoring
burden and no risk of a stale hand-maintained tier annotation. The Tier-2 set
is pinned in `tests/rule_compile.rs` so silent tier drift fails CI.

**Alternatives.** Hand-tagging rules (stale-annotation risk); rewriting the
backreference rules to avoid backrefs (changes their semantics); running
everything under `fancy-regex` (loses linear-time guarantees and `RegexSet`).

**Consequences.** 16 rules run Tier 2 (5 backref + 11 that Rust's `regex`
rejects on syntax); an `engine` pin field exists for overrides.

## D3 — Embed the rule corpus in the binary — 2026-06 *(retrospective)*

**Context.** The tool should run anywhere with no installation footprint.

**Decision.** `build.rs` embeds `rules/*.toml` + `config/defaults.toml` via
`include_str!`; `--rules <dir>` overrides at runtime.

**Justification.** Single-file deployment; the corpus ships versioned with the
binary that compiled against it; no "rules directory not found" failure mode.

**Alternatives.** Loading from a well-known path (install footprint, version
skew); downloading rules (network dependency, supply-chain surface).

**Consequences.** Corpus changes require a rebuild; `--rules` exists as the
escape hatch for experimentation.

## D4 — External tools: opt-in, argv vectors, never a shell — 2026-06 *(retrospective; SPEC B.6)*

**Context.** The original interpolated file paths into `os.system` strings and
backgrounded tools with `&` — a shell-injection class plus orphaned processes.

**Decision.** Tools run only with `--tools`, via `std::process::Command` argv
vectors; output is captured and written by rcq; missing tools are reported,
never silent.

**Justification.** A malicious filename becomes an inert argument. Some tools
execute repo-controlled code (eslint plugins etc.), which is why opt-in, not
default.

**Consequences.** `tool_<id>.txt` outputs; `trust` metadata on descriptors.

## D5 — Correctness is "what the patterns intend", not "identical to cq" — 2026-07-21

**Context.** The differential harness originally asserted exact parity with
the Python original. The audit found parity was preserving real defects: hits
lost at column 0 / end-of-file, and six rules that could never match (both
tools identically wrong, so parity testing could not see it).

**Decision.** Redefine the differential contract to **superset with a reviewed
allowlist**: any hit cq finds that rcq misses is a hard failure; any rcq extra
must appear exactly in `EXPECTED_ONLY_RCQ` (stale entries also fail).

**Justification.** A high-recall reviewer aid must not inherit silent recall
holes for compatibility's sake. The allowlist keeps the harness strict in both
directions while permitting documented improvements.

**Alternatives.** Exact parity (preserves known defects); dropping the
differential entirely (loses the regression net that makes corpus changes safe
to verify).

**Consequences.** Every intentional divergence is enumerated and reviewed;
see D6 and [`delimiter-correctness.md`](delimiter-correctness.md).

## D6 — Token boundaries as assertions; lines matched without terminators — 2026-07-21/22

**Context.** The corpus encoded "token boundary" as a consumed delimiter
character (`\Wexec\W`), silently losing matches at column 0, end of line, and
EOF-without-newline, and requiring the scanner to keep each line's `\n`
attached (plus synthesise one at EOF) so trailing delimiters had a character
to eat.

**Decision.** Rewrite the corpus to boundary *assertions* — `\b` where the
token edge is a word character, `(?:^|\W)` / `(?:\W|$)` alternations where it
is not — and match lines **without** their terminators, deleting the scanner's
newline machinery (`(?m)` wrapping, capture trimming, CRLF buffer, virtual EOF
newline).

**Justification.** Patterns become self-contained and portable to any regex
engine; `^`/`$` mean what any regex user expects; all three positional recall
holes close at once; the scanner simplifies and line slicing becomes always
zero-copy. Validated stage-by-stage against the differential invariant
(0 missing, fixed set of expected extras) and on real codebases (strict
superset; +41k hits on a bare-mirror target, all from the fixed classes).

**Alternatives.** Keep the newline-attachment convention and fix only the two
edge holes (works, but leaves patterns dependent on a haystack convention —
rejected once corpus portability was weighed); rewrite everything to `\b` only
(wrong at punctuation edges — `\b` after `(` inverts the intent).

**Consequences.** Matched spans start at the token (no leading delimiter
char); the differential compares spans edge-normalised; an authoring
convention now exists ([`rules/README.md`](../rules/README.md)). Full record with examples:
[`delimiter-correctness.md`](delimiter-correctness.md).
