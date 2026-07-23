# Differences from the original `cq` (migration note)

rcq is a from-scratch reimplementation of Chris Anley's
[`cq`](https://github.com/chris-anley/cq) with the same philosophy and the full
rule corpus, but with a number of deliberate fixes and changes. This note
records the terminology contract and every intentional behavioural delta.

## Terminology: leads, issues, findings

rcq emits two kinds of record:

- **lead** — a pointer to a place that *should be reviewed*; whether it's a real
  problem depends on context the tool can't see (a sink, a source, a
  secret-shaped string, a SQL concatenation). Most output is leads.
- **issue** — a policy/deterministic violation where the matched construct *is
  itself* the defect (a banned/deprecated/unsafe function, disabled TLS
  verification). Presence = violation. (A regex tool asserts a *policy*
  violation, not a proven exploit.)

rcq deliberately does **not** emit "findings". A **finding** is a single entry
in a *report*, aggregating one or more issues (e.g. all the non-parameterised
queries in a repo merged into one). The lead/issue → finding mapping is
project- and context-specific, partly manual, and **out of scope for this
tool.**

Each atomic record is a **hit** (one rule match on one line), classified by its
rule as a lead or an issue. The `kind` field carries this in JSON; SARIF maps it
to `result.kind` (lead → `review`, issue → `fail`).

## Intentional differences

These are deliberate fixes/changes; the differential test
(`scripts/differential.py`) asserts that rcq finds a **superset** of the
original's hits, with every extra accounted for by the deltas below (correct is
"all matches the patterns intend", not "identical to cq"). The delimiter and
crypt-hash fixes are documented stage-by-stage, with examples, in
[`delimiter-correctness.md`](delimiter-correctness.md):

- **Explicit `<TARGET>` + separate `-o/--out`.** The original scanned the *cwd*
  and used its positional arg as the *output* dir.
- **`.gitignore` honoured by default** (`--no-gitignore` to disable).
- **External tools are opt-in** (`--tools`), run via **argv vectors, never a
  shell** — the original interpolated filenames into `os.system` strings (shell
  injection) and backgrounded them with `&`.
- **15 duplicate rule ids** renamed with numeric suffixes (the original appended
  several rules to one output file); unique ids are enforced at load.
- **2 malformed regexes fixed** (`cred_CAPS_secret` `{1..99}`→`{1,99}`,
  `ssl_disable_python4` `.{99}`→`.{0,99}`).
- **Dataflow corrected**: numeric (not whole-string) line comparison; nearest
  following sink within `--df-window`. The original also double-suffixed its
  issue files (`*_issues.txt.txt`).
- **Errors are surfaced, not swallowed** (counted; `-v` for detail). Output is
  buffered per rule, not reopened per match.
- **Delimiters are boundaries, not required characters.** The original's
  patterns consumed a delimiter character (`\W`, `\s`, `[^…]`) on each side of a
  token, so matches flush against column 0, end of line, or an EOF without a
  trailing newline were silently lost (the newline in Python's text-mode lines
  papered over the EOL case only). The corpus is rewritten to assert boundaries
  instead: `\b` where the token edge is a word character, `(?:^|\W)` /
  `(?:\W|$)`-style alternations where it isn't. Lines are matched *without*
  their terminators — `^`/`$` are exactly start/end of line — so the patterns
  are self-contained and portable to any regex engine. Matched spans no longer
  include the edge delimiter character (the differential harness compares spans
  with edges normalised).
- **Six dead crypt-hash rules resurrected**: the `cred_hash` patterns for
  `$1$`, `$5$`, `$6$`, `$8$`, `$9$` and `$apr1$` formats contained an unescaped
  mid-pattern `$` — an anchor followed by required content, so they could never
  match anything, in either tool. The literal `$salt$hash` separator is now
  escaped and the rules fire.

## Tier-2 set (documented delta from SPEC B.1.1)

SPEC predicted "exactly 5" Tier-2 rules (the backref `c_cpy_sizeof_src1..5`). The
compile-probe routes **16**: the 5 backref rules plus 11 more that Rust's
`regex` crate rejects but Python's `regex` module (and `fancy-regex`) accept —
`\_` treated as a literal underscore, and a stray `{` not forming a quantifier.
`fancy-regex` matches these identically, so recall is unchanged; the patterns are
kept verbatim and the probe routes them automatically. Pinned in
`tests/rule_compile.rs`.
