# Files and formats

## Point cloud caches (`.octree`)

Each converted cloud is a folder named `<source name>.octree`, next to its
source file. It holds `metadata.json`, `hierarchy.bin` and `octree.bin` in the
Potree 2.0 format, and opens in the Potree web viewer as well as in Nebula.
While a conversion runs, the folder is named `<name>.octree.partial`.

A cache may hold a `normal` attribute: 12 bytes per point (three 32-bit
floats), estimated from the neighbouring points and unoriented, so a normal and
its opposite mean the same surface. Lighting uses it; a point with no normal
(all zeros) faces the camera.

The cache records the source files' path, size and modification time. If the
source changes, Nebula rebuilds the cache the next time it opens it. You can
delete a cache to free space; Nebula rebuilds it from the source when needed.
Deleting or rebuilding a cache loses the saved parts that use it (see
[Parts](#parts-part)): their points are record numbers in the old cache, so
they no longer open. Export a part you want to keep for good.

A cache made by [Merge](tools/merge.md) records no source file: it is the only
copy of its points, so it is never rebuilt or rewritten, and deleting it loses
the cloud. **Rebuild cache** is disabled for it, with the hint "Rebuild
disabled: this cache records no source file." Opening it with **Recompute
normals** on just opens it as it is. Nebula refuses only a conversion that would
write over it, for example opening a source file whose cache path is the merged
cache: that fails with "*path* is a merged cloud with no source file. Export it
first." The cache is protected whether or not it is open in the scene.

Its extra attributes, such as a **Source** field, are stored in the cache and
show in Display > Scalar. Exporting the cloud to LAS or LAZ writes the ones you
tick under **Scalar fields** in the [Export](tools/export.md#scalar-fields)
dialog. Keep the merged `.octree` folder.

## Scene file (`.nebula-scene`)

A scene is saved as a `.nebula-scene` file (JSON text), currently **version
5**. Nebula opens scene versions 1 to 5; older scenes open with the missing
parts at their defaults (the standard class table, no edits, scale 1, no
registrations or history).

The app was called Cirrus before version 0.6. Scenes from those versions
(`.cirrus-scene`, with a `.cirrus-edits` folder beside them) still open, and
new scenes are saved as `.nebula-scene`.

The scene stores:

- each cloud: its name, source and cache paths, a fingerprint of its source
  files, visibility, point size, colour mode, transform (translation,
  rotation, pivot, scale) and clip box;
- the camera, the memory limits and the eye-dome lighting settings;
- measurements;
- the class table;
- the saved views: each view's camera, cloud and folder visibility (folders
  carry stable IDs), colour modes, point sizes, clip boxes, class styles, look,
  step and hold seconds, and the path frame rate;
- the still and path render settings (`render_still`, `render_path`);
- edit layers, registration records, the reference cloud, and each cloud's
  transform history;
- analysis runs and the scalar fields they produced, with the field shown on each cloud and its range.

It does not store the undo history, the current selection, registration
sessions in progress, or the panel layout.

Paths are stored relative to the scene's folder when they share its drive, so
a project folder can be moved as a whole. Saving writes a temporary file first,
so a failed save never damages the previous scene.

### Edit layers (`.nebula-edits`)

Edits are saved in a folder next to the scene, `<scene name>.nebula-edits/`,
one `.layer` file per edit. Keep it with the scene file. If a layer cannot be
read, the scene opens without that edit and says so. If a cloud's source has
changed since an edit was made, that edit is disabled.

### Scalar fields (`.field`)

An analysis that produces a scalar field saves it as `<id>.field` in the same
edits folder, one little-endian 32-bit float per point, NaN meaning no value.
Removing an analysis run keeps its `.field` file while Ctrl Z or Ctrl Shift Z
can still bring the run back; the next save deletes files no run uses.

A new field starts as `nebula-fields/c2c-<time>.field` in the system temp
folder. Save and Save As copy it into the edits folder as `<id>.field`, so each
scene keeps its own copy. A Visible part preview is never written.

### Parts (`.part`)

A cloud made by **Split** or **Clone** is a part: it reads another cloud's
`.octree` cache and has no files of its own outside the scene. A split part
saves the record numbers of its points as `<cloud id>.part` in the edits
folder; a clone of a whole cloud needs no file. Until the scene is saved, a
part lives only in memory. Opening the `.octree` folder alone shows all the
points of the cache.

If the `.part` file is missing or unreadable, or the cache changed since the
scene was saved, the part does not open: the Scene panel lists it with a
warning, and saving keeps its entry and file untouched. While a part in the
scene uses a cache, any conversion that would write that cache is refused.

Scenes saved by this version may contain history steps (Move, Rotate) that
earlier builds cannot read.

## Layout file (`layout.json`)

Nebula saves the dock arrangement, the icon-strip mode, the dock width and the
member shown on each rail group in `layout.json`:

| System | Path |
|---|---|
| Windows | `%LOCALAPPDATA%\Nebula\layout.json` |
| macOS | `~/Library/Application Support/Nebula/layout.json` |
| Linux | `~/.local/share/Nebula/layout.json` (or `$XDG_DATA_HOME/Nebula`) |

If the file is unreadable, Nebula starts with the default layout and shows
"Layout reset: …" in the status line. **Window > Reset layout** restores the
default at any time. Debug logs are in the `logs` folder beside it.

The first time a newer version starts, it renames the data folder of the
earlier Cirrus name (`Cirrus`) to `Nebula`, so your layout and logs carry over.

## Exported files

| Output | Name | Where |
|---|---|---|
| LAS or LAZ, one per cloud | `<cloud name>.las` / `.laz` | The folder chosen in the Export dialog |
| LAS or LAZ, merged | `<scene name>.las` / `.laz` | Same |
| Processing report with an export | `<file>.report.md` | Next to each exported file |
| Processing report alone | `<scene name> report.md` (default) | Where you save it |
| Transform history | `<cloud name> transforms.csv` (default) | Where you save it |

Exports are LAS 1.4, point format 7 (with RGB) or 6. See [Export](tools/export.md).

## Registration report folder

A registration report is a folder you choose, which must be empty:

```
my-report/
  report.md
  chart-1-convergence.svg
  chart-2-overlap.svg
  chart-3-residuals.svg
  chart-4-pairs.svg
  chart-5-scale.svg
  pairs.csv
  parameters.csv
  sampling.csv
  iterations.csv
  passes.csv
  summary.csv
  histogram.csv
```

Charts and CSV files appear only when they apply: a registration without
refinement has no convergence, overlap, sampling or iteration files, and the
scale chart needs an estimated scale. Chart numbers follow the charts present. `passes.csv` is written in Automatic
mode only.
See [Registration report](registration/report.md).
