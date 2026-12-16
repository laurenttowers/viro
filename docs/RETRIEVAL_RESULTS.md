# Retrieval measurements · 2026-12-15

Windows 11, Intel Core i7-1265U, 31.4 GiB physical memory, CPU ONNX Runtime 1.17. The [harness](../tests/retrieval_bench.py) copies the compiled stdio server and two existing XS runtime files into a temporary directory. It changes LOCALAPPDATA for the child alone. No private notes, network requests or model downloads are required. Python is a benchmark dependency only.

```powershell
cargo build --locked --release --bin viro-mcp
python tests/retrieval_bench.py --sizes 1000 10000 50000 --semantic-scale 1000
```

## Relevance

The [fixed cases](RETRIEVAL_CASES.md) contain 12 queries, 12 relevant documents and five hard negatives. Each query has one gold path. The heading count checks the relevant heading in the first matching path at or above rank 10. Each method uses one tool call per query and requests ten results. Context cost is the mean ceiling of compact structured response bytes divided by three, excluding the duplicate protocol text and request. Redundancy is the average extra occurrences of already returned paths, so it does not capture repetition across distinct paths. Title is the retained fuzzy search_notes behavior on the new executable, not a separate historical binary. It receives full natural-language queries and does not read any matching files in a second call.

| Method | R@5 | R@10 | P@5 | MRR@10 | Heading hits | Redundancy | Est. tokens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| title | 0.0 | 0.0 | 0.0 | 0 | 0 | 0 | 12 |
| lexical | 0.417 | 0.5 | 0.083 | 0.202 | 6 | 0 | 509 |
| lexical_graph | 0.417 | 0.583 | 0.083 | 0.266 | 7 | 0 | 578 |
| semantic | 1.0 | 1.0 | 0.2 | 0.833 | 12 | 0 | 1257 |
| hybrid | 0.833 | 1.0 | 0.167 | 0.372 | 12 | 0 | 1286 |
| context | 0.833 | 1.0 | 0.167 | 0.372 | 12 | 0 | 1281 |
| Adjusted hybrid | 0.917 | 1.0 | 0.183 | 0.454 | 12 | 0 | 1286 |
| Adjusted context | 0.917 | 1.0 | 0.183 | 0.454 | 12 | 0 | 1281 |

The initial release run reproduced the first debug scores. A small corpus makes the fixed RRF constant of 60 large relative to rank differences. A weak lexical or graph hit could outrank the best semantic match by appearing on a second list. A repeat with adaptive fusion in a rebuilt debug executable improved the combined rankings but semantic alone still led. The repeat used the same questions after examining aggregate results. It is a regression check, no longer blind. New independent cases are needed to judge generalization. There was no comparison with LihFolk on private data.

## Cost

Windows process peak working set and total process kernel plus user CPU time include initialization, one initial search, the 12 warm searches and, for the larger fixtures, a search immediately after appending one line. Launch ends at the initialize response. First search includes scanning, indexing, and ranking. Timings are milliseconds except CPU seconds. P50 is the median and nearest-rank P95 is the maximum of just 12 observations. Runs used the same busy laptop during other builds and tests. These are exploratory measurements, unsuitable for comparing build profiles or setting service-level targets. Startup includes process launch without flushing OS caches.

| Build | Notes | Method | Launch | First search | P50 | P95 | Peak MiB | CPU s | Edit | Vector bytes |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| release | 17 | title | 379.14 | 39.9 | 7.59 | 20.57 | 5.87 | 0.11 | — | — |
| release | 17 | lexical | 22.36 | 9.07 | 5.76 | 9.32 | 5.84 | 0.06 | — | — |
| release | 17 | lexical_graph | 38.94 | 8.19 | 6.5 | 8.16 | 5.93 | 0.11 | — | — |
| release | 17 | semantic | 21.72 | 1444.86 | 51.51 | 67.65 | 83.73 | 3.09 | — | — |
| release | 17 | hybrid | 19.85 | 778.8 | 44.05 | 50.59 | 84.14 | 1.95 | — | — |
| release | 17 | context | 18.35 | 1185.64 | 117.2 | 258.65 | 84.44 | 2.09 | — | — |
| debug | 1000 | lexical | 15.41 | 563.63 | 74.13 | 95.12 | 11.26 | 3.02 | 101.76 | 0 |
| debug | 1000 | hybrid | 21.62 | 10486.5 | 1824.46 | 2820.47 | 89.19 | 40.22 | 2332.25 | 3144000 |
| debug | 10000 | lexical | 276.15 | 48665.0 | 1426.1 | 1956.98 | 33.23 | 39.86 | 1584.88 | 0 |
| release | 1000 | lexical | 416.71 | 4131.23 | 271.61 | 369.88 | 8.71 | 2.56 | 465.29 | 0 |
| release | 10000 | lexical | 919.24 | 44645.4 | 356.3 | 461.89 | 30.71 | 26.86 | 354.79 | 0 |
| release | 50000 | lexical | 25.8 | 90929.79 | 1696.57 | 2462.61 | 117.0 | 126.77 | 1383.57 | 0 |

These performance rows use the original fusion settings. Scale fixtures add short numbered archive notes and reuse the smaller fixture. The first semantic search builds vectors, then hybrid and context launch independent processes with access to the earlier snapshot. The disk column counts only persisted vector files used by the method. The separate shared model files total 23,684,641 bytes. Full source verification on every request scales with the size of the vault, even after a single edit. The measurements do not isolate parser, verification and ranking costs. Larger model-on runs and 100k were skipped given I/O contention and runtime. No desktop performance measurements are included.

## Adjusted release run

Run `python tests/retrieval_bench.py --sizes 1000 10000 --semantic-scale 10000` after rebuilding the locked release MCP binary. This repeat includes adaptive rank fusion and time-based permission polling. All six relevance rows matched the scores above using the adjusted hybrid and context rows. Host load and build differences preclude attributing the timing change to polling alone.

| Notes | Method | Launch ms | First search ms | P50 ms | P95 ms | Peak MiB | CPU s | Edit ms | Vector bytes |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | semantic | 8.68 | 417.22 | 14.53 | 15.75 | 82.89 | 0.84 | — | — |
| 17 | hybrid | 9.62 | 260.30 | 13.40 | 17.48 | 83.47 | 0.67 | — | — |
| 17 | context | 8.81 | 234.74 | 12.38 | 13.92 | 83.52 | 0.62 | — | — |
| 1,000 | lexical | 10.34 | 1335.61 | 20.86 | 24.08 | 8.86 | 1.56 | 27.65 | 0 |
| 1,000 | hybrid | 11.41 | 4793.64 | 69.39 | 92.68 | 86.34 | 13.44 | 156.30 | 3144000 |
| 10,000 | lexical | 14.17 | 12906.54 | 185.86 | 199.95 | 30.70 | 17.89 | 208.42 | 0 |
| 10,000 | hybrid | 12.21 | 41362.46 | 458.55 | 632.66 | 169.63 | 116.23 | 555.56 | 31440000 |

The larger spaces grew in place. Earlier vectors were available, so the 10k hybrid first search covered roughly 9k new notes. Lexical runs ignore the vector cache. The edit column includes a complete search after adding one line.

### Housing acceptance request

One `build_context` call used the housing example in [the guide](RETRIEVAL.md) on the 17-note corpus. The response estimated 1,821 of 8,000 tokens. The strongest sources were:

1. `Input/Gestures.md` under **Touch controls** connects rotation to an on-screen button.
2. `Housing/Placement.md` under **Local transforms** saves rotation relative to the plot pivot and reconstructs world space.
3. `Housing/Authority.md` under **Server validation** checks ownership and collisions.
4. At rank nine, `Storage/Lease.md` under **Session locking** covers concurrent writers.

All requested themes appeared, but only four of 15 passages supplied directly useful evidence. A door-color note outranked session locking, and unrelated bread and Git passages consumed budget. The fixture has no complete fenced housing implementation or dedicated warning section. The response reported zero omitted and no truncation after applying the 15-note cap. These counts describe the selected rows, not all 17 candidate notes.

## Final 17-note release check

The scale tables above predate opened-handle verification. Only the 17-note fixture was rerun after that change and the context selection fix. Each method used one MCP call per query. These are regression results on the same 12 questions, so an independent corpus is still needed.

| Method | R@5 | R@10 | P@5 | MRR@10 | Heading hits | Redundancy | Est. tokens | Warm p50 ms | Warm p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| title | 0 | 0 | 0 | 0 | 0 | 0 | 12 | 2.12 | 2.69 |
| lexical | 0.417 | 0.500 | 0.083 | 0.202 | 6 | 0 | 509 | 2.14 | 2.37 |
| lexical_graph | 0.417 | 0.583 | 0.083 | 0.266 | 7 | 0 | 578 | 2.03 | 2.16 |
| semantic | 1.000 | 1.000 | 0.200 | 0.833 | 12 | 0 | 1257 | 14.79 | 17.25 |
| hybrid | 0.917 | 1.000 | 0.183 | 0.454 | 12 | 0 | 1286 | 14.13 | 16.18 |
| context | 0.917 | 1.000 | 0.183 | 0.465 | 12 | 0 | 703 | 13.22 | 16.18 |

Context now retains passages scoring at least 55% of the strongest fused result, the three nearest positive semantic matches including ties, and exact hits when lexical ranking is active. Keeping only the nearest semantic match initially reduced recall@10 to 0.833. Keeping three restored it to 1.0. The average estimated response fell from 1,281 to 703 tokens.

The same housing request returned four passages in one call at an estimated 533 tokens. The first three still describe mobile rotation, plot-local transforms and server checks. The fourth, door color, remains a false positive. Bread and Git disappeared, but the supporting session-locking note was also lost. Search separately for concurrent writes when that detail matters. All four qualifying passages fit, so omitted was zero and truncation was false. The note cap now applies per page after relevance filtering, with continuation for remaining qualifying passages.
