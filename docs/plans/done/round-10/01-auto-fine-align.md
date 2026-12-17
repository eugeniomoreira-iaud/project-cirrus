# Automatic Fine align Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Fine align that finds its own search distance and sample size, and records every pass.

**Architecture:** `register/auto.rs` runs `refine_points` once per pass on points cropped to the shared part. `refine` dispatches to it when `Params::auto` is set, so the app job is unchanged.

**Tech Stack:** Rust, existing crates only.

**Spec:** `docs/specs/done/round-10/auto-fine-align.md`

## Global Constraints

- Ladder: 2 m (or `max_start` if larger), 0.5 m, 0.2 m; samples 200000, 500000, 1000000 (or `sample` if larger); retry doubles up to 2000000.
- Scale estimated in the last pass only.
- A pass is kept only if the guard offers it and overlap stays >= 90 % of the pass start.
- Manual Fine align results must not change. Old records must load.
- No console windows during test runs. No commit without the user.

## Review Focus

- No shared points at the start: keep the current alignment and say so.
- Cancel during any pass: `Error::Cancelled`.
- Old `.cirrus-scene` without `auto` or `passes`: loads.
- Hand placement further than 2 m: a larger Max start distance widens the first pass.
- Every pass refused: offered is Pairs and a refusal sentence is set.

### Task 1: engine

**Files:** create `crates/cirrus-core/src/register/auto.rs`; modify `align.rs` (`Params::auto`, `Refinement::passes`, dispatch), `mod.rs`; test `crates/cirrus-core/tests/register.rs` and unit tests in `auto.rs`.

**Produces:** `Params { auto: bool }`, `Refinement { passes: Vec<PassRecord> }`,
`PassRecord { max_start, sample, estimate_scale, moving_points, target_points, score_before, score_after, rmse, overlap, kept, refusal, seconds }`.

- [ ] Failing tests: `shared_keeps_only_points_near_the_other_cloud`; `automatic_refine_recovers_a_hand_placement` (no pairs, default params, `auto: true`, recovered within test tolerance, at least 3 passes, every `seconds > 0`); `automatic_refine_without_shared_points_keeps_the_start`.
- [ ] Implement; run `cargo test -p cirrus-core --test register` and `cargo test -p cirrus-core --lib register`.

### Task 2: record, report, checkbox

**Files:** modify `crates/cirrus-app/src/registration.rs` (parameters row, Passes table, total time), `app/register_panel.rs` (checkbox "Automatic"; Max start distance and Sample act as lower limits), `docs/site/src/registration/report.md`, `docs/site/src/registration/concepts.md`.

- [ ] Failing test `report_lists_automatic_passes` (a record with two passes has a "Passes" table with two rows).
- [ ] Implement; run the gate.

### Task 3: real data

- [ ] Run automatic mode on SLAM_003 onto SLAM_001 from `real_result.cirrus-scene` and from a hand placement (`scene_before.json`); record distance to `real_final`, times, passes in the report.
