# Performance

**Benchmark** (24,000-file mixed C/Py/PHP/JS tree, 24-core box):

| | wall time | vs Python |
|---|---|---|
| `cq.py` (single-threaded) | 88.5 s | 1× |
| rcq, single core | 50.2 s | 1.8× |
| **rcq, all cores** | **6.0 s** | **~15×** |

## Chunked Tier-1 prefilter

The core optimisation is a chunked Tier-1 prefilter: instead of one giant
`RegexSet` over all ~680 patterns (whose union lazy-DFA blows up super-linearly
on the broad secret/credential char-class patterns), rules are split into small
`RegexSet` chunks (`RCQ_CHUNK`, default 16) and a file skips any chunk with no
applicable rule.

## Long lines & recall

By default there is **no line-length limit** — full recall, matching the
original. Long lines (e.g. minified/bundled JS) cost more, but only *linearly*:
Tier-1 (`regex`) is linear-time and Tier-2 (`fancy-regex`) is cheap on these
patterns (no catastrophic backtracking measured), so the worst case is bounded
linear work, not a ReDoS. Note that nearly every corpus pattern is anchored
within ~100–200 bytes of a line's start or end (`^.{0,99}…` / `….{0,99}$`), so
content in the deep middle of a megabyte line is unmatchable by design — the
same in rcq as in the original. `.min.js` and `node_modules/` are already
skip-listed. If you still want to bound cost on pathological inputs,
`--max-line-bytes N` skips over-long lines; skipped lines are **counted and
reported on stderr**, never dropped silently.
