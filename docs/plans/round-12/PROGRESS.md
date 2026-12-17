# Round 12 progress

```
Round 12  🟩🟩🟩🟩🟩⬜⬜⬜⬜⬜  2/4

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  2/2
Plan 2    ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  not written
Plan 3    ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  not written
```

Updated 2026-12-17. Plan 1 is committed (`a6dbedc`), not pushed.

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

## Plan 2: Split, Clone, Split by class and range

⬜ Not written. It is written after plan 1 is verified. Scope from the spec (not yet a task list):

- **Split:** instant, writes no file. The new cloud holds only the selected points.
- **Clone:** same points, edits, classes and settings.
- **Undo:** one Ctrl Z removes the split or clone.
- **Saving:** scene format 5, one `.part` file per part.
- **Safety:** a cache with open parts cannot be rebuilt.
- **Split by class:** one new cloud per ticked class.
- **Split by range:** points inside Low to High of a scalar field.
- **Select points:** right-click a class.
- **Check every tool:** analysis, filters, export and picking must ignore points outside a part.

---

## Plan 3: Merge

⬜ Not written. It needs plan 2. Scope from the spec (not yet a task list):

- **Merge clouds or a folder** from the right-click or Edit menu.
- **Dialog:** name, folder, size estimate, optional `Source` field.
- **Kept:** colour, intensity, normals, extra attributes, classes and scalar fields.
- **Writes a new cache.** The originals are hidden, not removed.
- **Display > Scalar** also lists the fields stored in a cache.
- **Split by source** takes the merged cloud apart again.

---

[Spec](../../specs/round-12/split-clone-and-clip-switch.md) (approved 2026-12-17), [plan 1](plan-1-clip-boxes.md)
