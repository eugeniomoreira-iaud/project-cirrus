# Registration

Registration brings clouds captured separately into one coordinate system:
several scanner stations, a drone survey and a laser scan, or overlapping
pieces of a mobile scan. Nebula registers one cloud at a time onto another,
with two tools in the **Register** group of the rail:

| Tool | Key | What it does |
|---|---|---|
| **Align by pairs** | R | A coarse alignment from points you pick in both clouds |
| **Fine align (ICP)** | Shift R from Align by pairs | Refines that alignment automatically on the surfaces the clouds share |

The usual order is: align by pairs, check the pair errors, apply; then fine
align, review the result, apply. Each apply is one undo step and one step in
the cloud's [history](../tools/transform.md#transform-history).

Both tools need at least two open clouds. While either tool is active, only the
two clouds being registered are drawn; the others are hidden for display only.

Start with [Concepts](concepts.md), then follow the workflow that matches your
data:

- [Workflow A: TLS to TLS](workflow-tls.md): scanner stations of the same
  survey.
- [Workflow B: drone onto TLS](workflow-drone.md): a photogrammetry cloud
  whose scale must be corrected.
- [Workflow C: chained SLAM clouds](workflow-slam.md): partial clouds that
  only overlap their neighbours.

Then read how to judge a result in [Charts and residual map](charts.md), what
the [registration report](report.md) contains, how to
[undo and revert](undo.md), and what to do when a result is poor
([Troubleshooting](troubleshooting.md)).
