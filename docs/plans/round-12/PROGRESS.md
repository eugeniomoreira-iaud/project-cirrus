# Round 12 progress

```
Round 12  🟩🟩🟩🟩🟩🟩🟩🟩⬜⬜  12/14

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  2/2
Plan 2    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  10/10
Plan 3    ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  not written
Plan 4    ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  not written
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
- ✅ Commit

### ✅ Task 2: Every reader sees the mask

- **You get:** proof that no tool reads points outside a part.
- **Checks:** review passed after 2 fixes.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 3: Fields shared between clouds

- **You get:** a part keeps the scalar fields, with no extra file.
- **Checks:** review passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 4: Open a part

- **You get:** a part with its own view and edits.
- **Checks:** review passed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 5: Undo adding a cloud

- **You get:** one Ctrl Z removes a split or clone.
- **Checks:** review found 2 bugs, fixed in task 6.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 6: Clone

- **You get:** Clone in the Edit menu and row menu.
- **Checks:** review passed.
- **Left:** after a recompute, Ctrl Z restores the old run but shared clouds keep the new field.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 7: Split makes a part

- **You get:** instant Split, no files.
- **Checks:** review passed, fixes checked with task 8.
- **Left:** points removed by reclassify are not left out of the mask.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 8: Scene format 5

- **You get:** parts survive save and reopen.
- **Checks:** review passed.
- **Left:** a copied cache with new file times keeps its parts closed. A clone of a whole cloud did not reopen; fixed and tested in the real-app check.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 9: Cache protection

- **You get:** a cache with parts cannot be rebuilt by mistake.
- **Checks:** review found 7 points, all fixed.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

### ✅ Task 10: Row icon, docs, acceptance

- **You get:** parts are marked in the Scene panel.
- **Checks:** full gate and ignored tests passed. Real-app check passed after 1 fix: split, undo, redo, clone, save, reopen, Rebuild cache refused.
- **Left:** nothing.

Steps:
- ✅ Tests
- ✅ Implement
- ✅ Review
- ✅ Commit

---

## Plan 3: Split by class and range

⬜ Not written. Scope from the spec (not a task list):

- **Select points** by right-clicking a class.
- **Split by class:** one new cloud per ticked class.
- **Split by range:** points inside Low to High of a scalar field.

---

## Plan 4: Merge

⬜ Not written. It needs plan 2. Scope from the spec (not yet a task list):

- **Merge clouds or a folder** from the right-click or Edit menu.
- **Dialog:** name, folder, size estimate, optional `Source` field.
- **Kept:** colour, intensity, normals, extra attributes, classes and scalar fields.
- **Writes a new cache.** The originals are hidden, not removed.
- **Display > Scalar** also lists the fields stored in a cache.
- **Split by source** takes the merged cloud apart again.

---

[Spec](../../specs/round-12/split-clone-and-clip-switch.md) (approved 2026-12-17), [plan 1](plan-1-clip-boxes.md)
