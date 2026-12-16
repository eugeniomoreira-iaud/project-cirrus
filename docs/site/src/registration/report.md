# Registration report

A registration report documents one registration so that someone else can
check or repeat it.

## Exporting it

- From Fine align's **Review** step, click **Export report…**. This works
  before you apply; the report then says "not applied yet".
- After applying, use the **Export report…** link in the Inspector's
  **Registration** section.

Choose an **empty** folder. Cirrus writes the files straight into it and
refuses a folder that already holds files.

## Files

| File | Contents |
|---|---|
| `report.md` | The report, in Markdown |
| `chart-1-convergence.svg` … | The charts, numbered in order, only those that apply (convergence, overlap, residuals, pairs, scale) |
| `pairs.csv` | Each pair: target and moving coordinates, pick precision, error after pairs and after refinement |
| `parameters.csv` | Every setting used |
| `sampling.csv` | Points read and kept per level and cloud (refinement only) |
| `passes.csv` | Automatic mode only: each pass with its start distance, samples, points, fit before and after, whether it was kept and why, and its time |
| `iterations.csv` | Every iteration: level, threshold, correspondences, RMSE, overlap, step sizes, scale (refinement only) |
| `summary.csv` | The result metrics, with units and definitions |
| `histogram.csv` | The residual histogram, before and after |

CSV column names carry their units, in metres (for example `rmse_m`). The
SVG charts open in any browser or drawing program.

## Contents of report.md

1. **Title and metadata**: moving and target clouds, date, Cirrus version,
   whether the result was applied, and the random seed (the refinement is
   deterministic).
2. **Result**: the applied result, whether it passed the never-worse check,
   the transform, the rotation matrix and the world matrix.
3. **Inputs**: both clouds (cache, source files, point counts, transform) and
   the region.
4. **Pairs**: the table of pairs.
5. **Method**: how the start was obtained, sampling, fine alignment, scores
   and the guard, uncertainty and scale.
6. **Parameters**, **Sampling** and **Citations** of the published methods
   used (Horn; Umeyama; Chen and Medioni; Chetverikov; Tukey).
7. **Quality**: the summary metrics, warnings, the charts, the iterations and
   the histogram.
8. **Reproducibility**, with timings.

For a deliverable, keep the report folder with the exported point cloud and
its [processing report](../tools/export.md#processing-report).
