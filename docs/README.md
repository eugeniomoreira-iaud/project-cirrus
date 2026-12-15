# Cirrus documentation index

- **User manual:** [site/src](site/src/SUMMARY.md), published at <https://eugeniomoreira-iaud.github.io/project-cirrus/>. [desktop-viewer.md](desktop-viewer.md) points there.
- **Repository rules** (plans, specs, progress, gate): [AGENTS.md](../AGENTS.md), sections 7 and 8. Specs live in `specs/round-NN/`, plans in `plans/round-NN/`, one `PROGRESS.md` per round. Status in each spec header was last checked 2026-12-13.

## Specs

| Round | Spec | Title | Status | Implemented by |
|---|---|---|---|---|
| 01 | [2026-09-03-cirrus-core-design.md](specs/round-01/2026-09-03-cirrus-core-design.md) | cirrus-core storage and conversion | implemented | no plan file |
| 02 | [desktop-viewer-design.md](specs/round-02/desktop-viewer-design.md) | Desktop point-cloud viewer | implemented; real-GPU acceptance pending | round 02 plans 01 to 04 |
| 02 | [ui-redesign-design.md](specs/round-02/ui-redesign-design.md) | Viewer UI redesign and eye-dome lighting | implemented; theme and layout superseded by round 04 | round 02 (see PROGRESS) |
| 02 | [performance-tiers-design.md](specs/round-02/performance-tiers-design.md) | Performance tiers | implemented; limits replaced by `adaptive-memory-design.md` | round 02 plan 05 |
| 02 | [uniform-density-design.md](specs/round-02/uniform-density-design.md) | Uniform on-screen density | implemented | round 02 plan 06 |
| 03 | [editing-classes-design.md](specs/round-03/editing-classes-design.md) | Non-destructive cleaning, classes, LAS export | implemented; amended by `editing-ux-design.md` | round 03 plans 01, 02, 04, 05 |
| 03 | [editing-ux-design.md](specs/round-03/editing-ux-design.md) | Select-first editing and class tree | implemented | round 03 plan 03 |
| 03 | [adaptive-memory-design.md](specs/round-03/adaptive-memory-design.md) | Adaptive render memory | implemented | round 03 plan 03b |
| 04 | [design-system-adoption-design.md](specs/round-04/design-system-adoption-design.md) | Design system adoption | implemented; owner acceptance pending | round 04 plans 01 to 05 |
| 05 | [operations-roadmap.md](specs/round-05/operations-roadmap.md) | Operations roadmap, rounds 05 to 10 | roadmap; round 05 done, 06 onward planned | none (roadmap) |
| 05 | [registration-design.md](specs/round-05/registration-design.md) | Registration | implemented; partly superseded by `registration-split.md` | round 05 plans 01 to 05 |
| 05 | [registration-split.md](specs/round-05/registration-split.md) | Register split and transform history | implemented | round 05 plan 06 |
| 06 | [toolbars.md](specs/round-06/toolbars.md) | Tools and panels (designed during round 05 time) | implemented | round 06 plan 02 |
| 06 | [clip-box.md](specs/round-06/clip-box.md) | Scene and cloud clip boxes | implemented | round 06 plan 03 |
| 06 | [macos-menus.md](specs/round-06/macos-menus.md) | Native menus on macOS | implemented | round 06 plan 04 |
| 06 | [cloud-tree.md](specs/round-06/cloud-tree.md) | Quick cloud remove and folders | implemented | round 06 plan 05 |
| 06 | [clip-box-drafts.md](specs/round-06/clip-box-drafts.md) | Clip box drafts with Save, cloud box yaw | implemented | round 06 plan 07 |
| 06 | [pairs-side-by-side.md](specs/round-06/pairs-side-by-side.md) | Align by pairs: two clouds side by side | draft | round 06 plan 06 |
| 06 | [extract-and-document.md](specs/round-06/extract-and-document.md) | Extract and document: measures, Results, sections, DXF, orthophoto, georeference | draft | round 06 plans 08 to 12 |
| 07 | [render-and-camera-path.md](specs/round-07/render-and-camera-path.md) | Quality render, looks and camera path | approved 2026-12-14 | none yet |

## Plans

Each round has a `PROGRESS.md` with task rows and short SHAs.

| Round | Plan | Title | Status | Commits |
|---|---|---|---|---|
| 02 | [00-overview](plans/round-02/00-overview.md) | Shared contract | reference | [PROGRESS](plans/round-02/PROGRESS.md) |
| 02 | [01-viewer](plans/round-02/01-viewer.md) | First usable viewer | done | `bc5d549`..`116bc94` |
| 02 | [02-workflows](plans/round-02/02-workflows.md) | Workflows | done, smoke pending | `2f672a0`..`9b78cd9` |
| 02 | [03-tools](plans/round-02/03-tools.md) | Scene tools | done, smoke pending | `0544868`..`2d890cb` |
| 02 | [04-acceptance](plans/round-02/04-acceptance.md) | Acceptance and handoff | in progress (real-GPU evidence open) | `05040ab`..`a29eceb` |
| 02 | [05-performance](plans/round-02/05-performance.md) | Performance tiers, developer log | done, smoke pending | `a009829`, `220211e` |
| 02 | [06-uniform-density](plans/round-02/06-uniform-density.md) | Uniform density | done | `5c914f9` |
| 02 | [HANDOFF](plans/round-02/HANDOFF.md) | Session handoff, 2026-09-06 | historical | n/a |
| 03 | [01-classes](plans/round-03/01-classes.md) | Classification foundation | done | `2854c00`..`b7e59fd` |
| 03 | [02-edit-layers](plans/round-03/02-edit-layers.md) | Edit layers, lasso, plane | done (task 5 superseded by plan 03) | `6ad7433`..`dd2b2e8` |
| 03 | [03-select-first-editing](plans/round-03/03-select-first-editing.md) | Select-first editing, class tree | done | `4482c63`..`8f9470c` |
| 03 | [03b-adaptive-memory](plans/round-03/03b-adaptive-memory.md) | Adaptive render memory | done | `f637ead`, `1ee10bb` |
| 03 | [04-filters](plans/round-03/04-filters.md) | Noise filters | done, smoke pending | `309e95a`..`e9b6809` |
| 03 | [05-las-export](plans/round-03/05-las-export.md) | LAS export | done, smoke pending | `a96efc0`..`5604721` |
| 03 | 04-filters-citations, -handoff, -performance-notes | Plan 04 support notes (in [plans/round-03](plans/round-03/)) | reference | n/a |
| 04 | [01-foundation](plans/round-04/01-foundation.md) | Design foundation, check harness | done | `ae94fe7`..`b116794` |
| 04 | [02-chrome](plans/round-04/02-chrome.md) | Chrome | done | `848ff8f`..`d60ad45` |
| 04 | [03-viewport-tools](plans/round-04/03-viewport-tools.md) | Viewport and tools | done | `1fd997b`..`3374e59` |
| 04 | [04-dialogs-states](plans/round-04/04-dialogs-states.md) | Dialogs and states | done | `6d6bc24`..`7dc2187` |
| 04 | [05-reconciliation](plans/round-04/05-reconciliation.md) | Reconciliation, closes round 04 | in progress (task 8 owner acceptance pending) | `fd25afb`..`7d07103` |
| 05 | [01-transform-scale](plans/round-05/01-transform-scale.md) | Transform scale | done | `60231cd`..`76ef907` |
| 05 | [02-registration-engine](plans/round-05/02-registration-engine.md) | Registration engine | done | `1b9aef5`..`fd907b7` |
| 05 | [03-operation-report](plans/round-05/03-operation-report.md) | Operation report and records | done | `a4ff3f2`..`d6c808a` |
| 05 | [04-register-tool](plans/round-05/04-register-tool.md) | Register tool | done | `46aa849`..`9da3a30` |
| 05 | [05-register-charts](plans/round-05/05-register-charts.md) | Charts, residual map, release prep | done | `ea176d1`..`62533c6` |
| 05 | [06-register-split](plans/round-05/06-register-split.md) | Register split, transform history | done | `877bc6a`..`5e3f966` |
| 06 | [01-handles-and-select](plans/round-06/01-handles-and-select.md) | Transform handles, cloud selection | done | `13f1fbe`..`15cdd17` |
| 06 | [02-dock-and-grouped-tools](plans/round-06/02-dock-and-grouped-tools.md) | Dock, grouped tool rail, icons | done | `d91e9f7`..`4573aa8` |
| 06 | [04-macos-menus](plans/round-06/04-macos-menus.md) | Native menus on macOS | done | `75154c0`..`9f7517d` and docs |
| 06 | [05-cloud-tree](plans/round-06/05-cloud-tree.md) | Quick cloud remove and folders | done | `cccd7bf`..`6ef5ece` |
| 06 | [08-measures](plans/round-06/08-measures.md) | Measures: polyline, area, height | done | `7034d84`..`db13a60` and docs |
| 06 | [09-results-and-section](plans/round-06/09-results-and-section.md) | Results panel and Section tool | done | `a8d3490`..`a1d6e8d` and docs |
| 06 | [10-section-output](plans/round-06/10-section-output.md) | Section extraction, line fitting and DXF | done | `91b0423`..task 7 and docs |
| 06 | [11-orthophoto-export](plans/round-06/11-orthophoto-export.md) | Orthophoto export | done | `a498fd8`..task 8 and docs |
| 06 | [12-georeference](plans/round-06/12-georeference.md) | Georeference and EPSG | done | `8f1b1f1`..task 6 and docs |
| 08 | [01-scalar-fields-and-results](plans/round-08/01-scalar-fields-and-results.md) | Scalar fields, Results analysis rows, LAS extra bytes | done | `782e4df`..task 8 and docs |
| 08 | [02-c2c](plans/round-08/02-c2c.md) | Cloud-to-cloud distance on the CPU, Analyse menu, Recompute | done | `df10234`..task 9 and docs |
| 08 | [04-m3c2](plans/round-08/04-m3c2.md) | M3C2 distance on the CPU, core points, LoD | done | `da47ccb`..task 6 and docs |
| 08 | [05-plane-fit-and-snapping](plans/round-08/05-plane-fit-and-snapping.md) | Flatness and verticality, plane snapping in Measure | done | `1fbd49b`..task 8 and docs |
| 08 | [06-planes-thinning-acceptance](plans/round-08/06-planes-thinning-acceptance.md) | Plane detection, overlap thinning, round-close measurements | done | `dc400b5`..task 9 and docs |
| 06 | [07-clip-box-drafts](plans/round-06/07-clip-box-drafts.md) | Clip box drafts, cloud box yaw | done | `d951db2`..`38ff58d` and docs |

Progress trackers: [round 02](plans/round-02/PROGRESS.md), [03](plans/round-03/PROGRESS.md), [04](plans/round-04/PROGRESS.md), [05](plans/round-05/PROGRESS.md), [06](plans/round-06/PROGRESS.md), [08](plans/round-08/PROGRESS.md).

## Design

| File | Content |
|---|---|
| [design/design-system.md](design/design-system.md) | Canonical design system (wins over the artifact boards) |
| [design/divergences.md](design/divergences.md) | Log of app-versus-design differences and owner rulings |
| [design/tool-icons.md](design/tool-icons.md) | Tool icons revision 2 (implemented, round 06 plan 02) |
| [design/brand/](design/brand/) | Ring mark SVGs, `cirrus.ico`, `make_brand.py` |

## Research and reference

| File | Content |
|---|---|
| [research/point-cloud-operations-survey.md](research/point-cloud-operations-survey.md) | Algorithm survey behind the operations roadmap |
| [potree-compat.md](potree-compat.md) | Potree 2.0 layout compatibility |
| [round-02-acceptance.md](round-02-acceptance.md) | Round 02 acceptance protocol; evidence pending |
| [round-02-perf-warp.md](round-02-perf-warp.md) | Round 02 performance report on WARP |
