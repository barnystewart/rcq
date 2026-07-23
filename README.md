# rcq — Rust CQ

A from-scratch, optimised reimplementation of Chris Anley's
[`cq`](https://github.com/chris-anley/cq) security code-scanner: a
**high-recall, regex-driven SAST aid for human reviewers**. It
surfaces *every point of interest* as `path:line:matched_text` (accepting false
positives) so an expert can grep/triage/jump to it — the same philosophy and the
**full rule corpus** as the original, but dramatically faster, safer, and
testable.

- **Rust**, single static binary.
- **Two-tier regex engine** with compile-probe tiering: ~680 rules on the fast
  linear [`regex`](https://docs.rs/regex) path, the handful needing
  backreferences/look-around on [`fancy-regex`](https://docs.rs/fancy-regex) —
  the tier is *detected at load*, never hand-tagged.
- **Parallel, gitignore-aware** walk ([`ignore`](https://docs.rs/ignore) +
  [`rayon`](https://docs.rs/rayon)); buffered per-rule output.
- **~15× faster** than the Python original on a large multi-core tree
  ([benchmark](docs/performance.md)).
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
| `--project-depth <N>` | [batch mode](docs/batch-mode.md): scan each dir N levels below `<TARGET>` as a separate project (default 0 = single project) |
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
- `<group>_leads.txt` — the dataflow proximity pass (lowest-confidence; see
  `--df-window`);
- filename `record` checks (`exe_scan.txt`, `file_secret.txt`, …).

`json` → `hits.jsonl` (each record carries `kind`); `sarif` → `hits.sarif`
(2.1.0, one reportingDescriptor per rule, `level` from severity, `result.kind`
from lead/issue).

## Terminology

rcq emits two kinds of record: a **lead** is a pointer to a place that *should
be reviewed* by a human (most output); an **issue** is a policy violation where
the matched construct *is itself* the defect (e.g. a banned function). rcq
deliberately does **not** emit "findings" — aggregating hits into report
entries is context-specific and out of scope. Each atomic record is a **hit**,
classified by its rule; the `kind` field carries this in JSON and SARIF. Full
discussion in [`docs/differences-from-cq.md`](docs/differences-from-cq.md).

## Documentation

- [`docs/differences-from-cq.md`](docs/differences-from-cq.md) — terminology
  contract and every intentional behavioural delta from the original (migration
  note).
- [`docs/batch-mode.md`](docs/batch-mode.md) — scanning many projects in one
  run with `--project-depth`.
- [`docs/performance.md`](docs/performance.md) — benchmark, the chunked
  prefilter, long-line/recall behaviour.
- [`rules/README.md`](rules/README.md) — the rule corpus and authoring
  conventions.
- [`docs/testing.md`](docs/testing.md) — what each test suite covers.
- [`docs/decisions.md`](docs/decisions.md) — significant design decisions and
  their justifications.
- [`docs/delimiter-correctness.md`](docs/delimiter-correctness.md) — the
  delimiter and crypt-hash fixes, stage by stage.
- [`docs/future-work.md`](docs/future-work.md) — planned improvements.
- [`docs/SPEC.md`](docs/SPEC.md) — the original design & extraction spec
  (archived reference; generated during the analysis of the original tool).
- [`docs/PROMPT.md`](docs/PROMPT.md) — the development kickoff prompt
  (archived; provenance only).

## Tests & benchmark

```sh
cargo test                       # rule-compile, golden, fuzz, differential
python3 scripts/differential.py  # superset check vs the original (needs it cloned at ../cq; see docs/testing.md)
```

**Benchmark** (24,000-file mixed C/Py/PHP/JS tree, 24-core box):

| | wall time | vs Python |
|---|---|---|
| `cq.py` (single-threaded) | 88.5 s | 1× |
| rcq, single core | 50.2 s | 1.8× |
| **rcq, all cores** | **6.0 s** | **~15×** |

Details: [`docs/performance.md`](docs/performance.md) /
[`docs/testing.md`](docs/testing.md).

## Use of AI

This was developed using Claude Code and Fable/Opus.
