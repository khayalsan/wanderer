# Synthetic large-folder measurement

Run `WANDERER_PERF_URL=http://127.0.0.1:1438/ python3 scripts/measure_large_folder.py` against the Vite app. The script injects a labeled synthetic Tauri bridge with 5,000 regular files, opens that folder, and samples initial render, alternating full-height scrolls, and ArrowDown handling in both views. It asserts one selected item retains file-item focus. This is a Chromium renderer measurement, not a native Tauri or real disk benchmark.

| 5,000 entries | Initial render | Scroll median | Keyboard median | DOM items |
| --- | ---: | ---: | ---: | ---: |
| Main, list | 2369 ms | 33 ms | 1502 ms | 5,000 |
| Main, grid | 3108 ms | 50 ms | 1491 ms | 5,000 |
| Memoized rows, list | 2977 ms | 33 ms | 45 ms | 5,000 |
| Memoized rows, grid | 2349 ms | 33 ms | 43 ms | 5,000 |

These are single local runs on the same cloud Chromium instance, so they show the order of magnitude rather than a stable benchmark. Keyboard selection was the largest observed bottleneck. Memoizing file rows avoids rerendering all rows when focus or selection changes; the app still constructs 5,000 DOM rows on initial navigation. Virtualization and native large-folder reads remain separate work and require accessibility and OS checks.

## Follow-up: repeated runs and viewport prototype

Three more runs each used the same 5,000-entry bridge and Chromium viewport. `measure_large_folder.py` now also checks End from the first row, focus on the last row, selection through list-to-grid and resize, Home, then an off-screen selection and scroll position after switching tabs. All checks passed for the current memoized app. Values below are the median of three runs, not native app timings.

| Variant | View | Initial render | Scroll step | Keyboard step |
| --- | --- | ---: | ---: | ---: |
| Main before memoization | List | 2864 ms | 33 ms | 1466 ms |
| Main before memoization | Grid | 2220 ms | 33 ms | 1471 ms |
| Memoized rows | List | 2845 ms | 33 ms | 45 ms |
| Memoized rows | Grid | 2749 ms | 33 ms | 41 ms |
| Memoized rows plus `content-visibility: auto` prototype | List | 2519 ms | 50 ms | 48 ms |
| Memoized rows plus `content-visibility: auto` prototype | Grid | 2275 ms | 36 ms | 39 ms |

The CSS prototype kept all 5,000 DOM items, gave no reliable initial-render improvement relative to run-to-run variation, and made list scrolling slower. It was removed. A true virtual list would change the focus and accessibility model because off-screen options would be absent from the DOM, and the current tab scroll restoration and selection code assumes all options exist. That larger change needs a dedicated, native-tested implementation. This draft keeps the measured keyboard improvement and the boundary regression test only.
