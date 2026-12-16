# Retrieval rerun · 16 December 2026

These measurements predate the tokenizers 1.0 migration and v3 cache keys. We compared two Windows x64 release builds on the same Intel Core i7-1265U laptop with 31.4 GiB RAM. Each launched standalone MCP over stdio against a temporary vault. Both used the existing pinned XS INT8 model. The baseline used Windows ONNX Runtime 1.17 and the package embedded 1.32.0. This comparison measures both changes together.

## Reproduce

From the repository root after preparing the packaged executables, run the following. To compare an earlier build, substitute its executable path and omit the numeric sizes.

```powershell
python tests/retrieval_bench.py --exe target/packaged/viro-mcp.exe --corpus second --sizes
python tests/retrieval_bench.py --exe target/packaged/viro-mcp.exe --corpus cases --sizes 1000 10000 50000 --semantic-scale 50000
```

## Quality

The [original set](RETRIEVAL_CASES.md) has 17 notes. The [second set](RETRIEVAL_SECOND.md) has 19 notes and was withheld from the ranking worker until code freeze. Each set has 12 queries, one relevant path and heading each. Other paths count as negatives, so precision at five cannot exceed 0.2. These short synthetic notes do not test every multi-section failure case.

One tool call per query, up to ten results. MRR counts misses as zero. Headings count labeled headings found at the first correct path. Repeats count extra occurrences of returned paths per query. Cost estimates use compact JSON bytes of structured content divided by three, rounded up before averaging. Protocol text duplicates are excluded.

### Original set

| Tool or mode | Build | R@5 | R@10 | P@5 | MRR@10 | Headings | Repeats | Est. tokens | Warm p50 ms | Warm p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| title | Before | 0.0 | 0.0 | 0.0 | 0 | 0 | 0 | 12 | 4.5 | 5.32 |
| title | Package | 0.0 | 0.0 | 0.0 | 0 | 0 | 0 | 12 | 4.5 | 5.52 |
| lexical | Before | 0.417 | 0.5 | 0.083 | 0.202 | 6 | 0 | 509 | 5.82 | 6.78 |
| lexical | Package | 0.25 | 0.25 | 0.05 | 0.208 | 3 | 0 | 241 | 5.21 | 6.45 |
| lexical_graph | Before | 0.417 | 0.583 | 0.083 | 0.266 | 7 | 0 | 578 | 4.73 | 6.15 |
| lexical_graph | Package | 0.333 | 0.333 | 0.067 | 0.229 | 4 | 0 | 307 | 4.67 | 5.04 |
| semantic | Before | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1257 | 21.06 | 26.58 |
| semantic | Package | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1257 | 26.23 | 30.49 |
| hybrid | Before | 0.917 | 1.0 | 0.183 | 0.454 | 12 | 0 | 1286 | 84.83 | 136.66 |
| hybrid | Package | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1276 | 24.99 | 26.59 |
| context | Before | 0.917 | 1.0 | 0.183 | 0.465 | 12 | 0 | 703 | 86.67 | 143.63 |
| context | Package | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 421 | 26.45 | 27.74 |

### Second set

| Tool or mode | Build | R@5 | R@10 | P@5 | MRR@10 | Headings | Repeats | Est. tokens | Warm p50 ms | Warm p95 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| title | Before | 0.0 | 0.0 | 0.0 | 0 | 0 | 0 | 12 | 16.72 | 57.01 |
| title | Package | 0.0 | 0.0 | 0.0 | 0 | 0 | 0 | 12 | 3.61 | 4.79 |
| lexical | Before | 0.333 | 0.333 | 0.067 | 0.222 | 4 | 0 | 332 | 29.68 | 55.76 |
| lexical | Package | 0.333 | 0.333 | 0.067 | 0.25 | 4 | 0 | 235 | 4.75 | 5.88 |
| lexical_graph | Before | 0.5 | 0.5 | 0.1 | 0.249 | 6 | 0 | 357 | 30.3 | 63.43 |
| lexical_graph | Package | 0.5 | 0.5 | 0.1 | 0.312 | 6 | 0 | 268 | 5.41 | 6.09 |
| semantic | Before | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1238 | 90.66 | 156.48 |
| semantic | Package | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1239 | 23.74 | 31.09 |
| hybrid | Before | 1.0 | 1.0 | 0.2 | 0.535 | 12 | 0 | 1254 | 105.8 | 164.07 |
| hybrid | Package | 1.0 | 1.0 | 0.2 | 0.792 | 12 | 0 | 1254 | 26.37 | 34.32 |
| context | Before | 1.0 | 1.0 | 0.2 | 0.542 | 12 | 0 | 535 | 101.01 | 126.65 |
| context | Package | 1.0 | 1.0 | 0.2 | 0.792 | 12 | 0 | 398 | 25.57 | 28.4 |

## Interpretation

Hybrid and context both found all 24 labeled notes within five results. On the independent set both ranked below semantic alone by 0.041 MRR. The improvement over the old hybrid system concerns rank order there, because baseline recall at five was already perfect. The packaged context averaged 421 estimated tokens on the original set and 398 on the second set.

Whole-word and component matching can remove accidental substring matches. Original lexical recall at five fell from 5/12 to 3/12, and lexical plus graph fell from 5/12 to 4/12. On the second set recall at five remained 4/12 and 6/12 respectively. Exact identifiers and short natural-language questions should be checked separately before drawing conclusions about broader offline performance.

The housing task took one call. Its own budget estimate fell from 533 to 427 tokens. The package selected Housing/Placement.md, Input/Gestures.md and Housing/Authority.md, covering local pose, rotation, touch and ownership checks. The earlier irrelevant door color result dropped out. Neither build included Storage/Lease.md for session locking. No qualifying results were omitted by the budget.

The lexical-only comparison lost three original top-five hits and gained one. Placement had ranked third because “it” occurred within furniture and “lot” within plot. Session locking at rank four matched only the possessive suffix “s”, as did the jump result at rank seven. The genuine compound match between black and blackout also disappeared from rank five. Blender import rose from absent to first through the shared stem in exported and exporting. These differences were checked by comparing per-query paths from both binaries and inspecting term overlap.

## Scale

This growing fixture starts with the original set and adds short numbered archive records. First search includes scanning, vector reuse when available and ranking. Earlier snapshots survive between sizes. The lexical run ignores snapshots. Each edit appends one line and repeats a search. Launch ends at the initialize response. Timings use wall clock with no OS cache flush. Median and nearest-rank p95 use 12 warm queries, making p95 the slowest observation. CPU seconds and peak working set cover the MCP process through the last edit. Vector bytes exclude model and runtime files. Other builds and tests ran concurrently, so timing differences can reflect machine load.

| Notes | Mode | Launch ms | First ms | Warm p50 ms | Warm p95 ms | Peak MiB | CPU s | Edit ms | Vector bytes |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1000 | lexical | 16.01 | 2098.58 | 163.09 | 182.19 | 9.07 | 8.67 | 157.19 | 0 |
| 1000 | hybrid | 22.51 | 12192.54 | 345.28 | 377.35 | 117.17 | 42.78 | 374.68 | 3144000 |
| 10000 | lexical | 14.15 | 12262.91 | 554.24 | 640.41 | 31.15 | 46.61 | 645.23 | 0 |
| 10000 | hybrid | 17.08 | 39957.54 | 1283.4 | 1715.51 | 193.61 | 183.88 | 1388.68 | 31440000 |
| 50000 | lexical | 13.56 | 73696.94 | 3345.32 | 4749.57 | 116.44 | 294.08 | 5818.51 | 0 |
| 50000 | hybrid | 21.04 | 230984.6 | 5581.23 | 5844.54 | 603.22 | 851.95 | 5902.76 | 157200000 |

The 50k hybrid pass inherited 10k indexed notes. The 100k run was skipped given the 231-second first search and substantial I/O load at 50k. Large-vault response time remains a limitation.

## Executable SHA-256

- Before `b9df75829b68302229f456e1b9c9b09f5cb2255a237a9d5e7558e83a8f64823d`
- Package `76afa0b25c61682e643aa630182aecb5a3509948355881f6516e4facf38058f7`
