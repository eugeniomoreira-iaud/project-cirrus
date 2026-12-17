# Automatic Fine align

Approved in chat on 2026-12-16 ("let's try this").

## Intent

Start Fine align from pairs or from a hand placement and get a good fit without
guessing parameters. Manual control stays. Every parameter used and every
processing time is recorded for the report.

Two cases: drone against laser scan (different coverage, drone scale may
change) and scan against scan (little or much overlap).

## Behaviour

An **Automatic** checkbox on the Fine align step (on by default since `fe1505b`). When on:

1. Start from the pair result, or from where the cloud sits.
2. Load and sample only the part both clouds share.
3. Refine in passes, wide to tight: start distance 2 m (or Max start distance
   if larger), 0.5 m, 0.2 m, with 200 000, 500 000 and 1 000 000 samples (or
   Sample if larger). A pass that runs short of overlap is repeated with twice
   the samples, up to 2 000 000.
4. Estimate scale, when asked, in the last pass; a rigid pass that is refused
   is repeated with scale free, and a warning tells when the first pass is
   never kept.
5. Keep a pass when the RMS over points matched before and after is no more
   than 1 % worse, the overlap stays at 90 % or more of what it was, and the
   pairs stay within their pick precision.
6. Record each pass (start distance, samples, points, score, RMSE, overlap,
   seconds, kept or not and why) and the total time.
7. Keep the existing warnings (weak direction, scale bound), judged on the last
   pass.

## Approaches

- Adaptive passes (chosen): records each attempt, handles low overlap.
- Fixed two passes: simpler, tuned to one dataset.
- Global feature matching: needs no placement; much larger, and pairs already
  give the placement.

## Non-goals

No global search, no new dependency, no change to manual Fine align results.

## Constraints

Uses `refine_points` unchanged for each pass. Old scenes and records load.

## Not covered by testing yet

Real-data runs on a SLAM pair and a drone mesh are recorded in the round 10 `PROGRESS.md`; scale is tested on synthetic data.
