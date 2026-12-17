# Introduction

Cirrus is a desktop application for viewing, cleaning, registering and
exporting large point clouds. It is built for terrestrial laser scanning (TLS),
drone photogrammetry and mobile (SLAM) scans of buildings and sites, and it
runs on an ordinary laptop with a dedicated graphics card.

This guide is task-oriented. Start with [Install](install.md) and the
[Interface tour](interface.md), then go to the chapter for the job at hand.
[Registration](registration/index.md) is the longest chapter and walks through
three complete workflows.

## Licence and citation

Cirrus is free software under the
[Apache License 2.0](https://github.com/eugeniomoreira-iaud/project-cirrus/blob/main/LICENSE).
If you redistribute it, keep its `NOTICE` file. If you use it in research or
published work, please cite it as described in
[CITATION.cff](https://github.com/eugeniomoreira-iaud/project-cirrus/blob/main/CITATION.cff).

## How Cirrus handles large clouds

A survey project can hold billions of points, more than fits in memory. Cirrus
never loads a whole cloud at once.

- **A cache on disk holds every point.** The first time you open a LAS, LAZ,
  E57 or PLY file, Cirrus converts it into an octree cache: a folder named
  after the source with the extension `.octree` (for example `church.laz`
  becomes `church.octree`), written next to the source file. The cache keeps
  all the points, sorted into a tree of nested cells. Later openings reuse the
  cache and take moments. The cache is in the Potree 2.0 format, so it also
  opens in the Potree web viewer.
- **The display shows a level of detail.** The viewport draws coarse cells
  for distant parts of the cloud and finer cells close to the camera, and
  streams cells from disk as you move. Zoom in to see full density. Tools that
  compute something (selections, filters, export, registration) read the full
  resolution from the cache, not only what is drawn.
- **Edits are layers.** Deleting or classifying points records the edit as a
  layer stored with your scene. Deleted points move into a hidden "Deleted"
  class and can be restored at any time.
- **The source is never modified.** Cirrus does not write to your LAS, LAZ, E57
  or PLY files. Moves, rotations, registrations, edits and classes live in the
  scene file. You get new files only when you export.

## Words used in this guide

- **Cloud**: one converted scan or dataset in the scene.
- **Scene**: the set of open clouds with their positions, edits, classes and
  measurements. You save it as a `.cirrus-scene` file.
- **Source units**: the units of the coordinates in the source file, usually
  metres. Cirrus does not convert units.
- **Pending selection**: points you have selected but not yet deleted or
  classified.
