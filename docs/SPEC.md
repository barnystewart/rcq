> **Provenance.** This spec is not part of the upstream
> [`cq`](https://github.com/chris-anley/cq) project. It was generated with
> Claude Code by analysing the original tool (`cq.py`, `fn.py`) in preparation
> for building rcq, and lived alongside that checkout during development. It is
> preserved here verbatim as the reference contract that rcq's code, tests, and
> docs cite (as "SPEC" / "SPEC B.x" / "SPEC C.x"). It describes the design as
> planned; where reality diverged, the deltas are recorded in
> [`differences-from-cq.md`](differences-from-cq.md) and
> [`decisions.md`](decisions.md).

# cq v2 — Design & Extraction Specification

> Status: design proposal for an optimised, from-scratch reimplementation of `cq`.
> Decisions locked with the maintainer: **Rust** implementation · **text (default) + JSON + SARIF** output ·
> **port the full rule corpus + attach metadata**, flagging removal/modification candidates · deliver this **spec first**.

This document captures everything needed to rebuild `cq` from scratch without reference to the original
source, plus the design of the optimised version. It is split into three parts:

1. **Part A — What the current tool does** (faithful extraction of behaviour & rules)
2. **Part B — The optimised v2 design** (architecture, engine, CLI, output, rule schema)
3. **Part C — Migration: rule corpus inventory, bugs to not reproduce, and curation candidates**

---

# Part A — Current tool (extracted behaviour)

`cq` ("Code Query" / "Seek You") is a **high-recall, regex-driven SAST aid for human security reviewers**.
It is deliberately noisy: it surfaces *every point of interest* and expects an expert to triage. Output is
plain text in `path:line:matched_text` form, one file per check, so it can be filtered with `grep`/`wc`/`sed`
and jumped into with `vi`/VS Code. It is fast, dependency-light, and works on partial codebases.

## A.1 Files

| File | Role |
|------|------|
| `cq.py` (~718 lines) | **Data + entry point.** File-extension groups, skip lists, and all check tables (global/file/line/post). `main()` installs a SIGINT handler and calls `fn.do_main()`. |
| `fn.py` (~467 lines) | **Engine.** Arg parsing, directory walk, per-file skip filter, check dispatch, output writing, and the "dataflow" post-pass. |
| `Dockerfile` | `python:3.9` + `pip install regex`. |

The two modules import each other circularly (`cq` imports `fn` at top; `fn` does `import cq` *inside*
functions). Runtime flags live as **module globals in `fn`** and are mutated by `fn.do_main()`.

## A.2 Check taxonomy (5 kinds)

1. **`GLOBAL_CHECKS`** — run once before the walk. Each shells out to an external tool via
   `os.system(cmd & )` (backgrounded). Tools: filetype histogram (`find|sed|sort|uniq`), `cloc`,
   `clamscan`, find `.git` repos, find dotfiles, `bandit`, `nsp`, `eslint`.
2. **`FILE_CHECKS`** — `(name, filename_regex, fn, arg)`. If the filename matches, run `fn`. Used to: record
   `.exe`/`.h5`/`.pkl`/`.pt`/`secret` files, run `shellcheck` on `*.sh`, run `safety` on `requirements.txt`.
3. **`LINE_REGEX_CHECKS`** — the bulk (**554 entries**). Tuple
   `(name, compiled_regex, [file_exts]?, [exclusion_regexes]?, fmt?)`. Applied to every line of every
   non-skipped file (subject to the ext filter). On match, unless an exclusion regex also matches, write a
   line formatted by `fmt` (default `{fname}:{line_num}:{g0}`; capture groups `g1..g3` available).
4. **`LINE_CUSTOM_CHECKS`** — `(name, fn, ...)`. `fn(line)` returns `(text, score)` tuples; output goes to
   `crit_<name>.txt` with a zero-padded score. **Currently empty** (extension point only).
5. **`GLOBAL_POST_CHECKS`** — run after the walk: sort dataflow source/sink files, generate dataflow
   "bugs", stamp end time.

Plus a **dynamic per-file rule**: for C-family files, each name in `BannedFunctions` (~130 unsafe
Win32/CRT functions) becomes an on-the-fly regex `\W<fn>\s*\(.{0,99}$` → `banned_<fn>.txt`.

## A.3 File selection

- Walk root is **`os.path.abspath(".")` — the current working directory**, *not* an argument. (The single
  positional argument is the **output** directory.) To scan a target you must `cd` into it first.
- **`SKIP_DIRS`** (regex on full path): `/External/`, `/Samples/`, `/NuGet/`, `/i18n/`, `/li8n/`,
  `/node_modules/`, `/packages/`, `(?i)/test/`, `/third_party/`, `/vendor/`, `/.svn/`, `/.git/`, `example`.
- **`SKIP_EXTS`**: `.DS_Store .css .deps.json .dll .eot .exe .gif .ico .jar .jpg .min.js .mov .mp4 .png
  .svg .tif .tiff .ttf .woff .zip salt.7`.
- **Extension groups** drive per-rule filtering: `CFG_FILES, CS_FILES, C_FILES, DOTNET_FILES, GO_FILES,
  HTM_FILES, JAVA_FILES, JS_FILES, PHP_FILES, PL_FILES, PY_FILES, RUBY_FILES, APPLE_FILES,
  EXTRA_CODE_FILES`, unioned into `ALL_CODE_FILES`.

## A.4 Execution flow (`fn.do_checks`)

```
run GLOBAL_CHECKS (backgrounded shell-outs)
for each file under cwd:
    if skip_file(path): continue
    run matching FILE_CHECKS
    build applicable LINE_REGEX_CHECKS + LINE_CUSTOM_CHECKS for this file
    open file; for each line: test every applicable rule; on match (and no exclusion) write result
run GLOBAL_POST_CHECKS
```

Output is appended (`open(..., 'a')`) **per match** — one open/write/close per finding.

## A.5 Output format

- One file per check: `<outdir>/<name>.txt`.
- Default line: `{fname}:{line_num}:{g0}` where `g0` is the full match (often truncated by a trailing
  `.{0,99}$` in the rule). Custom `fmt` can also reference `{g1}{g2}{g3}` capture groups.
- No dedup except the dataflow post-pass (`sort | uniq`).

## A.6 CLI flags

| Flag | Meaning |
|------|---------|
| *(positional, last arg)* | output directory (created if missing) |
| `-a` | scan **all** files incl. binaries; also implies `-ns` + `-sa` |
| `-c <regex>` | only run checks whose **name** matches the regex |
| `-p` | print progress (per-file + tool names) |
| `-v`/`-vv`/`-vvv` | increasing verbosity (only `-vvv` prints per-file scan lines) |
| `-ns` | no-skip: don't skip the SKIP_DIRS/SKIP_EXTS |
| `-sa` | apply all checks to all files (ignore per-rule ext filters) |
| `-sc` | apply all checks to all **code** files (`ALL_CODE_FILES`) |

## A.7 The "dataflow" feature (`df_*`)

Rules named `df_<lang>_sources` / `df_<lang>_sinks` tag source-like and sink-like lines into
`<df>_sources.txt` / `<df>_sinks.txt`. Post-pass `gen_df_bugs` sorts each, then walks both lists pairing a
source with a nearby sink **in the same file within 1000 lines**, emitting
`file:line:SCORE:<distance>` to `<df>_issues.txt`. It is a crude intra-file source→sink *proximity*
heuristic — **not** real taint tracking, and the merge loop is buggy (see C.2).

---

# Part B — Optimised v2 design

## B.0 Goals & non-goals

**Preserve (the things that make cq useful):**
- High recall, expert-triage philosophy; "no explanation needed" is fine but metadata is added for tooling.
- The grep/editor-friendly `path:line:text`, one-file-per-check output contract (default mode).
- Zero/low config; works on partial code; language-agnostic; fast startup.
- The full rule corpus (all 554 line rules + file/global checks), behaviour-compatible by default.

**Improve:**
- **Speed**: replace O(files × lines × rules) pure-Python matching with a prefiltered, parallel scan.
- **Correctness/robustness**: explicit target path, real arg parsing, no silent `except:`, buffered output.
- **Safety**: no shell interpolation of untrusted paths.
- **Maintainability**: rules in external data files with metadata; tests; explicit taxonomy.
- **Integration**: JSON + SARIF output in addition to text.

**Non-goals:** real dataflow/taint analysis, AST parsing, auto-fix. (The proximity `df` heuristic is kept
but clearly labelled low-confidence.)

## B.1 Language & engine: Rust

Chosen: **Rust**, producing a single static binary. Rationale:
- The `regex` crate gives **linear-time** matching and, crucially, **`RegexSet`** — compile all N rule
  regexes into one automaton and learn *which subset* matched a line in a single pass. This is the core
  optimisation that kills the O(lines × rules) cost.
- The **`ignore`** crate (the engine behind ripgrep) gives a **parallel, `.gitignore`-aware directory
  walker** with fast binary detection — directly replaces `os.walk` + skip lists.
- **`rayon`** for data-parallel file scanning across cores.
- **`memchr`/`bstr`** for fast line splitting and lossy UTF-8 handling on arbitrary bytes.
- **`serde`/`serde_json`** for JSON and SARIF; **`clap`** for the CLI.

### B.1.1 Backreferences — the one engine constraint (must-read)

The original uses the PyPI `regex` module, which supports **backreferences**. Rust's `regex` crate (like
Go's RE2) does **not**. Exactly **5 rules use backreferences** (`\2`, `\3`):
`c_cpy_sizeof_src1, _src2, _src3, _src4, _src5` — they match `strcpy`/`strncpy`/… where the size argument
references the *source* buffer (a classic off-by-one/overflow tell).

**Strategy:** two-tier engine.
- **Tier 1 (default, ~99% of rules):** `regex::RegexSet` over all backreference-free rules → one pass per
  line, returns matching rule indices; then run only those rules with capture (`regex::Regex`) to extract
  `g0..g3`.
- **Tier 2 (the handful needing backrefs):** the **`fancy-regex`** crate (backtracking, supports
  backreferences/look-around). These run only on files matching their ext filter (C-family), so the slow
  engine touches few files.

Only Tier-1 rules can join the shared `RegexSet` prefilter; Tier-2 rules can't, so they are run individually
against the (few) files matching their language filter. Keeping Tier 2 minimal therefore keeps the fast path
maximal — which is why tier assignment is **detected, not hand-tagged** (below).

**How the tier is chosen — compile-probe at load time (dynamic):**
The split is performed automatically when rules are loaded, by letting *the compiler itself* be the detector
rather than scanning pattern text for `\1`–`\9` (which is fragile: a `\2` may be an octal escape or sit in a
character class, and look-around — also unsupported by Tier 1 — would be missed by a backref scan):

```
for each rule at load:
    match regex::Regex::new(pattern):          # try Tier 1 (RE2-style, fast)
        Ok(re)  => Tier 1 (add to the RegexSet bucket)
        Err(_)  => match fancy_regex::Regex::new(pattern):   # try Tier 2 (backtracking)
            Ok(re) => Tier 2
            Err(e) => load error — genuinely broken rule (surfaced, not silently dropped)
```

The `regex` crate refuses to compile any pattern using backreferences or look-around (returning a specific
"not supported" error), so an attempted Tier-1 compile cleanly routes exactly those rules — and only those —
to `fancy-regex`. Anything that compiles in Tier 1 provably has no backrefs; anything that fails *both* tiers
is a real authoring bug and becomes a **load error** (per the C.2 "don't silently swallow" goals), not a
dropped rule. Probing is one-time at startup (~560 patterns, negligible) and the result is cached on each
rule. For the current corpus this routes the 5 `c_cpy_sizeof_src*` rules to Tier 2 with no human tagging, and
any future backref/look-around rule is handled automatically.

The optional per-rule `engine` field (B.3) is therefore an **override/pin, not the source of truth** — it
defaults to `auto` (= compile-probe). Setting `engine = "set"` asserts "must stay fast-path": if the probe
disagrees it is a load error, catching a regression where a backref is accidentally introduced into a rule
meant for the prefilter. `engine = "fancy"` force-pins to Tier 2 even where RE2 would compile.

This keeps full behavioural fidelity *and* speed. (If a pure-RE2 build is ever wanted, the 5 backref rules
can be rewritten to non-backref approximations — noted in C.3 as modification candidates.)

## B.2 Architecture

```
cq2/
├── src/
│   ├── main.rs          # CLI (clap), orchestration
│   ├── config.rs        # resolved run config (target, outdir, filters, format)
│   ├── rules/
│   │   ├── mod.rs        # Rule, RuleSet, severity/category enums, loader
│   │   ├── compiled.rs   # RegexSet build + per-ext rule bucketing + fancy-regex tier
│   │   └── builtin/      # embedded default rule files (TOML), compiled in via include_str!
│   ├── walk.rs          # ignore-crate walker + skip config + binary policy
│   ├── scan.rs          # per-file line scan: prefilter -> match -> finding
│   ├── finding.rs       # Finding struct (rule id, path, line, col, text, groups)
│   ├── output/
│   │   ├── text.rs      # one-file-per-check, path:line:text (default, behaviour-compatible)
│   │   ├── json.rs      # JSON lines / array
│   │   └── sarif.rs     # SARIF 2.1.0
│   ├── filecheck.rs     # filename-matched checks (existence list, external tools)
│   ├── tools.rs         # safe external-tool runner (no shell), opt-in
│   └── dataflow.rs      # df_* proximity pass (clearly low-confidence)
├── rules/               # shippable rule corpus (TOML), also embedded
└── tests/               # corpus regression + golden-output tests
```

### B.2.1 Scan pipeline

```
resolve config (target dir, outdir, format, filters)
load rules -> partition by {ext filter} and {tier}; build a RegexSet per ext-bucket
walk(target) in parallel (ignore crate, skip rules, binary policy)
  per file:
    run filename FILE_CHECKS
    pick the RegexSet for this file's language bucket (+ universal bucket + banned-fn set for C)
    read file as bytes; iterate lines:
       set.matches(line) -> candidate rule indices         # ONE automaton pass
       for each candidate: run capturing regex, apply exclusions, format -> Finding
    run tier-2 (fancy-regex) rules applicable to this file
  collect findings (per-thread buffers, merged)
write outputs (text/json/sarif); run post passes (dataflow); print summary
```

Per-thread, per-check buffered writers (flush once) replace per-match `open(append)`.

## B.3 Rule schema (external, with metadata)

Rules ship as **TOML** (human-diffable, comment-friendly), embedded into the binary at build time and
overridable via `--rules <dir>`. Each rule:

```toml
[[rule]]
id            = "cmdi_system_noempty"      # stable, unique (dedup enforced at load)
category      = "command_injection"        # taxonomy (was the name prefix)
severity      = "high"                      # info | low | medium | high | critical
confidence    = "low"                       # how noisy: low (grep-bait) .. high
engine        = "auto"                       # OPTIONAL override; default "auto" = compile-probe (see B.1.1)
                                             #   "set" pins fast-path (load error if it needs backrefs);
                                             #   "fancy" force-pins to the backtracking engine
pattern       = '''\Wsystem\([^)].{0,99}$'''
languages     = ["c", "cpp", "go", "..."]   # maps to ext groups; empty = all files
exclude       = ['''^\s*//''']               # optional exclusion regexes
format        = "{path}:{line}:{g0}"        # optional; default shown
cwe           = ["CWE-78"]                   # optional
description   = "Call to system() with a non-empty argument"   # optional, for JSON/SARIF
references    = []                            # optional URLs
tags          = ["deprecated?"]               # optional; e.g. flag curation candidates
```

- **`category`** is derived from the original name prefix (`cred_`→`secret`, `cmdi_`→`command_injection`,
  `sqli_`→`sql_injection`, `df_`→`dataflow`, `c_`→`memory_safety`, `dotnet_`/`php_`/`go_`/…→language buckets,
  `ver_`→`version_banner`, `comment_`/`todo_`→`comment`, `routing_`→`routing`, `crypto_`/`rand_`/`ssl_`→
  `crypto`, etc.). Full mapping table generated during migration (Part C).
- **`severity`/`confidence`** are *new* metadata, seeded by category + a curated review. They drive
  `--min-severity`/`--min-confidence` filters and SARIF levels but **do not change default recall**.
- **`engine`** is optional and almost always omitted. Tier (fast `RegexSet` vs `fancy-regex`) is detected by
  compile-probe at load (B.1.1); the field only **overrides/pins** that decision.
- Duplicate `id`s are a **load-time error** (the original silently merged 12 duplicates; v2 renames them with
  numeric suffixes — see C.1).

## B.4 CLI (clap)

```
cq [OPTIONS] <TARGET>

Arguments:
  <TARGET>                 directory (or file) to scan        # FIX: was cwd-only

Options:
  -o, --out <DIR>          output directory (default: ./cq-out)
  -f, --format <FMTS>      comma list: text,json,sarif         (default: text)
  -c, --checks <REGEX>     only rules whose id matches REGEX    (== old -c)
      --category <LIST>    only these categories
      --min-severity <S>   drop findings below severity
      --min-confidence <C> drop findings below confidence
      --scan-all-files     apply every rule to every file      (== old -sa)
      --scan-all-code      apply every rule to all code files  (== old -sc)
      --no-skip            don't apply skip dirs/exts           (== old -ns)
      --all                scan binaries too; implies the above (== old -a)
      --no-gitignore       don't honour .gitignore (honoured by default — NEW)
      --rules <DIR>        load/override rules from dir
      --tools              ENABLE external-tool global checks   (OFF by default — was always on)
  -j, --jobs <N>           parallelism (default: all cores)
  -p, --progress           progress output
  -q, --quiet / -v...      verbosity
```

Flag parity with the original is preserved (`-c`, `-sa`, `-sc`, `-ns`, `-a`, `-p`); the breaking, deliberate
changes are: **explicit `<TARGET>`**, **separate `-o/--out`**, **external tools opt-in**, **.gitignore on by
default**. These are documented in the README migration note.

## B.5 Output formats

- **`text`** (default, behaviour-compatible): `<outdir>/<rule_id>.txt`, lines `path:line:matched`. Optional
  `--dedup` to sort/uniq each file (off by default to preserve original semantics). A `_summary.txt` with
  per-rule and per-category counts and start/end timestamps (replaces `basic_start_time`/`basic_path`).
- **`json`**: one record per finding `{rule, category, severity, confidence, path, line, col, match,
  groups, cwe}` — JSONL or a single array (`--json-array`).
- **`sarif`**: SARIF 2.1.0 with one `reportingDescriptor` per rule (carrying description/CWE/help URIs) and
  `result.level` mapped from severity. Lets findings load into GitHub code scanning, VS Code SARIF viewer, etc.

## B.6 External tools & file checks (safety)

### B.6.0 What the original lumps together

The original's "tools" span **three distinct kinds**, all dispatched through `os.system()`:

1. **Global third-party tools** (`GLOBAL_CHECKS`): `cloc`, `bandit`, `clamscan`, `nsp`, `eslint` — run once
   over the whole tree, **backgrounded with `&`**, output **shell-redirected** (`>> '{out}'`), errors
   **silenced** (`2>/dev/null`). Always on.
2. **Inventory shell one-liners** (also in `GLOBAL_CHECKS`): `tool_extensions` (`find|grep|sed` ext
   histogram), `tool_git_repos`, `tool_dot_files` — not third-party tools at all, just shell pipelines.
3. **Per-file tools** (`FILE_CHECKS`): `shellcheck` on `*.sh`, `safety` on `requirements.txt` — run
   synchronously per matching file, with **the file path interpolated into the shell string**
   (`shellcheck "{fname}" >> "{out}"`) → arbitrary command execution on a hostile filename (C.2).

Two more `GLOBAL_CHECKS` entries (`basic_start_time`, `basic_path`) and one `GLOBAL_POST_CHECKS`
(`basic_end_time`) are **timing/path stamps**, not tools — they live in the global table only by accident.

### B.6.1 bcq design

Guiding principle: **the regex corpus is the product; external tools are an optional, bounded add-on.**

- **Opt-in.** Off by default behind `--tools`. `--tools cloc,bandit` selects a subset; `--tools all` enables
  every available tool. A default scan stays hermetic and fast (no `clamscan -r` over the tree, no network).
- **No shell — argv vectors.** Every tool runs via `std::process::Command` as `program + [arg, …]` with
  separate, un-interpreted arguments. Target dir and file paths are passed as **argument values**, never
  concatenated into a command line → the injection class is eliminated (a malicious filename is just a
  string argument).
- **Output captured in Rust**, not shell-redirected. bcq reads child stdout/stderr, writes `tool_<id>.txt`
  itself, and knows the exit status. Tools with machine-readable output (e.g. bandit's `path:line:` template)
  can be parsed by a per-tool `parser` into the normal Finding model → flow into JSON/SARIF.
- **Managed & joined — no detached `&`.** Tools run in a bounded pool but bcq **waits** for them; nothing
  consuming their output runs until they finish, and bcq never exits leaving orphans. Per-tool progress under
  `-p`.
- **Availability detection.** Each tool is checked on `PATH` (or `ENOENT` handled on spawn); a missing tool
  is **reported** (`tool 'bandit' not found — skipping`), never silently empty. `--tools` prints a preflight
  summary of what's available.
- **Inventory one-liners reimplemented natively.** The extension histogram, `.git` locations and dotfile
  list are produced from the walker bcq already runs — no `find`/`grep`/`sed` subprocess, cross-platform
  (incl. Windows). No external dependency, so they are cheap built-ins (not gated behind `--tools`). The
  `basic_*` stamps fold into the run `_summary` (start/end time, scanned root).
- **Per-file tools batched.** Matching paths are collected during the walk and the tool is invoked once (or
  in bounded batches) with the file list as argv, rather than one process per file.
- **Trust posture is the reason for opt-in (documented).** Some tools execute repo-controlled code: `eslint`
  loads the project's `.eslintrc` + plugins (arbitrary code execution); `safety` parses requirements and
  contacts a vulnerability DB (network egress). Running them over hostile code is itself a risk, so `--tools`
  is an explicit, informed choice; each descriptor carries a `trust` field surfacing this.
- **Deprecations.** `nsp` is EOL → `npm audit` / `osv-scanner`; `clamav` retained but clearly optional
  (orthogonal AV scan). (C.5.)

### B.6.2 Declarative tool descriptor (replaces raw shell strings)

Tools are defined structurally in `rules/tools.toml`, not as shell strings:

```toml
[[tool]]
id        = "cloc"
program   = "cloc"
args      = ["--progress-rate=0", "{target}"]   # typed placeholders: {target}, {file}, {files}
scope     = "global"                              # "global" | { per_file = "*.sh" }
parser    = "raw"                                 # "raw" | "bandit" | …  (normalize → findings)
enabled   = false                                 # opt-in
trust     = "executes-external-binary"            # …| "runs-repo-config" | "network-egress"
```

Placeholders are substituted as **separate argv elements** (`{file}`/`{files}` expand to one/many path
args), never into a string. Users add `semgrep`/`gitleaks`/`osv-scanner` declaratively without code changes.

### B.6.3 File checks (non-tool)

`FILE_CHECKS` that merely record a matching path (`.exe`, `.pkl`, `.pt`, `.h5`, `secret` in name) become
zero-dependency **built-in filename rules** (`rules/file_checks.toml`, `kind = "record"`), always available.
Only the `kind = "tool"` file checks (`shellcheck`, `safety`) are gated behind `--tools`.

### Net effect

| Concern | Original | bcq |
|---|---|---|
| When | always on | opt-in `--tools` |
| Invocation | `os.system` (full shell) | argv vector, no shell |
| Path injection | **yes** (path in shell string) | impossible (path is an arg) |
| Sync | detached `&`, racy | joined, managed pool |
| Missing tool | silent (`2>/dev/null`) | reported + preflight |
| Inventory (`find`/`sed`) | shell subprocess | native walker (cross-platform) |
| Output | shell `>>` redirect | captured; optional normalize → JSON/SARIF |
| Extensibility | edit Python | declarative `tools.toml` |

## B.7 Dataflow pass

Kept as an explicitly **low-confidence proximity heuristic** (`category = "dataflow"`,
`confidence = "low"`). Reimplemented correctly: group source/sink findings **by file**, sort by **numeric
line**, and for each source emit the nearest following sink within a configurable window
(`--df-window`, default 1000 lines) with the line distance as a score. This fixes the original's
string-(not numeric-)comparison merge bug (C.2) without pretending to be taint analysis.

## B.8 Performance targets & testing

- **Target:** ≥10× throughput vs the Python original on a multi-core box for a large mixed-language tree,
  driven by RegexSet prefiltering + `rayon` + buffered IO. (Validate with a benchmark corpus in CI.)
- **Tests:**
  - *Rule compilation*: every shipped rule compiles in its declared engine; ids unique; ext groups valid.
  - *Golden corpus*: a fixtures tree with planted findings; assert each rule fires where expected and the
    text output is byte-stable.
  - *Differential*: run original `cq.py` and `cq2` over the same fixtures; diff findings to confirm parity
    (modulo the documented intentional changes and the curated-rule changes).
  - *Fuzz*: feed random/binary bytes to the line scanner; must not panic.

## B.9 Phased plan

1. **Skeleton + walk + text output** (clap, ignore-walker, RegexSet for one category) — end-to-end on a tiny
   rule set, behaviour-compatible text output.
2. **Rule loader + full corpus migration** (TOML, metadata, dedup, malformed-regex fixes, fancy-regex tier).
3. **JSON + SARIF writers; filters (severity/confidence/category/checks).**
4. **File checks + opt-in safe external tools.**
5. **Dataflow proximity pass (corrected).**
6. **Benchmarks, differential tests, docs/README + migration guide.**

---

# Part C — Migration of the rule corpus

## C.0 Where the rules live (handover note)

**This spec does not embed the literal rule patterns.** It defines the rule *schema* (B.3), the *counts and
categories* (below), and the duplicate/malformed/backref *inventories* (C.1–C.4), but the 554 regexes
themselves are **not reproduced here**. Until the migration produces the canonical TOML, the authoritative
source of the actual patterns is the **original source**:

- **`cq.py`** — `LINE_REGEX_CHECKS` (554), `FILE_CHECKS` (9), `GLOBAL_CHECKS` (9), `GLOBAL_POST_CHECKS` (3),
  `BannedFunctions` (~130), the `SKIP_DIRS`/`SKIP_EXTS` lists, and the extension groups.
- **`fn.py`** — the dispatch/exclusion/format semantics those rules depend on.

**A complete handover therefore = `SPEC.md` + `cq.py` + `fn.py`.** The migration step (Phase 2 / B.9) is a
one-shot script that reads the tables out of `cq.py` and emits the canonical, metadata-annotated
`rules/*.toml` (B.3); from that point the TOML files become the single source of truth and `cq.py` is
retired as a rule source. The script must round-trip-verify: every ported rule's pattern compiles in its
detected tier (B.1.1), ids are unique after duplicate-suffixing (C.1), and the malformed regexes are fixed
(C.3).

The corpus is the asset; the engine is replaceable. **All checks are ported.** Counts extracted from source:

Counts below are the **verified** list lengths from importing `cq.py` (authoritative); an earlier text-grep
estimate of 554 line rules included two false matches inside nested exclusion tuples.

| Table | Count | Notes |
|-------|------:|-------|
| `LINE_REGEX_CHECKS` | **552** | the bulk; 12 duplicate names → 15 renames (C.1) |
| `FILE_CHECKS` | 9 | filename-matched; 7 `record` (→ built-in filename rules) + 2 tools (shellcheck, safety) |
| `GLOBAL_CHECKS` | 10 | = 2 timing/path stamps + 3 inventory one-liners + 5 third-party tools (B.6.0) |
| `GLOBAL_POST_CHECKS` | 3 | sort df, gen df bugs, end-time stamp |
| `LINE_CUSTOM_CHECKS` | 0 | extension point only |
| `BannedFunctions` | 146 | expand to `banned_<fn>` C-file rules |

After migration these became: **552 line rules** across 27 category TOMLs, **7 record** filename rules,
**7 structured tool descriptors** (5 global + 2 per-file, unified), **3 native-inventory** entries, and
**3 summary stamps** — every original `GLOBAL_CHECKS`/`FILE_CHECKS` id accounted for (asserted by the
extractor).

**Line rules by category (top prefixes):** `cred` 146, `dotnet` 45, `sqli` 36, `php` 31, `c` 30, `ruby` 30,
`cmdi` 24, `df` 21, `go` 17, `routing` 16, `ver` 15, `py` 12, `comment` 10, `str` 9, `web` 9, `rand` 8,
`ssl` 8, `ml` 7, then a long tail of singletons (`apple`, `crypto`, `todo`, `unreal`, `win`, `mongodb`,
`rootpwd`, `workzeug`, …). Each prefix maps to a v2 `category` (B.3); the credential family (146 rules,
mostly hash-format and provider-key signatures) becomes `category = "secret"` with sub-tags.

## C.1 Duplicate rule names (12) — must be disambiguated

The original appends multiple rules to the same output file; v2 requires unique ids, so these get numeric
suffixes (`_1`, `_2`, …), preserving all patterns:

```
cred_access_token (x2), cred_hash_AIX (x2), cred_password_equals (x2),
df_dotnet_sinks (x3), df_dotnet_sources (x2), df_java_sinks (x3), df_java_sources (x3),
df_py_sources (x2), ruby_cmdi_backtick (x2), ruby_cmdi_percent_x (x2),
ruby_cmdi_popen (x2), ruby_cmdi_spawn (x2)
```

## C.2 Bugs in the original to NOT reproduce

- **Scan root = cwd**, not an argument → v2 takes an explicit `<TARGET>`.
- **Shell injection**: filenames interpolated into `os.system` strings (`file_run_tool`, shellcheck/safety,
  the `find|sed` histogram) → v2 uses argv-vector `Command`, no shell.
- **Backgrounded global tools** (`os.system(... &)`) race the post-pass and interleave output → v2 runs them
  synchronously (and opt-in), capturing stdout per tool.
- **Blanket `except:`** swallows all errors (file read, regex, write) → v2 surfaces errors (counted, with
  `-v` detail) and continues.
- **Hand-rolled arg parsing**: `-c`'s `i += 1` does not skip in a Python `for` loop; the "last arg = outdir"
  rule can swallow `-c`'s value → v2 uses `clap`.
- **`is_binary()` is broken** (`bytes.find()` returns -1 when absent, which is truthy → always True); it is
  unused anyway → v2 uses the `ignore`/content-type binary check.
- **Per-match `open(append)`** → buffered per-rule writers.
- **`df` merge compares whole strings, not numeric line numbers** (despite the comment) → corrected (B.7).

## C.3 Malformed-regex fixes (confirmed in source)

- `cred_CAPS_secret` — `[A-Z0-9]{1..99}_SECRET…`: **`{1..99}` is not a valid quantifier** (likely intended
  `{1,99}`). As written it can only match the literal range oddly/never as intended. **Fix to `{1,99}`.**
- `ssl_disable_python4` — `rejectUnauthorized.{99}[Ff]alse…`: **`.{99}` means *exactly* 99 chars**, almost
  certainly intended `.{0,99}`. **Fix to `.{0,99}`.**

## C.4 Backreference rules (engine tier-2)

`c_cpy_sizeof_src1..5` use backreferences (`\2`, `\3`) → assigned `engine = "fancy"` (B.1.1). No behaviour
change. Optional future modification: rewrite as non-backref approximations if a pure-RE2 build is desired.

## C.5 Curation candidates (flagged, not removed — maintainer decides)

Per the brief, the corpus is ported in full; the following are **noted** as high-noise or low-value so the
maintainer can choose to drop, downgrade-confidence, or tighten them. None are removed without sign-off.

**Extremely broad / likely very noisy (recommend `confidence = "low"`, consider gating behind a `--noisy`
profile):**
- `paths` (`"…/…"` any quoted path), `insecure_url2` / `secure_url` / `insecure_url` (any http/https URL),
  `str_interp_dollar` / `str_interp_brace` (any interpolated string), `file_dot` (`File.` anything),
  `cred_base64` (any line mentioning `base64`), `crypto_algorithm_name` (any crypto algo name),
  `comment_todos` (all TODO/FIXME/XXX), `cmdi_options` / `cmdi_command` (any quoted shell-ish token).
- Hash-format family `cred_hash_*` (~80 rules) matches many benign hex blobs; mitigated by `HASH_EXCLUSIONS`
  but still high false-positive. Keep, but `confidence = "low"` and group under `secret/hash-format`.
- Routing rules `routing_node_get/post/put`, `ruby_route_*` (`get `/`post `) match very common method names.

**Redundant pairs to consider merging** (same intent, near-identical patterns):
- `dotnet_sqlClient` vs `dotnet_sqlclient`; `dotnet_sqlCmd` vs `dotnet_sqlcommand` (case-variant duplicates).
- `crypto_b64` vs `crypto_b64_2` (identical pattern).
- `cmdi_exec` / `cmdi_exec2`; `str_dot_net` / `str_dot_net2`.

**Possibly obsolete tooling:** `tool_nsp` (`nsp` is deprecated/EOL → replace with `npm audit`/`osv-scanner`);
`tool_clamav` (AV scan is orthogonal to SAST — keep but clearly optional under `--tools`).

> All curation actions above are **proposals**. Default v2 behaviour ships the full corpus so output parity
> with the original is preserved unless the maintainer opts into curation.

---

## Appendix — minimal viable parity checklist

A v2 build is "behaviour-compatible" when, for a fixtures tree, default `text` output reproduces the
original's findings for every ported rule (allowing for: the 12 renamed duplicates, the 2 malformed-regex
fixes, the explicit-target/output-dir change, and tools being opt-in). Differential test in B.8 enforces it.
