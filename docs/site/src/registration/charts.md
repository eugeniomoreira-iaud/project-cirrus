# Charts and residual map

## The Charts window

![The Charts window over the Review step](../images/register_charts.png)

Click **Charts…** in Fine align's Review step. The charts open in a floating
panel at the top right of the viewport. Drag or scroll to zoom; double-click
to reset. Close it from its tab or the Window menu.

| Chart | Axes | What to look for |
|---|---|---|
| **Convergence** | RMSE (mm) against iteration, all levels; dashed threshold line; level-start markers | RMSE drops at each level and flattens before the level ends. A line still falling at the end of a level means more iterations would help |
| **Overlap** | Share of moving points within the threshold (%) against iteration | Overlap rises and settles. A low final overlap means the clouds share little, or the region includes changed areas |
| **Residuals** | Histogram of signed point-to-plane residuals (mm), Before against Refined | The refined histogram is narrower and centred on zero. A shifted peak means a remaining offset; a wide base means noise or real differences |
| **Pairs** | Each pair's error (mm) for the pair result and the refined result, with its pick precision | Refined errors stay close to the pick precision. Only for records made with point pairs |
| **Scale** | Scale against iteration at the finest level, with a ±2σ band and the bound | The line settles inside the band and well away from the bound. Only when scale was estimated |

## Residual colour map

With **Colour by residual** ticked in Review, the moving cloud is coloured by
its signed distance to the target surface:

- yellow: on the target surface;
- blue and red: off the surface on one side or the other (negative and
  positive residuals);
- grey: no target surface within the evaluation distance (outside the
  overlap).

The colours are clamped at the final threshold; the legend at the bottom left
of the viewport shows the range in millimetres. Switch **Show** between
**Before** and **Refined result** to compare.

How to read it:

- **Mostly yellow, with random speckle**: a good fit; the speckle is scanner
  noise.
- **A colour gradient across a wall** (blue at one end, red at the other): a
  remaining rotation. Add a region with surfaces in other directions.
- **One whole surface blue or red**: a remaining shift along that surface's
  normal, or a real change between scans.
- **Isolated patches**: objects that moved between scans (doors, furniture,
  people, vegetation). Leave them out of the region.
