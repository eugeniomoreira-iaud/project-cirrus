# Round 14 progress

```
Round 14  🟩🟩🟩🟩🟩🟩🟩🟩⬜⬜  4/5

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩⬜⬜  4/5
```

Updated 2026-12-18. Spec approved and plan 1 written; tasks 1 to 4 done on branch r14-clutter-finder.

## Plan 1: Clutter finder

Plan: [plan-1-clutter-finder.md](plan-1-clutter-finder.md). Spec: [clutter-finder](../../specs/round-14/clutter-finder.md).

### ✅ Task 1: The core finder

- **You get:** `clutter::find_clutter`, with a speed measure.
- **Checks:** `cargo test -p cirrus-core --test clutter` 12 passed; core gate green (fmt, clippy, `test -p cirrus-core`). Commit e7c5db3.
- **Speed:** `cargo bench -p cirrus-core --bench clutter`, room with one table-top object: 1 M points 2.43 ms (415 M points/s), 10 M points 22.3 ms (452 M points/s). Target 20 M points/s at 10 M: met. The objects are few (37 k candidates in 10 M), so this is mostly the plane test; a cluttered scan costs more in the grouping.
- **Left:** nothing.

### ✅ Task 2: The job, the run and the field

- **You get:** a clutter job with its run row, `Object` field and report.
- **Checks:** `test -p cirrus-app clutter_job` 6 passed, `the_open_job_filters_still_skip_reserved_keys` passed; gate green (fmt, clippy, `test --workspace`). Commit f3c94f2.
- **Left:** nothing.

### ✅ Task 3: The command and the dialog

- **You get:** **Analyse > Find clutter…** with the plane list and Find.
- **Checks:** `test -p cirrus-app clutter` 13 passed (7 new dialog tests), `test -p cirrus-app commands` passed; gate green (fmt, clippy, `test --workspace`). Commit 04e3ed0.
- **Left:** nothing.

### ✅ Task 4: Review the objects and assign them

- **You get:** the object list, outlines and Assign to **Clutter**.
- **Checks:** `test -p cirrus-app clutter` 25 passed (12 new), `test -p cirrus-app --test scene_roundtrip` 6 passed; gate green (fmt, clippy, `test --workspace`). Commit 71cbf43.
- **Left:** nothing. A result is refused when the cloud moved, closed or was edited since the search.

### ⬜ Task 5: Docs, gate and real app

- **You get:** the manual page and the real-app check.
- **Checks:** not run.
- **Left:** everything.
