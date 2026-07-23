# Batch mode (`--project-depth`)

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
