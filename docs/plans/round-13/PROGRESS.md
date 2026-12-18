# Round 13 progress

```
Round 13  🟩🟩🟩🟩🟩🟩🟩🟨⬜⬜  3/4

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟨⬜⬜  3/4
```

Updated 2026-12-18. Spec approved and plan 1 written; implementing on branch r13-export-fields.

## Plan 1: Export stored fields

Plan: [plan-1-export-fields.md](plan-1-export-fields.md). Spec: [export-stored-fields](../../specs/round-13/export-stored-fields.md).

### ✅ Task 1: Core reads a stored field

- **You get:** `export_las` can write a field stored in the cache.
- **Checks:** `cargo test -p cirrus-core --test export_las` 21 passed; gate green. Commit 62d7550.
- **Left:** nothing.

### ✅ Task 2: The app lists stored fields and names them

- **You get:** export sources carry stored fields; names are cut and numbered; the report names where each field came from.
- **Checks:** `cargo test -p cirrus-app export` passed; gate green. Commit 76c906a.
- **Left:** nothing.

### ✅ Task 3: The Scalar fields list in the dialog

- **You get:** the Export dialog lists the fields with a checkbox each, All and None, "in 2 of 3 clouds" notes and greyed fields that cannot export; only ticked fields are written.
- **Checks:** `cargo test -p cirrus-app export_dialog` 13 passed; gate green; export dialog snapshot re-recorded. Commit 6d9b74a.
- **Left:** nothing.

### 🔶 Task 4: Docs, gate and real app

- **You get:** the manual updated; the real-app check done.
- **Checks:** docs written (export page, merge.md, files.md); fmt, clippy and `cargo test --workspace` green; `test -p cirrus-app -- --ignored --test-threads=1` 38 passed, 7 failed (snapshots of the Nebula logo mark, from uncommitted rename work, not this task). Commit pending.
- **Left:** real-app check (merge two clouds, export, open the LAS, check fields in Display); the 7 ignored snapshots once the rename lands.
