# Synthetic large-folder measurement

Run `WANDERER_PERF_URL=http://127.0.0.1:1438/ python3 scripts/measure_large_folder.py` against the Vite app. The script injects a labeled synthetic Tauri bridge with 5,000 regular files, opens that folder, and samples initial render, alternating full-height scrolls, and ArrowDown handling in both views. It asserts one selected item retains file-item focus. This is a Chromium renderer measurement, not a native Tauri or real disk benchmark.

| 5,000 entries | Initial render | Scroll median | Keyboard median | DOM items |
| --- | ---: | ---: | ---: | ---: |
| Main, list | 2369 ms | 33 ms | 1502 ms | 5,000 |
| Main, grid | 3108 ms | 50 ms | 1491 ms | 5,000 |
| Memoized rows, list | 2977 ms | 33 ms | 45 ms | 5,000 |
| Memoized rows, grid | 2349 ms | 33 ms | 43 ms | 5,000 |

These are single local runs on the same cloud Chromium instance, so they show the order of magnitude rather than a stable benchmark. Keyboard selection was the largest observed bottleneck. Memoizing file rows avoids rerendering all rows when focus or selection changes; the app still constructs 5,000 DOM rows on initial navigation. Virtualization and native large-folder reads remain separate work and require accessibility and OS checks.
