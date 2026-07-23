# rcq — Rust CQ

A from-scratch, optimised reimplementation of Chris Anley's
[`cq`](https://github.com/chris-anley/cq) security code-scanner: a
**high-recall, regex-driven SAST aid for human reviewers**. It
surfaces *every point of interest* as `path:line:matched_text` (accepting false
positives) so an expert can grep/triage/jump to it — the same philosophy and the
**full rule corpus** as the original, but dramatically faster, safer, and
testable.

## Use of AI

This was developed using Claude Code and Fable/Opus.

## Terminology

rcq emits two kinds of record, and deliberately does **not** emit "findings":

- **lead** — a pointer to a place that *should be reviewed*; whether it's a real
  problem depends on context the tool can't see (a sink, a source, a
  secret-shaped string, a SQL concatenation). Most output is leads.
- **issue** — a policy/deterministic violation where the matched construct *is
  itself* the defect (a banned/deprecated/unsafe function, disabled TLS
  verification). Presence = violation. (A regex tool asserts a *policy*
  violation, not a proven exploit.)
- **finding** — a single entry in a *report*, aggregating one or more issues
  (e.g. all the non-parameterised queries in a repo merged into one). The
  lead/issue → finding mapping is project- and context-specific, partly manual,
  and **out of scope for this tool.**

Each atomic record is a **hit** (one rule match on one line), classified by its
rule as a lead or an issue. The `kind` field carries this in JSON; SARIF maps it
to `result.kind` (lead → `review`, issue → `fail`).

- **Rust**, single static binary.
- **Two-tier regex engine** with compile-probe tiering: ~680 rules on the fast
  linear [`regex`](https://docs.rs/regex) path, the handful needing
  backreferences/look-around on [`fancy-regex`](https://docs.rs/fancy-regex) —
  the tier is *detected at load*, never hand-tagged.
- **Parallel, gitignore-aware** walk ([`ignore`](https://docs.rs/ignore) +
  [`rayon`](https://docs.rs/rayon)); buffered per-rule output.
- **~15× faster** than the Python original on a large multi-core tree
  (benchmark below).
- Output: behaviour-compatible **`text`**, plus **`json`** and **`sarif`**.

## Build & run

```sh
cargo build --release
./target/release/rcq <TARGET> -o ./rcq-out          # text output (default)
./target/release/rcq <TARGET> -f text,json,sarif    # also JSON + SARIF
```

### Flags

| Flag | Meaning |
|------|---------|
| `<TARGET>` | directory or file to scan (**required**) |
| `-o, --out <DIR>` | output directory (default `./rcq-out`) |
| `-f, --format <FMTS>` | `text,json,sarif` (default `text`) |
| `-c, --checks <REGEX>` | only rules whose id matches REGEX |
| `--category <LIST>` | only these categories |
| `--min-severity <S>` / `--min-confidence <C>` | drop lower-rated rules |
| `--scan-all-code` / `--scan-all-files` | ignore per-rule ext filters |
| `--no-skip` | don't apply skip dirs/exts |
| `--all` | scan binaries too; implies `--no-skip --scan-all-files` |
| `--no-gitignore` | don't honour `.gitignore` (honoured by default) |
| `--rules <DIR>` | load/override rules from a directory |
| `--tools [LIST]` | enable opt-in external tools (off by default) |
| `--max-line-bytes <N>` | opt-in perf cap: skip lines longer than N bytes (default 0 = unlimited / full recall) |
| `--project-depth <N>` | batch mode: scan each dir N levels below `<TARGET>` as a separate project (default 0 = single project) |
| `-y, --yes` | skip the batch-mode confirmation prompt (assume yes) |
| `--df-window <N>` | dataflow proximity window (default 1000 lines) |
| `-j, --jobs <N>` | parallelism (default: all cores) |
| `-p` / `-q` / `-v...` | progress / quiet / verbose |

## Output

Default `text` mode writes one `<rule_id>.txt` per rule that fired, each line
`path:line:match`, plus:

- `_summary.txt` — counts by rule/category, timings, scan stats;
- `inventory_extensions.txt` / `inventory_git_repos.txt` / `inventory_dotfiles.txt` — the
  native inventory (computed from the walk, no subprocess);
- `<group>_leads.txt` — the dataflow proximity pass (lowest-confidence; see below);
- filename `record` checks (`exe_scan.txt`, `file_secret.txt`, …).

`json` → `hits.jsonl` (each record carries `kind`); `sarif` → `hits.sarif`
(2.1.0, one reportingDescriptor per rule, `level` from severity, `result.kind`
from lead/issue).

## Batch mode (`--project-depth`)

To scan many projects under one parent in a single run, set `--project-depth N`:
each directory exactly `N` levels below `<TARGET>` is scanned as an independent
project, and its output is **mirrored** under `-o`.

```
targets/                         rcq targets -o out --project-depth 2
├── group1/projectx/      →      out/group1/projectx/{hits.*, _summary.txt, …}
├── group1/projecty/      →      out/group1/projecty/…
└── group2/projectx/      →      out/group2/projectx/…   (no collision with group1/projectx)
```

- `N = 0` (default): scan `<TARGET>` itself as one project (output flat under `-o`).
- `N = 1`: each immediate subdirectory is a project; `N = 2`: each group/project.
- Output mirrors the relative path, so same-named projects in different groups
  never collide. The engine is compiled once and reused across all projects.
- All directories at depth `N` are treated as projects (dotdirs like `.git` and
  the output directory are skipped). Projects are expected at a **uniform** depth.
- An aggregate **`out/_index.txt`** lists every project with its hit / lead /
  issue / file counts plus a TOTAL, for triage; each project keeps its own full
  output (`hits.*`, `_summary.txt`, `_notes.md`, …) in its subdirectory.

Before scanning, batch mode prints the discovered projects (largest first) with
their sizes and file counts, then asks for confirmation:

```
[rcq] --project-depth 2 found 3 project(s) under targets:
            size     files  project
        280.4 MB      1024  group1/bigproj
        ...
        412.9 MB      4096  TOTAL
[rcq] Scan these 3 project(s)? [y/N]
```

Answer `y` to proceed. The prompt reads from stdin (so `echo y | rcq …` works);
pass **`-y/--yes`** to skip it for unattended runs. With no answer available
(stdin closed) and no `--yes`, rcq aborts rather than guess.

## Rules

The corpus lives in [`rules/*.toml`](rules) (+ [`config/defaults.toml`](config)),
embedded into the binary at build time and overridable via `--rules`. See the
schema in [`../cq/SPEC.md`](../cq/SPEC.md) Part B.3. 552 line rules + 146
banned-function generators + 7 filename checks + 7 tool descriptors.

Authoring convention: patterns are matched against single lines **without**
their terminator, so `^`/`$` are start/end of line. Express token boundaries
with assertions — `\b` (or `(?:^|\W)` / `(?:\W|$)` when the token edge is not a
word character) — never by consuming a delimiter character: a consumed
delimiter does not exist at column 0 or end of line and the match is lost.

## Design decisions

Significant decisions (language choice, engine tiering, correctness contract,
boundary-assertion corpus style) and their justifications are recorded in
[`docs/decisions.md`](docs/decisions.md). Planned improvements live in
[`docs/future-work.md`](docs/future-work.md).

## Intentional differences from the original (migration note)

These are deliberate fixes/changes; the differential test
(`scripts/differential.py`) asserts that rcq finds a **superset** of the
original's hits, with every extra accounted for by the deltas below (correct is
"all matches the patterns intend", not "identical to cq"). The delimiter and
crypt-hash fixes are documented stage-by-stage, with examples, in
[`docs/delimiter-correctness.md`](docs/delimiter-correctness.md):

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

### Tier-2 set (documented delta from SPEC B.1.1)

SPEC predicted "exactly 5" Tier-2 rules (the backref `c_cpy_sizeof_src1..5`). The
compile-probe routes **16**: the 5 backref rules plus 11 more that Rust's
`regex` crate rejects but Python's `regex` module (and `fancy-regex`) accept —
`\_` treated as a literal underscore, and a stray `{` not forming a quantifier.
`fancy-regex` matches these identically, so recall is unchanged; the patterns are
kept verbatim and the probe routes them automatically. Pinned in
`tests/rule_compile.rs`.

## Tests & benchmark

```sh
cargo test                       # rule-compile, golden, fuzz, differential
python3 scripts/differential.py  # superset-of-cq check vs ../cq/cq.py (needs python `regex`)
```

- **rule-compile** — every rule compiles in its detected tier; ids unique; the
  Tier-2 set is pinned.
- **golden** — planted hits fire; binaries skipped; JSON/SARIF valid (incl.
  `kind`); banned functions classified as issues; `-c` filter limits rules.
- **fuzz** — random/binary/pathological input never panics.
- **differential** — rcq reproduces every original line-rule hit over the
  fixtures (0 missing, 0 extra) within the documented deltas.

**Benchmark** (24,000-file mixed C/Py/PHP/JS tree, 24-core box):

| | wall time | vs Python |
|---|---|---|
| `cq.py` (single-threaded) | 88.5 s | 1× |
| rcq, single core | 50.2 s | 1.8× |
| **rcq, all cores** | **6.0 s** | **~15×** |

### Performance notes

The core optimisation is a chunked Tier-1 prefilter: instead of one giant
`RegexSet` over all ~680 patterns (whose union lazy-DFA blows up super-linearly
on the broad secret/credential char-class patterns), rules are split into small
`RegexSet` chunks (`RCQ_CHUNK`, default 16) and a file skips any chunk with no
applicable rule.

**Long lines & recall.** By default there is **no line-length limit** — full
recall, matching the original. Long lines (e.g. minified/bundled JS) cost more,
but only *linearly*: Tier-1 (`regex`) is linear-time and Tier-2 (`fancy-regex`)
is cheap on these patterns (no catastrophic backtracking measured), so the worst
case is bounded linear work, not a ReDoS. Note that nearly every corpus pattern
is anchored within ~100–200 bytes of a line's start or end (`^.{0,99}…` /
`….{0,99}$`), so content in the deep middle of a megabyte line is unmatchable by
design — the same in rcq as in the original. `.min.js` and `node_modules/` are
already skip-listed. If you still want to bound cost on pathological inputs,
`--max-line-bytes N` skips over-long lines; skipped lines are **counted and
reported on stderr**, never dropped silently.
