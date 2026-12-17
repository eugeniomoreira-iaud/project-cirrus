# Opening clouds

## Formats

Cirrus opens:

- **LAS and LAZ** files, including their classification codes;
- **E57** files;
- **PLY** files, binary or ASCII;
- an existing Cirrus or Potree 2.0 cache: a `.octree` folder, or the
  `metadata.json` inside it.

Cirrus reads position, colour (RGB), intensity, normals when present, and
other per-point values. Only LAS and LAZ carry classification; points from
E57 and PLY start as class 0, "Never classified".

## Open a scan

1. Choose **File > Open cloud…** (Ctrl O), click **Open cloud…** on the
   welcome card, click **+** in the Scene panel, or drag files onto the
   window.
2. The **Open** dialog lists the files to open. Click **Add files…** to add
   more, one per click. Dropped files are all added at once.
3. Click **Open N clouds**.

![The Open dialog with the Advanced section expanded](images/open_dialog.png)

Files without a cache are converted first. The cache is written next to each
source file, as `<name>.octree`. Clouds appear one by one as they become
ready.

To open a cache directly, choose **File > Open .octree folder…**, or drop the
folder or its `metadata.json` onto the window. It opens at once, with no
dialog and no conversion. A cache opens even if its source file is no longer
there.

## Conversion settings

The **Advanced** section of the Open dialog has these settings:

- **Memory limit** (GiB): how much memory the conversion may use.
- **Threads**: how many processor cores it may use.
- **Estimate normals** (on by default): estimates a surface normal for every
  point when the source has none. Lighting in the [Render](tools/render.md)
  tool needs normals. Without it the cloud converts as before and renders flat.
- **Recompute normals**: estimates them even when the source has normals.

From the command line, `cirrus-convert --normals` estimates normals and
`--recompute-normals` replaces the source's own. A cache converted without
normals is converted again once when normals are requested.

Cirrus suggests values when it starts: memory is the smaller of 60 % of the
computer's total memory and 80 % of the memory free right now; threads is the
number of logical cores minus one. Click **Suggest from free memory and
cores** to recompute them, for example after closing other programs. The
values apply to this session only.

Lower the memory limit if other heavy programs must keep running during the
conversion. If a conversion fails for lack of memory, the error message has a
**Conversion settings…** button: raise the memory limit and try again.

## Conversion progress

![The first conversion in progress](images/first_conversion.png)

The first cloud shows a progress card in the middle of the viewport. Later
clouds show progress in their Scene panel row. The status line shows the
current job, and the jobs button at its right lists every job with a cancel
button. Cirrus converts one file at a time and queues the rest.

## Reusing and rebuilding the cache

Cirrus reuses a cache when the source file's path, size and modification time
still match the ones recorded in the cache. If the source changed, the cache
is rebuilt automatically.

To force a rebuild, right-click the cloud in the Scene panel and choose
**Rebuild cache**. This is needed, for example, to import classification into
a cache made by an older version of Cirrus. Rebuild works only for a cache
made from a single source file.

## When the cache cannot be written

If the folder next to the source is read-only (a network share or a DVD, for
example), Cirrus shows an error with a **Choose destination…** button. Pick
another folder for the cache.

![The error shown when the cache cannot be written](images/error_toast.png)

## The Scene panel

Each opened cloud has a row in the Scene panel. Click the eye to show or hide
it. Click a row to select the cloud; Shift-click or Ctrl-click to add or
remove it from the selection. Right-click a row for:

- **Fit**, **Rename**, **Show only this**, **Hide**;
- **Clone** and **Export…** (see [Cloning a cloud](tools/select.md#cloning-a-cloud));
- **Rebuild cache**;
- **Use as reference** (see [Registration](registration/concepts.md));
- **Remove from scene**, after a confirmation. The file on disk is kept.

## Saving the scene

Choose **File > Save scene** (Ctrl S) to save the clouds, their positions,
edits, classes and measurements as a `.cirrus-scene` file. See
[Files and formats](files.md) for what it contains.

![The prompt on closing with unsaved changes](images/unsaved_changes.png)

If a cloud's cache has been moved or renamed when you open a scene, the Scene
panel shows a warning. Click **Relink…** and choose the cloud's `.octree`
folder to keep its edits and measurements, or **Remove from scene**.

![A cloud whose cache was moved](images/missing_source.png)
