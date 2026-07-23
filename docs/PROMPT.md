# rcq — development kickoff prompt

> **Archived — historical document.** This is the prompt that kicked off rcq's
> development with Claude Code, preserved verbatim for provenance (it is cited
> by [`decisions.md`](decisions.md)). Its instructions are long since carried
> out and in places superseded — e.g. the "exactly 5" Tier-2 claim (see
> [`differences-from-cq.md`](differences-from-cq.md)) — and its `../cq/SPEC.md`
> references describe where the spec lived at build time; the spec is now
> archived in this repo as [`SPEC.md`](SPEC.md). Do not follow this prompt;
> nothing current cites it as a contract.

> Paste this into a fresh session working in the `rcq/` repo. It is self-contained but points at the
> authoritative references in the sibling `../cq/` directory.

## Mission

Build **rcq** ("Rust CQ"): an optimised, from-scratch reimplementation of the `cq` security code-scanner.
`cq` is a high-recall, regex-driven SAST aid for human security reviewers — it surfaces *every point of
interest* (accepting false positives) as `path:line:matched_text` so a reviewer can grep/triage/jump to it.
rcq must preserve that philosophy and the full rule corpus while being dramatically faster, safer, and more
maintainable.

## Authoritative references (read these first)

- **`../cq/SPEC.md`** — the full design & extraction spec. **This is the contract.** Read all three parts:
  Part A (what the original does), Part B (the rcq design you are implementing), Part C (migration notes,
  bugs-not-to-reproduce, curation candidates).
- **`../cq/cq.py`, `../cq/fn.py`** — the original implementation. Use as ground truth for exact behaviour
  (dispatch order, exclusion logic, output formatting, dataflow pass).
- **`./rules/*.toml`, `./config/defaults.toml`** — the rule corpus, **already extracted and verified**
  (552 line rules round-trip-checked against the original, 0 mismatches). These are rcq's source of truth
  for rules; do **not** re-derive from cq.py.
- **`./scripts/extract_rules.py`** — the one-shot migrator that produced the TOML (kept for provenance/
  re-runs; not part of the runtime).

## Language & key decisions (locked — see SPEC.md)

- **Rust**, single static binary. Crates: `regex` (+ `RegexSet`), `fancy-regex` (backref/look-around tier),
  `ignore` (parallel gitignore-aware walk), `rayon`, `bstr`/`memchr`, `clap`, `serde`/`serde_json`, `toml`.
- **Two-tier regex engine with compile-probe** (SPEC B.1.1): try `regex::Regex::new`; on failure fall back
  to `fancy-regex`; failing both is a load error. Only Tier-1 rules join the shared `RegexSet` prefilter.
  Tier is **detected at load, not hand-tagged**; the `engine` field is an optional override. For this corpus
  exactly 5 rules (`c_cpy_sizeof_src1..5`) need Tier 2.
- **Output**: `text` (default, behaviour-compatible: one `<id>.txt` per rule, `path:line:match`), plus
  `json` and `sarif`. `--format text,json,sarif`.
- **Corpus**: ship all rules; metadata (severity/confidence/category/cwe/tags) is seed-only and must not
  change default recall.

## Rule schema (as found in ./rules/*.toml)

```toml
[[rule]]
id         = "cmdi_system_noempty"     # unique (dups already suffixed _1/_2…)
category   = "command_injection"
severity   = "high"                     # info|low|medium|high|critical (seed)
confidence = "low"                      # info|low|medium|high (seed)
pattern    = '''\Wsystem\([^)].{0,99}$'''   # literal string; copy verbatim into the engine
extensions = [".c", ".h"]               # OPTIONAL; lowercase str.endswith tokens; absent = all files
lang_label = "C_FILES"                  # OPTIONAL; provenance label only
exclude    = ['''^\s*//''']             # OPTIONAL; skip match if any exclusion regex also matches the line
format     = "{path}:{line}:{g0}"       # OPTIONAL; default is this. groups {g0}(full match) {g1}{g2}{g3}
cwe        = ["CWE-78"]                  # OPTIONAL
tags       = ["noisy-candidate"]         # OPTIONAL; e.g. fixed-regex:…, noisy-candidate, string-filter-normalised
# engine: omitted on purpose -> auto compile-probe
```

`config/defaults.toml` holds `[skip].dirs`/`[skip].exts` (regexes on the path), `[extension_groups]`
(the named ext sets), and `[banned_functions].c_family` (~146 names → generate `banned_<fn>` rules for
C-family files with pattern `\W<fn>\s*\(.{0,99}$`).

`rules/file_checks.toml` holds the zero-dependency filename rules (`kind = "record"`, always on).
`rules/tools.toml` holds **structured, already-de-shelled** external-tool descriptors
(`[[tool]]`: `program` + `args` argv vector with `{target}`/`{file}`/`{files}` placeholders, `scope`,
`glob`, `parser`, `enabled=false`, `trust`) plus a `[[inventory]]` section for the 3 checks rcq computes
natively from the walker (extension histogram, `.git` dirs, dotfiles — no subprocess). Run tools via
`std::process::Command` with the argv vector, never a shell string; gate behind `--tools` (off by default).
See SPEC.md B.6 for the full design (capture output, join — no detached `&`, availability preflight, trust
posture). Each entry keeps `orig_command` for provenance only.

## Behaviour rules to honour (and bugs NOT to reproduce — SPEC C.2)

- Scan an **explicit `<TARGET>`** dir/file; write to **`-o/--out`** (default `./rcq-out`). (Original wrongly
  scanned cwd and used the positional arg as the output dir.)
- `.gitignore` honoured by default (`--no-gitignore` to disable). Apply `[skip]` dirs/exts unless `--no-skip`.
- Per-rule extension filter via `str.lower().endswith(token)`; `--scan-all-code` / `--scan-all-files`
  override it; `--all` also scans binaries.
- Exclusion semantics: a finding is suppressed if the line matches the rule **and** any `exclude` regex.
- Output writers are **buffered** (per-rule), flushed once — not reopened per match.
- No blanket error-swallowing: count and (with `-v`) report read/compile/write errors; keep going.
- No shell interpolation of paths anywhere.
- Dataflow (`dataflow` category / `df_*`): keep as an explicit low-confidence **proximity** pass; group by
  file, sort by **numeric** line, pair each source with the nearest following sink within `--df-window`
  (default 1000). Do not replicate the original's string-comparison merge bug.

## Suggested build order (SPEC B.9)

1. **Skeleton**: clap CLI, `ignore` walker honouring `config/defaults.toml` skip lists, read one category's
   rules, single-threaded line scan, text output. Get end-to-end on a tiny fixture.
2. **Rule engine**: TOML loader → compile-probe tiering → per-extension `RegexSet` buckets + capturing
   regexes + Tier-2 list; banned-function rule generation; exclusion handling; `--checks`/`--category`/
   `--min-severity`/`--min-confidence` filters. Load the full corpus.
3. **Parallelism**: `rayon` over the walk; per-thread finding buffers; merge & write.
4. **Outputs**: JSON + SARIF (one reportingDescriptor per rule; level from severity).
5. **File checks + opt-in safe tools** (`--tools`).
6. **Dataflow proximity pass** (corrected).
7. **Tests & bench**: rule-compilation test (all rules compile in detected tier; ids unique); golden-corpus
   fixtures with planted findings; **differential test vs `../cq/cq.py`** over fixtures to confirm parity
   (modulo the documented intentional changes: explicit target/out, 15 renamed dup ids, 2 regex fixes,
   tools opt-in); fuzz the line scanner on binary/garbage input (must not panic); throughput benchmark
   (target ≥10× the Python original on a large mixed tree).

## Definition of done (MVP)

`rcq <dir>` scans with the full corpus, writes behaviour-compatible `text` output plus `--format json,sarif`,
runs multi-core, every shipped rule compiles in its auto-detected tier, the differential test passes within
documented deltas, and `--help` documents the flag set (`-o`, `-f`, `-c`, `--category`, `--min-severity`,
`--min-confidence`, `--scan-all-code`, `--scan-all-files`, `--no-skip`, `--all`, `--no-gitignore`, `--rules`,
`--tools`, `-j`, `-p`, `-q/-v`).

## First action

Read `../cq/SPEC.md` end to end, skim `../cq/cq.py`/`../cq/fn.py` for the dispatch/format/dataflow details,
confirm the `./rules` + `./config` layout, then propose the `Cargo.toml` + module skeleton (Part B.2) and
start at build step 1.
