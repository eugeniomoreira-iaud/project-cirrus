# Round 12 progress

```
Round 12  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟨  26/27

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  2/2
Plan 2    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  10/10
Plan 3    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 4    🟩🟩🟩🟩🟩🟩🟩🟩🟨⬜  8/9
```

Updated 2026-12-17. Plan 2 is done.

Marks: 🟩 ✅ finished, 🟨 🔶 under way, ⬜ not started.

---
## Plan 1: Clip box checkboxes

Switch each clip box on and off without losing it.

### ✅ Task 1: Checkbox rows

- **You get:** a checkbox (clips) and an eye (outline) on each Boxes row. Rename and Delete in the right-click menu. An unsaved box is saved before another replaces it.
- **Checks:** review passed, 832 library tests passed.
- **Left:** nothing.

Steps:
- ✅ Failing tests
- ✅ Implement
- ✅ Tests pass
- ✅ Manual page `clip.md`
- ✅ Commit `a6dbedc`

### ✅ Task 2: Outlines of unticked boxes

- **You get:** the eye shows a box's outline even when it does not clip, in every tool.
- **Checks:** review passed, 38 clip tool tests, clippy and format passed.
- Real-app check passed: tick, untick, outline, rename, delete, icon-strip menu. Full gate (1431 tests) and ignored app tests passed.
- **To decide:** while you edit a saved box, its old outline is drawn beside the new one if its eye is on.

Steps:
- ✅ Failing test
- ✅ Implement
- ✅ Review
- ✅ Full gate and ignored tests
- ✅ Check in the real app
- ✅ Commit `a6dbedc`

### Minor points for the final review

- Two missing tests: eye disabled on a closed cloud; menu while a box is edited.
- Two more missing tests: hidden or closed cloud has no outline.
- The Clip box window's Shown box does not update the saved row.
- Right-click works on the checkbox and name, not the whole row.
- The row menu works by mouse only.

---

## Plan 2: Split and Clone

[The plan](plan-2-parts.md). A part shares the cache and sees only its own points.

### ✅ Task 1: Mask in the reader

- **You get:** nothing visible; the base for parts.
- **Checks:** review passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 2: Every reader sees the mask

- **You get:** proof that no tool reads points outside a part.
- **Checks:** review passed after 2 fixes.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 3: Fields shared between clouds

- **You get:** a part keeps the scalar fields, with no extra file.
- **Checks:** review passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 4: Open a part

- **You get:** a part with its own view and edits.
- **Checks:** review passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 5: Undo adding a cloud

- **You get:** one Ctrl Z removes a split or clone.
- **Checks:** review found 2 bugs, fixed in task 6.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 6: Clone

- **You get:** Clone in the Edit menu and row menu.
- **Checks:** review passed.
- **Left:** after a recompute, Ctrl Z restores the old run but shared clouds keep the new field.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 7: Split makes a part

- **You get:** instant Split, no files.
- **Checks:** review passed, fixes checked with task 8.
- **Left:** points removed by reclassify are not left out of the mask.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 8: Scene format 5

- **You get:** parts survive save and reopen.
- **Checks:** review passed.
- **Left:** a copied cache with new file times keeps its parts closed. A clone of a whole cloud did not reopen; fixed and tested in the real-app check.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 9: Cache protection

- **You get:** a cache with parts cannot be rebuilt by mistake.
- **Checks:** review found 7 points, all fixed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

### ✅ Task 10: Row icon, docs, acceptance

- **You get:** parts are marked in the Scene panel.
- **Checks:** full gate and ignored tests passed. Real-app check passed after 1 fix: split, undo, redo, clone, save, reopen, Rebuild cache refused.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `087c28f`

---

## Plan 3: Split by class and range

[The plan](plan-3-split-by.md). Done.

### ✅ Task 1: Select points of a class

- **You get:** right-click a class, Select points.
- **Checks:** review passed after 1 fix (not offered while registering).
- **Left:** the export report shows "class N", not the class name.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `c55335d`

### ✅ Task 2: Several parts as one step

- **You get:** one Ctrl Z undoes a split into many clouds.
- **Checks:** review found 3 points, all fixed and reviewed again.
- **Left:** parts waiting to open are not in the jobs list.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `c55335d`

### ✅ Task 3: Group points in the background

- **You get:** the window stays responsive.
- **Checks:** review passed, small points only.
- **Left:** 2 small fixes, done with task 4.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `c55335d`

### ✅ Task 4: Split by class

- **You get:** one new cloud per ticked class.
- **Checks:** review passed after 1 fix (count never finished during timeline playback). Checked in the real app.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `c55335d`

### ✅ Task 5: Split by range

- **You get:** a new cloud from Low to High of a field.
- **Checks:** review passed, small points only. Checked in the real app.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `c55335d`

### ✅ Task 6: Docs, gate and real app

- **You get:** manual pages and a real-app check.
- **Checks:** full gate passed (1535 tests), ignored app tests passed (67). Real-app check passed: Select points, Delete, undo; split by class, undo, redo; split by range; save, reopen.
- **Left:** nothing.

Steps:
- ✅ Manual pages
- ✅ Full gate and ignored tests
- ✅ Check in the real app
- ✅ Commit `c55335d`

### Minor points for the final review

- The right-click menu of a class or cloud row opens only on the name.

---

## Plan 4: Merge

[The plan](plan-4-merge.md). Under way.

### ✅ Task 1: Read an octree as shown

- **You get:** a point source with transform, layers, mask, fields and a union of attributes.
- **Checks:** 8 tests in merge_source.rs passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `e4c0d08`

### ✅ Task 2: Convert any sources, merge_clouds

- **You get:** the new cache, with no source file.
- **Checks:** 10 tests in merge.rs passed, library tests, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `af686c8`

### ✅ Task 3: Stored fields in Display

- **You get:** extra attributes of a cache listed as fields, with Source labels in the legend.
- **Checks:** 7 tests in fields.rs passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `cf1fec5`

### ✅ Task 4: A merged cache is never rewritten

- **You get:** every write path refused, with its own wording for a merged cache and for parts. The export and registration reports say "no source file".
- **Checks:** 6 new tests in open_jobs, 1 in export, 1 in parts passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `e55b6c0`

### ✅ Task 5: The merge job

- **You get:** a job thread with progress and Cancel; refuses a taken or invalid name up front, fails clearly when clouds are too far apart.
- **Checks:** 8 tests in merge_job passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `3c36495`

### ✅ Task 6: Dialog and commands

- **You get:** Merge clouds… in the Edit menu, Merge N clouds… on a multi-selected row, Merge clouds in folder… on a folder row; the dialog starts the job and adds its row with Cancel. The result is not opened yet.
- **Checks:** 12 tests in merge_dialog, 1 in panels and the two command registry tests passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `d6cedd4`

### ✅ Task 7: Open the result, hide the originals

- **You get:** the merged cloud opens next to the first original, selected, with Source shown if ticked; the originals are hidden; one undo step (Ctrl Z removes the cloud and shows them again). A failed or cancelled merge changes nothing.
- **Checks:** 8 new tests in merge_dialog, 1 in undo, 1 in scene_roundtrip passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `b3c7f0a`

### ✅ Task 8: Split by source

- **You get:** the Scene row menu shows Split by source on a cloud whose cache has a Source field; it makes one part per input, named after it, in one undo step. The source may end with no points.
- **Checks:** 6 new tests in split_by passed, clippy and format passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit `398f70b`

### 🔶 Task 9: Docs, gate and real app

- **You get:** manual page `merge.md`, with Files and Select updated.
- **Checks:** fmt and clippy passed. Ignored tests passed (app 45 and 21 snapshots, core, render). The 3 flaky split_by timing tests are fixed (`62df706`); `test --workspace` is green.
- **Checks (final review):** the whole-branch review found 4 points, fixed: a merged cache on disk (or still being written) is never overwritten by a source open; docs match the real Rebuild and Recompute behaviour; export drops stored fields (stated); the dialog's Fields line counts stored fields.
- **Left:** the real-app check (merge, Source, legend note, Split by source, save, reopen). Not run: the screen-control prompt got no answer while the owner was away, and a headless launch did not load the scene. Run it by hand before calling the round done.

Steps:
- ✅ Docs
- ✅ Gate and ignored tests
- ⬜ Check in the real app
- ⬜ Review
- ✅ Commit `docs: merge` (docs and progress; the real-app check follows)

---

[Spec](../../specs/round-12/split-clone-and-clip-switch.md) (approved 2026-12-17), [plan 1](plan-1-clip-boxes.md)
