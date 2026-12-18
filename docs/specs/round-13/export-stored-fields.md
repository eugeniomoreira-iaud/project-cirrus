# Round 13: export the fields a cloud stores, and choose which fields to export

Status: draft, 2026-12-18. Waiting for the owner's approval.

## Why

A merged cloud keeps its scalar fields and a **Source** field inside its cache, as
extra attributes of the octree. So does any cloud converted from a LAS with
extra bytes. **Export LAS/LAZ** ignores them: it writes only the fields saved in
`.field` files, and only as one all-or-nothing checkbox. Merge refuses to
rewrite its cache and tells the user to "Export it first", which loses every
stored field without a word.

CloudCompare lists the scalar fields in its LAS export dialog and lets the user
tick the ones to write. Cirrus should do the same.

## Goals

- Export can write any scalar field of a cloud: the fields saved in `.field`
  files and the extra attributes stored in the cache.
- The Export dialog lists those fields, each with its own checkbox, so the
  user chooses exactly which to write.
- Merging a cloud, exporting it and opening the LAS in another program gives the
  same field values, with the same names.

## Not in scope

- Reading extra bytes of types other than float. Stored fields are the cache's
  single-value float attributes, as Display lists them.
- Writing fields as anything but LAS extra bytes (a LAS field such as
  intensity is not remapped).
- Units. A stored field has none; a field from a run keeps its run title as
  its description, as now.
- A per-field name or type editor. The name is the field's name.

## What the user sees

In **Export LAS/LAZ**, the **Include scalar fields** checkbox becomes a
**Scalar fields** list under Format:

- one row per field of the chosen clouds, with a checkbox and the name; a field
  that is in only some of the clouds says "in 2 of 3 clouds"; the others get NaN;
- **All** and **None** buttons;
- all fields start ticked. The ticks last for the session; a name that no
  longer exists is dropped;
- fields that cannot export are shown greyed with the reason ("not current",
  "preview only", "file missing"), as the report lists them now;
- a name over 32 bytes is cut, as LAS requires. Two names that become equal
  after the cut get " 2", " 3". The row's tooltip shows the written name.

When a stored field and a run field have the same name, one field is written,
and its values come from the run field, the newer of the two.

The processing report lists each written field and where it came from (a run,
or "stored in the cache").

## Constraints

- A field value follows its point: in a part (masked octree), in a cloud with
  a transform, in a cloud with deleted points.
- A cloud without a field writes NaN for it (the no-data value in the LAS
  descriptor, as now).
- No existing export option or file layout changes when no stored field is
  ticked.
- The docs stop saying that export drops stored fields.

## Acceptance

- Merge two clouds with fields, export the result, read the LAS back: the
  field names and values match the merged cloud's.
- Convert a LAS with an extra byte, export it: the extra byte comes back.
- Untick a field in the dialog: it is not in the file.
- A part of a merged cloud exports only its own points' values.

## Decisions

1. One list covers run fields and stored fields; the user does not need to
   know which is which. The report records it.
2. The selection is by field name, not per cloud.
3. Name collisions: run field wins; truncation collisions are numbered.
