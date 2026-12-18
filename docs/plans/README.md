# Specs and plans: what is done

Rounds 02 to 14 were written under the earlier name, so their crate paths read `cirrus-*`.

Status as of 2026-12-18, taken from each round's `PROGRESS.md`, the acceptance records and the git history. See also the general [documentation index](../README.md).

- **done**: every task row's status says done, even if a smoke or owner check is still owed (listed as open).
- **partly**: at least one task row's status is not done (pending, open, or smoke pending only).
- **not started**: no implementation work.

Finished rounds are in `done/`, superseded or historical documents in `obsolete/`; rounds 02, 04, 12, 13, 14 and 15 are still open.



Finished tasks over listed tasks. A task with a smoke or evidence check still owed is not finished. Round 01 has no plan file and is not counted.

```
All       🟩🟩🟩🟩🟩🟩🟩🟩🟩⬜  325/343

Round 02  🟩🟩🟩🟩🟩⬜⬜⬜⬜⬜  15/28
Round 03  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  27/27
Round 04  🟩🟩🟩🟩🟩🟩🟩🟩🟩⬜  39/40
Round 05  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  33/33
Round 06  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  71/71
Round 07  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  25/25
Round 08  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  40/40
Round 09  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  22/22
Round 10  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  9/9
Round 11  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  4/4
Round 12  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟨  26/27
Round 13  🟩🟩🟩🟩🟩🟩🟩🟨⬜⬜  3/4
Round 14  🟩🟩🟩🟩🟩🟩🟩🟩🟨⬜  4/5
Round 15  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟨  7/8
```

## Still open across rounds

1. **Mac checks:** v0.3.0 and v0.4.0 are released, but the [Mac checklist](../release/v0.3.0-mac-checklist.md) is still mostly unticked, including its finding that macOS may show an in-window menu bar.
2. **Real-GPU and reference-laptop acceptance:** [round 02 orbit evidence](../round-02-acceptance.md) is all pending, round 04 owner acceptance is pending, and the laptop columns for [round 08](../round-08-acceptance/README.md) and [round 09](../round-09-acceptance/README.md) are empty.
3. **2B+ project acceptance:** [round 05](#round-05), [round 08](#round-08), [round 09](#round-09).
4. **Owner real-app checks** (rounds 02, 03 and 05 to 09, including picking in the side-by-side view): listed in the [Mac checklist](../release/v0.3.0-mac-checklist.md), sections 2 to 5, the [divergence log](../design/divergences.md) and each round's `PROGRESS.md`.
5. **Missed speed targets** (desktop run, [round 09 record](../round-09-acceptance/README.md) and [round 08 record](../round-08-acceptance/README.md)):
   - Vegetation: 1.71 M candidate points/s at 10 M (target 5 M).
   - Ground: met at 10 M (43.7 M points/s), missed at 1 M (19.2 M points/s; target 30 M). Commit `70d2287`.
   - M3C2: met at 10 M, missed at 1 M (176 k core points/s; target 200 k).
6. **GPU cloud-to-cloud distance** (round 08 plan 03) is deferred; no plan file ([round 08](#round-08)).
7. **Comparisons with CloudCompare and py4dgeo** for M3C2, plane fit, plane detection and registration. Only C2C has been compared.
8. **Filter performance follow-ups:** the default spacing still comes from the deepest octree level and filters are still capped at 4 threads ([round 03](#round-03)).
9. **GPU memory probes** have not been run on Windows (DXGI), Linux (Vulkan) or Intel Mac ([round 03](#round-03) handoff).
10. **Geometric features on real hardware:** laptop and 2B+ runs are owed ([acceptance](../round-11-acceptance.md)).
11. **Deferred UI features and parked minor findings:** `defer` rows in the [divergence log](../design/divergences.md) and the "parked" notes in each `PROGRESS.md`.

## Round 01

Out-of-core storage and conversion. Spec: [cirrus-core design](../specs/done/round-01/2026-09-03-cirrus-core-design.md). Implemented, with no plan file.

## Round 02

Desktop viewer, performance tiers, uniform point density.

| Status | Open | Recorded in |
|---|---|---|
| partly | Plan 04 task 2 (real-GPU evidence); smoke checks in plans 02 to 05 | [PROGRESS](round-02/PROGRESS.md), [acceptance](../round-02-acceptance.md) |

- Specs: [desktop viewer](../specs/round-02/desktop-viewer-design.md), [performance tiers](../specs/round-02/performance-tiers-design.md), [UI redesign](../specs/obsolete/round-02/ui-redesign-design.md), [uniform density](../specs/round-02/uniform-density-design.md)
- Plans: [00 overview](round-02/00-overview.md), [01 viewer](round-02/01-viewer.md), [02 workflows](round-02/02-workflows.md), [03 tools](round-02/03-tools.md), [04 acceptance](round-02/04-acceptance.md), [05 performance](round-02/05-performance.md), [06 uniform density](round-02/06-uniform-density.md)
- Notes: [session handoff](obsolete/round-02/HANDOFF.md) (historical)

## Round 03

Classes, non-destructive editing, noise filters, LAS export.

| Status | Open | Recorded in |
|---|---|---|
| done | Smoke checks for plan 04 task 6 and plan 05 task 5; filter performance follow-ups; GPU memory probes on other platforms | [PROGRESS](done/round-03/PROGRESS.md) |

- Specs: [editing and classes](../specs/done/round-03/editing-classes-design.md), [editing UX](../specs/done/round-03/editing-ux-design.md), [adaptive memory](../specs/done/round-03/adaptive-memory-design.md)
- Plans: [01 classes](done/round-03/01-classes.md), [02 edit layers](done/round-03/02-edit-layers.md), [03 select-first editing](done/round-03/03-select-first-editing.md), [03b adaptive memory](done/round-03/03b-adaptive-memory.md), [04 filters](done/round-03/04-filters.md), [05 LAS export](done/round-03/05-las-export.md)
- Notes: [filter citations](done/round-03/04-filters-citations.md), [filter handoff](obsolete/round-03/04-filters-handoff.md) (historical), [filter performance](done/round-03/04-filters-performance-notes.md)

## Round 04

Design system adoption.

| Status | Open | Recorded in |
|---|---|---|
| partly | Plan 05 task 8: owner acceptance and round close | [PROGRESS](round-04/PROGRESS.md) |

- Spec: [design system adoption](../specs/round-04/design-system-adoption-design.md)
- Plans: [01 foundation](round-04/01-foundation.md), [02 chrome](round-04/02-chrome.md), [03 viewport and tools](round-04/03-viewport-tools.md), [04 dialogs and states](round-04/04-dialogs-states.md), [05 reconciliation](round-04/05-reconciliation.md)

## Round 05

Registration, operation reports, transform history.

| Status | Open | Recorded in |
|---|---|---|
| done | 2B+ orbit, cancel and memory checks; residual-map timings; CloudCompare comparison; board 07 comparison; weak outlier flag at 4 to 5 pairs | [PROGRESS](done/round-05/PROGRESS.md) |

- Specs: [operations roadmap](../specs/done/round-05/operations-roadmap.md) (rounds 05 onward), [registration](../specs/done/round-05/registration-design.md), [register split](../specs/done/round-05/registration-split.md)
- Plans: [01 transform scale](done/round-05/01-transform-scale.md), [02 registration engine](done/round-05/02-registration-engine.md), [03 operation report](done/round-05/03-operation-report.md), [04 Register tool](done/round-05/04-register-tool.md), [05 charts](done/round-05/05-register-charts.md), [06 register split](done/round-05/06-register-split.md)

## Round 06

Handles, dock, clip boxes, menus, cloud tree, measures, sections, DXF, orthophoto, georeference, side-by-side pairs.

| Status | Open | Recorded in |
|---|---|---|
| done | Owner real-app checks for each plan; macOS menu checks; picking in the side-by-side view | [PROGRESS](done/round-06/PROGRESS.md), [Mac checklist](../release/v0.3.0-mac-checklist.md) |

- Specs: [toolbars](../specs/done/round-06/toolbars.md), [clip box](../specs/done/round-06/clip-box.md), [clip box drafts](../specs/done/round-06/clip-box-drafts.md), [macOS menus](../specs/done/round-06/macos-menus.md), [cloud tree](../specs/done/round-06/cloud-tree.md), [extract and document](../specs/done/round-06/extract-and-document.md), [pairs side by side](../specs/done/round-06/pairs-side-by-side.md)
- Plans (there is no plan 06): [01 handles](done/round-06/01-handles-and-select.md), [02 dock and tools](done/round-06/02-dock-and-grouped-tools.md), [03 clip box](done/round-06/03-clip-box.md), [04 macOS menus](done/round-06/04-macos-menus.md), [05 cloud tree](done/round-06/05-cloud-tree.md), [07 clip box drafts](done/round-06/07-clip-box-drafts.md), [08 measures](done/round-06/08-measures.md), [09 Results and Section](done/round-06/09-results-and-section.md), [10 section output](done/round-06/10-section-output.md), [11 orthophoto](done/round-06/11-orthophoto-export.md), [12 georeference](done/round-06/12-georeference.md), [13 pairs side by side](done/round-06/13-pairs-side-by-side.md)

## Round 07

Quality render, looks, normals and light, camera path.

| Status | Open | Recorded in |
|---|---|---|
| done | Real-app checks (Render dialog, preview, light, scrubbed path); church renders; 10-second path; Mac and integrated-GPU timings | [PROGRESS](done/round-07/PROGRESS.md) |

- Spec: [render and camera path](../specs/done/round-07/render-and-camera-path.md), with its [spike code](../specs/done/round-07/spike/hq-spike.rs)
- Plans: [01 render core](done/round-07/01-render-core.md), [02 looks and presets](done/round-07/02-looks-and-presets.md), [03 normals and light](done/round-07/03-normals-and-light.md), [04 views and path](done/round-07/04-views-and-path.md)

## Round 08

Scalar fields, C2C, M3C2, flatness, plane detection, overlap thinning.

| Status | Open | Recorded in |
|---|---|---|
| done (GPU C2C deferred) | GPU C2C; M3C2 at 1 M; laptop and 2B+ acceptance; comparisons; real-app checks | [PROGRESS](done/round-08/PROGRESS.md), [acceptance](../round-08-acceptance/README.md) |

LAS export with fields missed its target at round close and is met in the later desktop run (21.5 M points/s).

- Spec: [analyse](../specs/done/round-08/analyse.md)
- Plans (plan 03 was not written): [01 scalar fields](done/round-08/01-scalar-fields-and-results.md), [02 C2C](done/round-08/02-c2c.md), [04 M3C2](done/round-08/04-m3c2.md), [05 plane fit](done/round-08/05-plane-fit-and-snapping.md), [06 planes and thinning](done/round-08/06-planes-thinning-acceptance.md)

## Round 09

Ground, height above ground, vegetation, contours, geometric segmentation.

| Status | Open | Recorded in |
|---|---|---|
| done | Vegetation target; ground at 1 M; laptop and 2B+ acceptance; real-app checks | [PROGRESS](done/round-09/PROGRESS.md), [acceptance](../round-09-acceptance/README.md) |

- Spec: [classify](../specs/done/round-09/classify.md)
- Plans: [01 ground](done/round-09/01-ground.md), [02 height and vegetation](done/round-09/02-hag-and-vegetation.md), [03 contours](done/round-09/03-contours.md), [04 segment planes](done/round-09/04-segment-planes.md)

## Round 10

Automatic Fine align. The meshing work the roadmap once called round 10 is on hold.

| Status | Open | Recorded in |
|---|---|---|
| done | None recorded; real data was run on the SLAM pair and a drone mesh | [PROGRESS](done/round-10/PROGRESS.md) |

- Spec: [automatic Fine align](../specs/done/round-10/auto-fine-align.md)
- Plan: [01 automatic Fine align](done/round-10/01-auto-fine-align.md)

## Round 11

Geometric features as scalar fields.

| Status | Open | Recorded in |
|---|---|---|
| done (v0.4.0) | Laptop and 2B+ runs | [PROGRESS](done/round-11/PROGRESS.md), [acceptance](../round-11-acceptance.md) |

- Spec: [geometric features](../specs/done/round-11/geometric-features.md)
- Plan: [geometric features](done/round-11/plan.md)

## Round 12

Split and clone without files, merge, split by class and range, clip box checkboxes.

| Status | Open | Recorded in |
|---|---|---|
| partly | Plan 4: tasks 1 to 8 done; task 9 (docs and gate done, real-app check left) | [PROGRESS](round-12/PROGRESS.md) |

- Spec: [split, clone and clip switch](../specs/round-12/split-clone-and-clip-switch.md)
- Plan: [1 clip box checkboxes](round-12/plan-1-clip-boxes.md)

## Round 13

Export the fields a cloud stores, and choose which fields to export.

| Status | Open | Recorded in |
|---|---|---|
| partly | Plan 1: tasks 1 to 3 done; task 4 (docs and gate done, real-app check left) | [PROGRESS](round-13/PROGRESS.md) |

- Spec: [export stored fields](../specs/round-13/export-stored-fields.md)
- Plan: [1 export stored fields](round-13/plan-1-export-fields.md)

## Round 14

Find clutter in a room scan: Analyse > Find clutter… groups the points that are not on the Planes run's planes into objects and assigns the ticked ones to the class Clutter.

| Status | Open | Recorded in |
|---|---|---|
| partly | Plan 1: tasks 1 to 4 done; task 5 (docs and gate done, real-app check left; the owner deferred it until after the rename round) | [PROGRESS](round-14/PROGRESS.md) |

- Spec: [clutter finder](../specs/round-14/clutter-finder.md)
- Plan: [1 clutter finder](round-14/plan-1-clutter-finder.md)
