# Undo and revert

Each **Apply** in Align by pairs or Fine align moves the cloud as one undo
step and adds a step to the cloud's history: **Pairs** with the pair RMSE, or
**ICP** with the refined RMSE. A pairs alignment followed by a fine alignment
is therefore two steps.

## Undo

Press **Ctrl Z** right after applying to put the cloud back. Ctrl Y redoes it.
The registration record stays, and the Inspector marks it "Not current: the
transform changed since".

## Revert to an earlier step

![The History panel](../images/history_section.png)

To go back further, or after other work:

1. Select the cloud and open the **History** panel.
2. Click the step to return to, for example the **Pairs** step to drop a fine
   alignment, or **Start** to drop the registration entirely.
3. Click **Revert to here**. The later steps are dropped; Ctrl Z restores them.

**Apply inverse** on a step undoes just that step's change while keeping later
ones, as a new step.

## Reuse a transform elsewhere

Select a step and click **Copy** to copy its matrix, or open **Matrix…** to
paste a matrix, invert it, or type one. See
[Matrix dialog](../tools/transform.md#matrix-dialog). **Export CSV…** saves
the whole history.

## Discard without applying

**Discard** in either tool drops the session's work and leaves the cloud where
it was. **Esc** leaves the tool; press **R** or **Shift R** to return to the
session where you left it. Sessions are not saved with the scene, so apply
before closing.
