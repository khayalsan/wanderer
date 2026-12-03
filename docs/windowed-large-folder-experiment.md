# Windowed large folders

This branch applies only viewport rendering to main `515eb644`. Above 400
visible items, list and grid mount rows near the viewport while retaining the
full sorted and filtered array for selection, range selection, typeahead, and
file actions. The per-folder selection index from main remains in place.
Mounted options expose the full result count and absolute one-based position
with `aria-setsize` and `aria-posinset`, following the
[WAI-ARIA listbox pattern](https://www.w3.org/WAI/ARIA/apg/patterns/listbox/).

Run `scripts/measure_large_folder.py` against separate Vite servers for main
and this branch with `WANDERER_PERF_URL` set to each URL. Three paired 5,000-file
synthetic Chromium runs used a 1120 × 740 viewport. Values are milliseconds.

| View | Main initial runs | Windowed initial runs | Main → windowed keyboard median runs | Mounted options |
| --- | --- | --- | --- | --- |
| List | 4387, 3906, 3578 | 185, 186, 206 | 57/51/53 → 20/20/22 | 5000 → 16 |
| Grid | 4195, 4261, 3836 | 147, 119, 144 | 48/47/52 → 19/17/17 | 5000 → 36 |

Full-height scroll medians were around 33 ms on main and 33–40 ms here, so
scrolling is not consistently faster. Initial render improved in all paired
runs. These are browser bridge timings, not disk enumeration or native desktop
measurements.

`verify_windowed_large_folder.py` checks absolute ARIA positions in both
views, offscreen Shift+End selection and final-row focus, Home, manual scroll
focus, narrow grid bounds, rapid filter changes, separate tab scroll and focus
restoration, and a 5,000-file Move dialog cancellation with no Move command.
`verify_large_selection.py` checks Ctrl+A and the same cancelled batch action.
Small-folder tabs, path/pins, sorting, accessibility, and Appearance browser
suites also pass. Light list and narrow grid captures were inspected from
synthetic files. The fixed geometry uses a 48 px list row and 134 px grid row.

Native WebView2/WebKit timing, screen-reader traversal, and installed app
keyboard behavior remain release checks. The native workflows are manual and
have not been dispatched for this branch.
