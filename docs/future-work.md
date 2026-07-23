# Future work

Planned improvements, with enough design detail that any of them can be picked
up cold. Nothing here is implemented; when an item lands, move its outcome to
the README / decision log and delete it from this file.

---

## FW1 — Clickable results for reviewers (editor navigation)

**Problem.** Reviewing output today means reading `path:line:match` from a
`.txt` file and navigating to the location by hand. A reviewer in VS Code (or
any editor) should be able to click a hit and land on the source line.

**Existing foundations.**

- `hits.sarif` already carries `startLine`/`startColumn` per result and rule
  descriptions/triage help — the VS Code *SARIF Viewer* extension provides a
  purpose-built clickable triage UI over exactly this file.
- The VS Code integrated terminal auto-linkifies `path:line:` patterns, so
  `cat`-ing the text outputs in the terminal already gives Ctrl+click
  navigation when the paths resolve from the terminal's cwd.

**Known gap.** `src/output/sarif.rs` writes `artifactLocation.uri` as the
walker-produced path: relative to the *scan invocation's* cwd, or absolute if
the target was given absolute. SARIF consumers resolve relative URIs against
the SARIF file's own location or a declared base — so click-to-open currently
works reliably only for absolute-target scans, and reports are not portable.

### Plan (in priority order)

1. **SARIF: proper URI base** *(small; do first)*
   - Emit `artifactLocation.uri` **relative to the scan target**, with
     `uriBaseId: "SRCROOT"`, and declare
     `runs[].originalUriBaseIds.SRCROOT = { "uri": "file:///<abs target>/" }`.
   - Result: the SARIF viewer resolves clicks on any machine where the tree
     exists at the recorded root, and consumers that let the user re-map
     `SRCROOT` (the VS Code extension does) work even after moving the tree.
   - Test: golden assertion that URIs are relative + base is declared;
     manual check in the VS Code SARIF Viewer.
   - Document the reviewer workflow in the README ("open `hits.sarif` with
     the SARIF Viewer extension").

2. **`-f grep`: quickfix-style format** *(small)*
   - New writer emitting one file (`hits.grep` or per-rule, TBD) of
     `path:line:col: match` — the format every editor understands (VS Code
     terminal links, Vim `:cfile`/`:grep`, Emacs compilation-mode).
   - Column data already exists on every `Hit`; the text format itself must
     stay unchanged (behaviour-compatible, no column).
   - Decide path style: default to paths as scanned, `--abs-paths` flag if
     absolute links are wanted for cross-directory use.

3. **Documented VS Code task + problem matcher** *(docs only; pairs with 2)*
   - Ship a `tasks.json` snippet in the README (or `docs/`) that runs rcq and
     parses the grep format via a `problemMatcher` regex, so hits appear as
     clickable diagnostics in the Problems panel with severity mapped from
     the rule metadata. No extension install required.

4. **`-f html`: self-contained triage report** *(larger; optional)*
   - Single-file HTML report: hits grouped by rule (and per-project in batch
     mode), severity/confidence badges, the `_notes.md` triage guidance
     inline, client-side filtering, and a per-hit checked-off state persisted
     to `localStorage`.
   - Each hit links via `vscode://file/{abs}:{line}:{col}` (and a copyable
     `path:line` fallback for other editors). Deep links require absolute
     paths baked at generation time — reports are machine-specific; say so in
     the report header.
   - Hold until 1–3 have proven insufficient: the SARIF viewer already
     provides most of this UI for free.

**Explicitly rejected:** a dedicated VS Code extension (maintenance burden not
justified while the SARIF Viewer extension exists and consumes our output).

---

## FW2 — Rule customisation: overlay and disable (design agreed 2026-07-22)

**Problem.** `--rules <DIR>` is replace-only: to tweak or add one rule you must
fork the entire corpus, which then drifts from the embedded one as the tool
updates. There is no way to say "the embedded corpus plus these" or "minus
this noisy rule".

**Agreed flag design:**

| Flag | Semantics |
|---|---|
| `--rules <DIR>` | *(unchanged)* full **replacement** corpus: only this directory's `*.toml` load; embedded corpus ignored; `defaults.toml` falls back to embedded if absent |
| `--extra-rules <DIR>` | **additive**: load `*.toml` from DIR and append to the active base corpus (embedded, or the `--rules` set — the two compose) |
| `--skip-rules <REGEX>` | **subtractive**: drop rules whose id matches; repeatable (multiple patterns OR'd) |

**Semantics to implement:**

- *Composition order:* base corpus (embedded or `--rules`) → append
  `--extra-rules` → apply `--skip-rules` → apply the existing positive filters
  (`-c`, `--category`, `--min-severity`, `--min-confidence`) → compile.
- *Id collisions:* unique ids stay a **hard error**, including across
  base + extra. Overriding a stock rule is therefore explicit and composable:
  `--skip-rules '^the_id$' --extra-rules ./my-version/`.
- *`--skip-rules` matching:* same semantics as `-c/--checks` (regex `is_match`
  against the rule id — unanchored; anchor with `^…$` for exact). Applies to
  generated `banned_*` rules too. A pattern that matches nothing produces a
  warning (typo protection), not an error.
- *`--extra-rules` directories:* `[[rule]]`, `[[file_check]]` and `[[tool]]`
  tables all ingest, same as the base loader. A `defaults.toml` in an extra
  dir is **ignored with a warning** — defaults come only from the base
  (embedded or `--rules` dir); an extra dir must not silently rewrite skip
  lists or the banned-function set.
- *Repeatability:* `--extra-rules` and `--skip-rules` may each be given
  multiple times.
- *Visibility:* under `-v`, report counts (base, added, skipped) and list the
  skipped ids; `_summary.txt` gains `rules_added` / `rules_skipped` lines.

**Open question (decide at implementation):** should `--skip-rules` also match
`file_check` ids? Leaning no for the first cut (the flag says *rules*; file
checks are cheap and few), revisit if asked for.

**Tests:** golden coverage for each flag alone and composed
(`--rules` + `--extra-rules` + `--skip-rules`); duplicate-id-across-dirs is an
error; skip-pattern-matches-nothing warns; rule-compile test still passes with
extras present.

---

## FW3 — Inventory scope: visible gaps + `--inventory-all` (design agreed 2026-07-22)

**Problem.** The native inventory (`inventory_extensions.txt`,
`inventory_git_repos.txt`, `inventory_dotfiles.txt`) only covers files the walk
yields, so gitignore and the skip lists apply. This cuts against the inventory
exactly where it matters most: a local `.env` is usually gitignored and
therefore absent from a default scan's dotfile list — silently.

**Decision: inventory stays scan-scoped by default; widening is explicit.**
Rationale: an always-unfiltered inventory walks everything the user excluded
(`node_modules/`, `target/`, …) at real cost; and by default every artifact in
the outdir should describe the same universe — an inventory covering more than
the hits beside it misleads cross-referencing reviewers.

**Plan:**

1. **Make the gap loud** *(small; do first)*: during the walk, count entries
   excluded by gitignore/skip. When nonzero, add a header line to each
   inventory file and a `_summary.txt` line, e.g.
   `# NOTE: 1,204 files excluded by gitignore/skip lists are not inventoried —
   rerun with --inventory-all (or --no-gitignore) for full terrain.`
   Same philosophy as the `long_lines_skipped` warning: incompleteness is
   fine, silence about it is not.
2. **`--inventory-all`**: a second, metadata-only, unfiltered walk (no file
   reads, no matching) that feeds *only* the inventory outputs. Scan scope is
   untouched. Inventory headers then state the wider scope explicitly, so the
   two universes are always labelled. Cheap relative to scanning; still a
   cost, hence opt-in.
3. Inventory entries that fall outside the scanned set could be marked (e.g.
   trailing `  [unscanned]`) so reviewers can see at a glance which inventory
   items no rule ever looked inside. Decide at implementation whether the
   noise is worth it for extensions histogram (probably not) vs dotfiles
   (probably yes).

---

## FW4 — Output-namespace hardening (raised 2026-07-22)

**Context.** All outputs share one flat directory distinguished only by naming
convention: rule hits (`<rule_id>.txt`), meta (`_summary.txt`, `_notes.md`,
`_index.txt`), inventory (`inventory_*.txt`), tool captures (`tool_*.txt`),
dataflow (`<group>_leads.txt`). Two consequences of relying on convention:

1. **Reserved-name collisions.** Nothing prevents a custom rule (via
   `--rules` / future `--extra-rules`) from being named e.g.
   `inventory_secrets` or `foo_leads` — its output file would be misclassified
   by the differential harness and test classifiers, and a `*_leads` id could
   collide with a dataflow output file. (Target *files* with such names are
   unaffected — scanning has no prefix logic; verified 2026-07-22.)
   **Plan:** validate rule ids (and file_check/df group ids) at load against
   the reserved namespace — leading `_`, prefixes `inventory_` / `tool_`,
   suffix `_leads` — and fail with a clear message. Add a rule-compile test
   asserting the stock corpus is clean and that a violating override dir
   errors.

2. **Writing into the scanned tree.** rcq never *scans* its own output (the
   walker canonicalises `-o` and excludes the subtree — verified), but the
   cwd-relative default `-o ./rcq-out` means `cd repo && rcq .` writes output
   inside the target: pollutes `git status`, persists after the run.
   **Plan:** when the resolved out dir lies inside the target, print a
   prominent warning recommending `-o` outside the tree (behaviour unchanged —
   a hard error would break the most natural invocation). Consider a strict
   flag that upgrades the warning to an error for CI.

---

## FW5 — Scan-path efficiency (from the 2026-07-23 code review)

Three measured-in-principle hot-path costs, in likely impact order:

1. **Per-file `canonicalize` in the walk** (`src/walk.rs`): every walked path
   is canonicalised (≥1 syscall each) just to test membership in the output
   directory subtree — paid on 100% of files to guard one subtree.
   **Plan:** canonicalise the out dir once; do a cheap non-canonical prefix
   test per path and canonicalise only prefix-plausible candidates. Verify
   with a before/after wall-clock run on a large tree (Nextcloud mirror).

2. **Per-file rule-applicability recompute** (`src/scan.rs`): each file runs
   `ends_with` over every rule's extension list (O(rules × extensions) string
   work per file), yet files cluster into a handful of extensions.
   **Plan:** memoise extension → applicability bitmap (e.g. a `DashMap` or a
   pre-pass over the walked file list); chunk-active flags derive from the
   same cache.

3. **Whole-file reads, no size cap** (`src/scan.rs`): `fs::read` loads the
   entire file before the 8 KB NUL probe — a multi-GB file in the target
   means a multi-GB allocation (also a robustness/DoS issue, see FW6).
   **Plan:** stat first; above a configurable `--max-file-bytes` (generous
   default, e.g. 256 MB), skip the file and COUNT IT — reported like
   `long_lines_skipped`, never silent. Probe the NUL check from an initial
   partial read.

Also worth a look while in there: the 16 Tier-2 (`fancy-regex`) rules run per
line with no prefilter — a cheap literal pre-scan (memchr for a required
substring) could gate most Tier-2 attempts.

---

## FW6 — Security hardening (from the 2026-07-23 code review)

Posture is deliberately strong (no `unsafe`, argv-only opt-in tools, symlinks
never followed, linear-time Tier 1, self-scan guard). Residual items, all
DoS/robustness-shaped:

1. **Silent Tier-2 backtrack-limit losses** (`src/rules/compiled.rs`): when
   `fancy-regex` hits its internal backtrack limit on a pathological line, the
   error is swallowed as "no match" (`.ok()??` / `unwrap_or(false)`) — a
   SILENT recall loss, against the tool's own philosophy.
   **Plan:** count these per scan and report in the summary/warnings exactly
   like `long_lines_skipped` ("N Tier-2 match attempts aborted at the
   backtrack limit — possible missed leads").

2. **Memory exhaustion via unbounded file reads** — same fix as FW5 item 3
   (`--max-file-bytes`, counted skips).

3. **ANSI/control-byte injection in text outputs**: matched text is written
   verbatim, so a hostile repo can plant terminal escape sequences that fire
   when a reviewer `cat`s an output file. JSON/SARIF are immune (serde
   escapes). **Plan:** in the text writer, replace C0 control bytes (except
   `\t`) with a visible escape (e.g. `\x1b` → `␛` or `\u{1b}` notation).

4. **Dependency auditing**: deps are mainstream and lockfile-pinned, but
   nothing runs `cargo audit`/`cargo deny`. **Plan:** add to CI (and a local
   `just audit`-style entry point) once CI exists.

Known and accepted (documented, not planned work): `--tools` executes
external programs with cwd inside the untrusted tree, and tools like eslint
auto-load repo-local config — i.e. repo-controlled code execution. This is
precisely why tools are opt-in with `trust` labels; the posture is a
documented decision, not a gap.

---

## FW7 — Offline dependency auditing + no-egress container (design agreed 2026-07-23)

**Problem.** Two of the seven external tools require network egress at scan
time: `tool_nsp` (`npm audit` → npm registry) and `minor_py_requirements`
(`safety` → its vulnerability DB). Containerising a scan therefore forces a
choice between `--network none` (those tools fail) and open HTTPS egress from
a container that is parsing untrusted code — or a filtering-proxy sidecar,
which is real operational surface. The agreed direction: make scan time need
**no network at all** by moving the network step to image build time, where it
runs on our terms. "No egress" is easier to reason about than any filter.

### Plan (in priority order)

1. **One offline `tool_osv` descriptor replaces both network tools** *(tools.toml only)*
   - `osv-scanner` covers npm lockfiles *and* Python `requirements.txt` (plus
     other ecosystems) from a single binary, and supports fully offline
     operation against pre-downloaded databases — the descriptor's `note`
     already names it as the intended `nsp` successor.
   - New descriptor: `id = tool_osv`, `program = osv-scanner`,
     `scope = global`, args ≈ `scan source --recursive --offline {target}`
     (pin exact v2 flag spellings at implementation), `parser = raw`,
     `trust = executes-external-binary` — no `network-egress` label because
     offline mode never dials out; DB download
     (`--download-offline-databases`, per-ecosystem) happens at image build.
   - Keep `tool_nsp` and `minor_py_requirements` as explicitly-selectable
     online alternatives, with notes marking them superseded. They already
     fail visibly (captured stderr / `tools_missing`) in a no-network run.

2. **Dockerfile: rcq + tools + baked databases** *(new `docker/` dir)*
   - Multi-stage: cargo-build rcq; final image installs the tool set (cloc,
     clamscan, bandit, eslint, shellcheck, osv-scanner) plus **build-time DB
     fetches**: `freshclam` for ClamAV signatures and the osv-scanner offline
     databases (npm + PyPI at minimum).
   - Stamp DB/image freshness (build date, DB versions) into the image, e.g.
     `/etc/rcq-image-info`, printed by the entrypoint so every scan log
     records how stale its vulnerability data is. A stale image silently
     degrades detection — same philosophy as FW3: incompleteness is fine,
     silence about it is not.
   - Non-root user, no secrets, target mounted read-only. Documented run
     line: `docker run --rm --network none --cap-drop ALL
     -v <target>:/scan:ro -v <out>:/out rcq-image /scan -o /out --tools`.

3. **Fix the non-portable eslint config path** *(while in tools.toml)*
   - `tool_eslint` hardcodes `-c /home/consultant/eslint.config.json`
     (inherited from the original author's machine). Ship a security-focused
     config in the repo (e.g. `config/eslint.config.json`), bake it into the
     image at a neutral path, and point the descriptor there. Keeps the
     `--no-eslintrc` posture (never execute repo-controlled config).

4. **Docs** — README "Containerised scanning" section (build, run line, when
   to rebuild for fresh DBs); on landing, record the offline-first egress
   posture as a decision-log entry (D6) and delete this item per this file's
   contract.

**Tests.** Descriptor parse is covered by the existing rule-load path; add a
unit test that `--tools osv` selects the descriptor and `build_argv`
substitutes `{target}` as one inert argv element. CI has no Docker, so image
verification is a manual checklist: build; scan a fixture with a
known-vulnerable `package-lock.json` + `requirements.txt` under
`--network none`; confirm advisories land in `tool_osv.txt`, clamscan runs
against the baked DB, and `_summary.txt` shows no `tools_missing`.

**Open questions (decide at implementation):**

- Should `--tools all` skip the superseded online descriptors? Leaning yes
  via a `deprecated = true` field ("all" excludes, explicit selection still
  works) — otherwise every containerised `--tools` run reports two noisy
  failures by design.
- Which osv ecosystems to pre-download beyond npm + PyPI (DB size vs
  coverage; the corpus also fires on Go/Ruby/Java repos).
- Coverage parity note to verify: `npm audit` and osv-scanner both need a
  lockfile (`package-lock.json`) — confirm repos with only `package.json`
  lose nothing relative to today, and say so in the descriptor triage text.
- Image publication is out of scope: local build only for now.
