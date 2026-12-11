# Plan 04 — Dialogs and states

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bring the dialogs and states to the Dialogs and States boards: one dialog frame and footer, the unsaved changes, new class, filter and Open dialogs, the welcome and first-conversion cards, honest progress bars, the error toast and the missing-source banner, and a command palette and keyboard sheet built on the command registry.

**Architecture:** A new `app/dialogs.rs` holds the shared modal helper (`egui::Modal` in `theme::dialog_frame()`, title row, footer in design order, Enter and Esc) and the dialogs that use it. While any modal is open, global shortcuts and the idle Escape are skipped, so a key reaches only the dialog. A new `app/states.rs` draws the welcome card, the first-conversion card and the error toast over the viewport. A new `app/palette.rs` holds a pure fuzzy matcher over entries derived from `MENUS`, so the palette lists exactly what the menus list, and the keyboard sheet is generated from `Command::shortcut_text`. Preferences is not built: the app has no settings store, and every setting it has already has a home (design-system section 1), so D-008 and the rows that wait for it stay `defer`.

**Tech Stack:** Rust, eframe/egui 0.33.3 (`egui::Modal`, `egui::Area`), egui-phosphor 0.11, `egui_kittest` 0.33 (dev).

**Spec:** [design-system-adoption-design.md](../../specs/round-04/design-system-adoption-design.md), slice 04 in section 6.4, feedback cycle in section 5. The rules are in [design-system.md](../../design/design-system.md) sections 1, 3, 4, 7 (command palette), 10, 11 and 13. Open rows are in [divergences.md](../../design/divergences.md); this plan takes D-003, D-005, D-008, D-009, D-030, D-034, D-044, D-050, D-052 and D-058.

## Global Constraints

- Every token, size and font comes from `theme.rs`. No colour literal outside `theme.rs` (conformance test `no_colour_literals_outside_theme`). New sizes get a `pub const` in `theme.rs`.
- Dialogs (design-system section 10): radius 10, `SURFACE`, 1 px `LINE` border, deeper shadow, dimmed backdrop. Title 14 SemiBold (`TextStyle::Heading`) with a 16 px icon. Body 12 or 13. Unsaved changes and New class are 360 wide at most; other dialogs 420 at most.
- Footer order, left to right: optional note, secondary actions, Cancel, primary. The primary is rightmost, filled `ACCENT_TEXT` with `SURFACE` text, and names the action ("Save", "Create and assign", "Open 2 clouds"), never "OK".
- Keyboard-complete: Enter runs the primary when it is enabled, Esc and a backdrop click cancel. While a modal is open, `handle_shortcuts` and the idle Escape do not run.
- Key caps (`theme::kbd`): JetBrains Mono 10, 1 px `LINE` border, radius 4, `SURFACE` fill, `INK_3` text, padding 1 × 5.
- Status is never colour alone: the error toast carries an icon and words; the warning banner carries an icon and words.
- Only behaviour the app has today is built. A board element with no feature behind it gets a divergence row (cause `missing feature`, decision `defer`), not a disabled placeholder. Group one dialog's missing elements into one row.
- Divergence rows use `| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |`. New IDs continue from D-078. IDs are never reused. A row this plan closes gets `fix app` and the closing commit's short SHA.
- Fonts: `egui_kittest::Harness::new_ui` does not run `theme::install`, so `label_caps`, `kbd`, `SEMIBOLD` and `SLAB` text panic there (unbound font family). Every test that draws a dialog, card or palette uses `app_harness()` (`app.rs` tests, built through `CirrusApp::new`, which installs fonts). Make `app_harness` `pub(super)` so tests in `app/*.rs` reach it.
- Snapshots: UI-reachable states go in `crates/cirrus-app/tests/ui_snapshots.rs`. States that need seeded app state (the headless harness has no renderer, so drops and pickers are refused) go in `#[ignore]` tests named `snapshot_*` in `app/dialogs.rs`, using `app_harness()` and `harness.snapshot_options(name, &SnapshotOptions::new().failed_pixel_count_threshold(300))`; they write to the same `tests/snapshots/` folder. Run both: `cargo test -p cirrus-app --test ui_snapshots -- --ignored` and `cargo test -p cirrus-app --lib snapshot_ -- --ignored` (`UPDATE_SNAPSHOTS=1` to refresh). Read every new or changed PNG.
- Real-app captures (`cargo run -p cirrus-app -- --open <octree> --screenshot .shots/x.png`) hang in this environment (no display). Do not use them in Tasks 1 to 6; the Check task tries one, with a timeout.
- Gate per AGENTS.md on every task: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Each task's commit sets its row in `docs/plans/round-04/PROGRESS.md` to done. The short SHA goes in a follow-up commit `docs: record plan 04 task N commit`, because a commit cannot contain its own SHA.

## Review Focus

- Keys in an open modal reach only the modal: Enter in the unsaved dialog must not also run Assign last class, and `L` must not switch tools. Task 1 test `modal_blocks_shortcuts`.
- Esc in a modal cancels only that dialog: it must not also clear the pending selection or return to Navigate. Task 1 test `escape_cancels_only_the_dialog`.
- Files dropped while the Open dialog is open join its list without duplicates, and `.octree` folders open at once without the dialog. Task 3 test `queue_open_splits_sources`.
- A disabled command picked in the palette explains why in the status line and does not run; the palette stays open. Task 6 test `disabled_palette_entry_explains`.
- An error that leaves the status line keeps its fix action: a failed destination still offers "Choose destination…" on the toast. Task 5 tests `errors_leave_the_status_line` and `error_toast_offers_destination`.

---

### Task 1: Dialog frame, footer and the unsaved changes dialog

**Files:**
- Create: `crates/cirrus-app/src/app/dialogs.rs`
- Modify: `crates/cirrus-app/src/theme.rs` (dialog tokens and helpers), `crates/cirrus-app/src/app.rs` (`mod dialogs;`, `modal_open`, `scene_name`, keyboard and Escape gating, `app_harness` visibility), `crates/cirrus-app/src/app/panels.rs` (`unsaved_dialog` moves out; `menu_bar` uses `scene_name`)
- Modify: `docs/design/divergences.md`, `docs/plans/round-04/PROGRESS.md`

**Interfaces:**
- Produces, in `theme.rs`:
  - `DIALOG_RADIUS: u8 = 10`, `DIALOG_PADDING: i8 = 16`, `DIALOG_NARROW: f32 = 360.0`, `DIALOG_WIDE: f32 = 420.0`.
  - `BACKDROP: Color32 = Color32::from_rgba_premultiplied(8, 9, 10, 64)` (`INK` at 25 %), `DIALOG_SHADOW: egui::Shadow` (offset `[0, 8]`, blur 24, spread 0, colour `INK` at 20 %, premultiplied `(6, 7, 8, 51)`).
  - `pub fn dialog_frame() -> egui::Frame`: `SURFACE` fill, 1 px `LINE`, radius `DIALOG_RADIUS`, margin `DIALOG_PADDING`, shadow `DIALOG_SHADOW`.
  - `pub fn primary_button(text: &str) -> egui::Button<'static>`: fill `ACCENT_TEXT`, text `SURFACE`.
- Produces, in `app/dialogs.rs`:
  - `pub(super) enum DialogChoice { Primary, Cancel, Secondary(usize) }` (`Debug, PartialEq`).
  - `pub(super) struct Footer<'a> { pub note: Option<&'a str>, pub secondary: &'a [&'a str], pub cancel: bool, pub primary: &'a str, pub primary_state: Result<(), &'a str> }`. `primary_state` `Err(reason)` disables the primary and shows the reason on hover.
  - `pub(super) fn dialog_title(ui: &mut egui::Ui, icon: &str, title: &str)`.
  - `pub(super) fn footer(ui: &mut egui::Ui, footer: &Footer) -> Option<DialogChoice>`: right-to-left layout so the screen order is secondary…, Cancel, primary; the note sits left in small `INK_3`.
  - `pub(super) fn modal(ctx: &egui::Context, id: &str, width: f32, icon: &str, title: &str, footer: Footer, body: impl FnOnce(&mut egui::Ui)) -> Option<DialogChoice>`: `egui::Modal` with `dialog_frame()` and `BACKDROP`, max width `width`; Enter gives `Primary` when `primary_state` is `Ok`; `should_close()` gives `Cancel`.
- Produces, on `CirrusApp`: `fn modal_open(&self) -> bool` (true while `unsaved_prompt` is set; later tasks add their dialogs to it) and `fn scene_name(&self) -> String` (file stem or "Untitled scene", the menu bar's current logic).

- [ ] **Step 1: Write the failing tests** in `app/dialogs.rs` tests, each with `app_harness()` and `harness.state_mut().unsaved_prompt = Some(Proceed::OpenScene)`, then `harness.run()`:
  - `unsaved_footer_order`: buttons "Don’t save", "Cancel" and "Save" exist and their rects' `left()` increase in that order.
  - `enter_runs_the_primary_button`: press Enter. `unsaved_prompt` is `None` and `after_save` is `Some(Proceed::OpenScene)` (Save with no scene path asks for a file; the harness has no engine, so no picker starts).
  - `modal_blocks_shortcuts`: press `L`. `tool` stays `Tool::Navigate` and the prompt stays open.
  - `escape_cancels_only_the_dialog`: set `tool = Tool::Lasso` first, press Escape. `unsaved_prompt` is `None` and `tool` is still `Tool::Lasso`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app dialogs::`. Expected: FAIL (module and buttons missing).
- [ ] **Step 3: Implement** the theme items, `dialogs.rs` helpers, `modal_open` and `scene_name`. In `update`: `keyboard_free` also requires `!self.modal_open()`, and `escape_idle` also requires `!self.modal_open()`.
- [ ] **Step 4: Unsaved changes dialog** (design-system section 10), moved to `dialogs.rs` as `pub(super) fn unsaved_dialog(&mut self, ctx)` on `modal(…, DIALOG_NARROW, icons::FLOPPY_DISK, …)`:
  - Title "Save changes to <scene_name>?".
  - Body: for `Close`, "If you don’t save, your changes to this scene are lost when Cirrus closes."; for `OpenScene` and `ReplaceScene`, "If you don’t save, your changes to this scene are lost when the other scene opens." Then, small `INK_3`: "Point data on disk is never changed."
  - Footer: secondary "Don’t save" (`UnsavedChoice::Discard`), Cancel, primary "Save". `proceed` is called exactly as today.
  - Add `’` to the `symbols` string in `theme::fonts_cover_app_symbols`.
- [ ] **Step 5: Snapshot** `snapshot_unsaved_changes` (prompt `Close`). Run the in-crate snapshots with `UPDATE_SNAPSHOTS=1`, then read the PNG.
- [ ] **Step 6: Log row:** the body does not count the unsaved edits; the scene tracks a revision, not an edit count (`missing feature`, `defer`).
- [ ] **Step 7: Run the gate.** Commit `feat: dialog frame and unsaved changes dialog`.

### Task 2: New class and filter dialogs

**Files:**
- Modify: `crates/cirrus-app/src/app/class_tree.rs` (`class_form_ui` becomes the modal `class_dialog(&mut self, ctx)`; `class_tree` no longer draws the form), `crates/cirrus-app/src/app/filter_dialog.rs`, `crates/cirrus-app/src/app.rs` (call `class_dialog` beside `unsaved_dialog`; `modal_open` covers `class_form`; `escape_idle` also requires `filter_dialog.kind.is_none()`)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (`new_class_dialog`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Consumes: `modal`, `dialog_title`, `footer`, `Footer`, `DialogChoice`, `theme::dialog_frame`, `DIALOG_NARROW`, `DIALOG_WIDE` (Task 1).

- [ ] **Step 1: Write the failing tests** with `app_harness()`:
  - `class_tree.rs` tests, `new_class_dialog_names_its_action`: after `open_class_form(true)` and a run, a button "Create and assign" exists; after `open_class_form(false)`, "Create class".
  - `filter_dialog.rs` tests, `filter_dialog_footer`: `filter_dialog.open(0)` with no cloud. Expect the label "Result becomes a pending selection", a disabled "Find outliers" button, and, after pressing Escape, `filter_dialog.kind == None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app new_class_dialog filter_dialog_footer`. Expected: FAIL.
- [ ] **Step 3: New class dialog** on `modal(…, DIALOG_NARROW, icons::PLUS, "New class", …)`:
  - Body: "Name" field (focused on open), "Code" `DragValue` 0 to 255 with the small hint "ASPRS standard code", "Colour" button. The suggestion, `follow`, duplicate and error logic stay as they are; the error line stays in `warn_fg_color`.
  - Footer: Cancel, primary "Create and assign" when `assign_after`, else "Create class". `primary_state` is `Err` with the duplicate or empty-name reason ("Enter a name" when empty).
- [ ] **Step 4: Filter dialog**, still a non-modal `egui::Window` so the result shows in the viewport and the user can re-run, now `.frame(theme::dialog_frame())`, `.title_bar(false)`, max width `DIALOG_WIDE`:
  - `dialog_title(ui, icons::FUNNEL, FILTERS[kind].name)`, then the description.
  - "Removes" and "Misses" as two side-by-side cards (`ui.columns(2, …)`, each a `popover_frame()` with `label_caps` and the text).
  - Parameter grid as today. For kinds 1 and 2, small `INK_3` "Length defaults follow this cloud's point spacing." and a "Reset" link that sets `spec` back to `default_filter(kind, metadata)`.
  - References as today, then a "Filters guide" link that sets `help = true`.
  - Footer: note "Result becomes a pending selection", Cancel (closes), primary "Find outliers" for kinds 0 and 1, "Find small clusters" for kind 2. `primary_state` `Err("Select a cloud first")` without a cloud. The primary runs as Run did; Shift and Alt still add and subtract.
  - Esc closes the filter window (`kind = None`) when no popup is open.
  - Add `icons::FUNNEL` to `fonts_cover_app_symbols`.
- [ ] **Step 5: Snapshots.** `ui_snapshots.rs`: `new_class_dialog` (click "Classes", then "New class…"). In-crate: `snapshot_filter_dialog` (kind 0, no cloud). Read both.
- [ ] **Step 6: Log rows:**
  - New class: colours are egui's colour button, not a swatch row (`missing feature`, `defer`).
  - Filter: no "Applies to" choice (Visible clouds, Current selection); filters run on the selected cloud (`missing feature`, `defer`).
  - Filter: the dialog stays open after the primary and has no backdrop, so parameters can be tuned and re-run against the visible result; Enter keeps its global meaning (Assign last class) because the window is not modal (`behaviour`).
- [ ] **Step 7: Run the gate and the snapshots.** Commit `feat: restyle new class and filter dialogs`.

### Task 3: Open dialog and conversion settings

**Files:**
- Modify: `crates/cirrus-app/src/app/dialogs.rs` (`OpenDialog`, `open_dialog_ui`, `open_label`), `crates/cirrus-app/src/app.rs` (`open_dialog` field, `queue_open`, picker and drop paths, `modal_open`), `crates/cirrus-app/src/app/panels.rs` (remove `conversion_section` and both calls), `crates/cirrus-app/src/open_jobs.rs` (memory error text)
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `dialogs.rs`: `pub(super) struct OpenDialog { pub sources: Vec<PathBuf> }` and `pub(super) fn open_label(count: usize) -> String`.
- Produces, on `CirrusApp`: `open_dialog: Option<OpenDialog>` and `pub(super) fn queue_open(&mut self, paths: Vec<PathBuf>)`. Each path goes through `request_for_path`: an `OpenRequest::Existing` is submitted at once; a source joins `open_dialog` (created when absent), skipping paths already listed.
- Consumes: `open_manager.conversion_memory_budget`, `open_manager.conversion_threads` (unchanged fields), `submit`.

- [ ] **Step 1: Write the failing tests** in `dialogs.rs`:
  - `open_label_counts`: `open_label(1)` is "Open 1 cloud", `open_label(3)` is "Open 3 clouds".
  - `queue_open_splits_sources` (`app_harness`): `queue_open([a.las])`, then `queue_open([a.las, b.e57, c.octree])`. `open_dialog.sources` is `[a.las, b.e57]`; `c.octree` was submitted (`jobs` has one entry or `last_open_error` is set, since the folder does not exist).
  - `open_dialog_cancel_and_open` (`app_harness`): write two PLY files with `crate::test_support::write_test_ply` in a `tempfile::tempdir()`, `queue_open` both. Escape leaves `open_dialog` `None` and `jobs` empty. Queue them again and press Enter: `open_dialog` is `None` and `jobs.len()` is 2.
  - In `open_jobs.rs`, extend the memory case of the existing classify test: the message also contains "Advanced".
- [ ] **Step 2: Run** `cargo test -p cirrus-app open_label queue_open open_dialog_cancel classify`. Expected: FAIL.
- [ ] **Step 3: Route opens through `queue_open`.** `poll_picker` sends `DialogKind::File` and `DialogKind::Directory` results through it; dropped files go through it after the existing "renderer is unavailable" check. Scene opens and relinks are unchanged.
- [ ] **Step 4: Open dialog** on `modal(…, DIALOG_WIDE, icons::FILE, open_label(n), …)`:
  - File list: one truncated name per source with the full path on hover, in a `ScrollArea` of at most 160 high.
  - Note (13, `INK_2`): "Files without a cache are converted first. Clouds appear as they are ready."
  - Row "Cache folder" with "Next to each source" in `INK_3` (the converter writes `<stem>.octree` beside the source).
  - `CollapsingHeader` "Advanced", closed by default: "Memory limit" `DragValue` 1 to 1024 with suffix " GiB", "Threads" `DragValue` 1 to 256, both inside `with_mono_numbers`, bound to the `open_manager` fields as `conversion_section` did.
  - Footer: Cancel (drops the list), primary `open_label(n)` (submits each source with `request_for_path`, then closes).
- [ ] **Step 5: One home.** Delete `conversion_section` and its two calls; the Inspector without a cloud shows only "Open a cloud to view its properties". Change the out-of-memory message in `open_jobs.rs` to "Not enough conversion memory to convert {} into {}: {error}. Open it again and raise Memory limit under Advanced". D-050 gets `fix app` and this commit.
- [ ] **Step 6: Snapshot** `snapshot_open_dialog` (two sources, "Advanced" clicked open). Read it.
- [ ] **Step 7: Log rows:**
  - No size or status per file ("needs convert", "cache ready") and a primary that cannot say "Convert 2 and open 3", because the UI thread never reads the disk (`behaviour`).
  - No time or disk estimate and no "Change…" for the cache folder (`missing feature`, `defer`).
- [ ] **Step 8: Run the gate and the snapshots.** Commit `feat: add open dialog with conversion settings`.

### Task 4: Welcome card and progress

**Files:**
- Create: `crates/cirrus-app/src/app/states.rs`
- Modify: `crates/cirrus-app/src/viewport.rs` (`ViewportFrame::area`), `crates/cirrus-app/src/app.rs` (`mod states;`, call after `viewport::show`), `crates/cirrus-app/src/app/panels.rs` (`progress_bar` takes `Option<f32>`; drop hint removed from `scene_panel`; converting row; Activity rows; status-bar edit progress), `crates/cirrus-app/src/theme.rs`
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (refresh `empty_workspace`, `empty_workspace_150`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces: `ViewportFrame::area: egui::Rect`, the central panel's rect, set before the early returns in `viewport::show`, so it exists without an engine.
- Produces, in `states.rs`: `pub(super) fn state_cards(&mut self, ctx: &egui::Context, area: egui::Rect)` and `pub(super) fn indeterminate_span(time: f64) -> (f32, f32)`.
- Produces, in `theme.rs`: `CARD_WIDTH: f32 = 360.0`, `INDETERMINATE_PERIOD: f64 = 1.2`.
- Produces, in `panels.rs`: `fn progress_bar(ui: &mut egui::Ui, fraction: Option<f32>)`; `None` draws a `SKY` segment from `indeterminate_span(ui.input(|i| i.time))` on the `DIVIDER` track and requests a repaint.

- [ ] **Step 1: Write the failing test** in `states.rs`: `indeterminate_span_sweeps`: `indeterminate_span(0.0)` is `(0.0, 0.3)`; `indeterminate_span(0.6)` is within 1e-6 of `(0.35, 0.65)`; `indeterminate_span(1.2)` is within 1e-6 of `(0.0, 0.3)`. Rule: `phase = (time / INDETERMINATE_PERIOD).fract()`, start `phase * 0.7`, end start + 0.3.
- [ ] **Step 2: Run** `cargo test -p cirrus-app indeterminate_span`. Expected: FAIL.
- [ ] **Step 3: Implement** `indeterminate_span` and the `progress_bar` change. Callers with a fraction pass `Some`; the Activity rows and the converting row pass `status.fraction`. The converting row reads "Opening · no estimate yet" when the fraction is `None`. The status bar's edit progress replaces `egui::ProgressBar` with `progress_bar` inside a 160 wide allocation.
- [ ] **Step 4: Welcome card** (design-system section 11), an `egui::Area` centred on `area`, `popover_frame()`, `CARD_WIDTH`, shown when the scene has no clouds, no jobs, no unresolved clouds and no scene load or replace:
  - Lockup: `mark_texture` at `ICON_EMPTY` and "Cirrus" in `SLAB` 18 `INK`, centred.
  - "Drop scans here" (`TextStyle::Heading`), then "LAS, LAZ, E57, PLY or a converted .octree folder" in `INK_3`.
  - Buttons "Open cloud…" (`Command::OpenCloud`) and "Open scene…" (`Command::OpenScene`) through `run_command`, disabled with the `command_state` reason.
  - Remove the drop icon and the two drop lines from `scene_panel`.
- [ ] **Step 5: First-conversion card**, in the same place when the scene has no clouds and a job runs (first job in `jobs`):
  - "<name> · building cache" (13 SemiBold) with an `icon_button` X "Cancel opening" on the right, calling `cancel_job`.
  - `progress_bar(ui, status.fraction)`, then the job's `message` in small `INK_3`, truncated.
  - Note in small `INK_3`: "The cloud appears when its cache is ready."
- [ ] **Step 6: Snapshots.** Refresh `empty_workspace` and `empty_workspace_150`. In-crate `snapshot_first_conversion`: insert one `JobStatus` (name "north.laz", fraction `Some(0.62)`, message "Sorting points"). Read all three.
- [ ] **Step 7: Log rows:**
  - Welcome: no "Recent scenes" (`missing feature`, `defer`). D-052 gets `fix app` and this commit.
  - First conversion: no coarse preview while converting, no stage list (✓ Read, ● Sorting, ○ Index), no time estimate; the converter reports one message and a fraction (`missing feature`, `defer`).
- [ ] **Step 8: Run the gate and the snapshots.** Commit `feat: welcome card and progress states`.

### Task 5: Error toast and missing-source banner

**Files:**
- Modify: `crates/cirrus-app/src/app/states.rs` (error toast), `crates/cirrus-app/src/app.rs` (`current_error`; `status_text` drops the error branches), `crates/cirrus-app/src/app/panels.rs` (`status_bar` drops "Choose destination..." and Dismiss; missing-source rows become banners), `crates/cirrus-app/src/theme.rs`
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, on `CirrusApp`: `fn current_error(&self) -> Option<String>`: `transient_error`, else `last_open_error`'s message, else `selected_cloud_error()`, in today's `status_text` order.
- Produces, in `theme.rs`: `TOAST_WIDTH: f32 = 360.0`; `pub fn banner_frame(fill: Color32, stroke: Color32) -> egui::Frame` (radius `POPOVER_RADIUS`, margin 12, 1 px stroke).
- Consumes: `ViewportFrame::area`, `state_cards` call site (Task 4).

- [ ] **Step 1: Write the failing tests** in `app.rs` tests:
  - `errors_leave_the_status_line` (`app_harness`): set `transient_error = Some("Disk full".into())`. `status_text()` does not contain "Disk full"; `current_error()` is `Some("Disk full")`.
  - `error_toast_offers_destination` (`app_harness`): set `last_open_error` to an `OpenError` (kind `MemoryAdmission`, retryable, message "Not enough conversion memory") and `failed_destination = Some((1, OpenRequest::Source { input: "a.las".into(), output: None }))`, run. Buttons "Choose destination…" and "Dismiss" exist. Click "Dismiss": `current_error()` is `None` and `failed_destination` is `None`.
  - `missing_source_banner_offers_relink` (`app_harness`): push a `CloudDto` (see `scene_file.rs`) named "north" onto `unresolved_clouds`, run. Label "north was moved or renamed" and buttons "Relink…" and "Remove from scene" exist. Click "Remove from scene": `unresolved_clouds` is empty.
- [ ] **Step 2: Run** `cargo test -p cirrus-app errors_leave error_toast missing_source_banner`. Expected: FAIL.
- [ ] **Step 3: Error toast** (design-system section 11), from `state_cards`, an `egui::Area` pivoted at its right bottom, at `area.right_bottom() - vec2(VIEWPORT_INSET, VIEWPORT_INSET)`, `TOAST_WIDTH`, `banner_frame(ERROR_FILL, ERROR)`:
  - `icons::WARNING_OCTAGON` and the error text, both `ERROR`, wrapped.
  - "Choose destination…" when `failed_destination` is set (moved from the status bar, same `start_picker` call), then "Dismiss" (same clearing logic as the status bar's X today).
  - `status_text` loses its three error branches; the status line keeps the last message. Add `icons::WARNING_OCTAGON` to `fonts_cover_app_symbols`.
- [ ] **Step 4: Missing-source banner** in `scene_panel`, replacing each missing row and its context menu (queued rows unchanged), `banner_frame(WARNING_FILL, WARNING)`:
  - `icons::WARNING` and "<name> was moved or renamed" in `WARNING`, the `output_path` on hover.
  - "Relink its .octree folder to keep its edits and measurements." in small `INK_2`.
  - Buttons "Relink…" and "Remove from scene" (`ERROR` text), running today's `missing_action`.
- [ ] **Step 5: Snapshots.** In-crate `snapshot_error_toast` (`transient_error` "Can’t write the cache to D:\scans (read-only).") and `snapshot_missing_source` (one unresolved cloud). Read both.
- [ ] **Step 6: Log rows:**
  - Missing source: the banner names the missing `.octree` folder, because a saved scene points at caches, not sources; the board's "Its cache and edits are kept" does not hold (`data`).
  - No stale-cache banner ("source changed", Rebuild cache, Keep old); read how `open_jobs.rs` treats a changed source fingerprint and write what the app does in the row (`missing feature`, `defer`).
  - No info toast with Undo after Delete, and only failed destinations have a fix action on the error toast (`missing feature`, `defer`).
- [ ] **Step 7: Run the gate and the snapshots.** Commit `feat: error toast and missing source banner`.

### Task 6: Command palette and keyboard sheet

**Files:**
- Create: `crates/cirrus-app/src/app/palette.rs`
- Modify: `crates/cirrus-app/src/commands.rs` (two commands, Help menu, `KEYED`, `sheet_rows`, exhaustive tests), `crates/cirrus-app/src/app.rs` (`mod palette;`, `palette` and `shortcut_sheet` fields, `run_command` arms, `modal_open`, draw calls), `crates/cirrus-app/src/app/panels.rs` (menu bar "Search commands" button), `crates/cirrus-app/src/theme.rs` (`kbd`, `PALETTE_WIDTH`, icons in the fonts test)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (`command_palette`, `keyboard_sheet`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `commands.rs`: `Command::CommandPalette` (label "Command palette", `Ctrl K`, icon `MAGNIFYING_GLASS`) and `Command::KeyboardShortcuts` (label "Keyboard shortcuts", `Ctrl /` = `Key::Slash`, icon `KEYBOARD`), both in `KEYED`. Help menu: CommandPalette, KeyboardShortcuts, separator, FiltersGuide, separator, Diagnostics. `pub fn sheet_rows() -> Vec<(String, &'static str)>`: label and `shortcut_text` of every `MenuItem::Command` in `MENUS` with a shortcut text, in menu order.
- Produces, in `palette.rs`:
  - `pub(super) struct PaletteEntry { pub command: Command, pub label: String, pub place: String }`. `place` is the shortcut text, else the menu title.
  - `pub(super) fn fuzzy_match(query: &str, label: &str) -> Option<Vec<usize>>`: case-insensitive, greedy earliest subsequence; the char indices of the match; `Some(vec![])` for an empty query.
  - `pub(super) fn palette_results(query: &str, entries: &[PaletteEntry]) -> Vec<(usize, Vec<usize>)>`: matching entry indices, sorted by (match does not start at 0, first index, span), then entry order.
  - `pub(super) struct Palette { pub query: String, pub highlight: usize }`.
  - On `CirrusApp`: `pub(super) fn palette_entries(&self) -> Vec<PaletteEntry>` walks `MENUS` and expands the dynamic items: `Classes` gives "Assign to <code> <name>" per class, `ColorModes` gives "Color by <mode label>", `Filters` gives each `Filter`, `Diagnostics` gives "Debug mode" and "Open log folder".
- Produces, in `theme.rs`: `PALETTE_WIDTH: f32 = 520.0`; `pub fn kbd(ui: &mut egui::Ui, text: &str) -> egui::Response`.

- [ ] **Step 1: Write the failing tests.**
  - `palette.rs`: `fuzzy_match_finds_subsequences`: `("fa", "Fit all")` → `Some(vec![0, 4])`; `("FIT", "Fit selected")` → `Some(vec![0, 1, 2])`; `("xz", "Fit all")` → `None`; `("", "Undo")` → `Some(vec![])`.
  - `palette.rs`: `palette_ranks_prefix_first`: entries labelled "Reset clip box", "Clip box", "Filters guide…" with query "clip"; the first result is "Clip box", then "Reset clip box"; "Filters guide…" is absent.
  - `palette.rs` (`app_harness`): `palette_lists_every_menu_command`: every `MenuItem::Command` in `MENUS` appears in `palette_entries()`.
  - `palette.rs` (`app_harness`): `disabled_palette_entry_explains`: run `Command::CommandPalette`, set the query to "Undo", run, press Enter. `palette` is still `Some` and `edit_tool.message` is `Some("Nothing to undo")`.
  - `commands.rs`: `sheet_lists_every_shortcut`: every command in `KEYED` appears in `sheet_rows()` with its `shortcut_text`, and a row with "Esc" exists. Update `variant_index` (32 and 33), both `all` arrays and the `seen.len()` count to 34.
- [ ] **Step 2: Run** `cargo test -p cirrus-app fuzzy_match palette_ sheet_lists keyed_lists`. Expected: FAIL.
- [ ] **Step 3: Commands.** Add both commands; `run_command` sets `palette = Some(Palette::default())` or `shortcut_sheet = true`. `modal_open` covers both. `keyboard_map_is_bound_or_logged` now finds `Ctrl K` bound.
- [ ] **Step 4: Palette UI** (design-system section 7): `egui::Modal` in `dialog_frame()`, `BACKDROP`, width `PALETTE_WIDTH`:
  - Search row: `MAGNIFYING_GLASS` at 16 and a single-line field with hint "Search commands", focused when it opens.
  - Before the field, consume ArrowUp and ArrowDown (`input_mut(|i| i.consume_key(…))`) to move `highlight`; reset `highlight` to 0 when the query changes.
  - Results, in a `ScrollArea` at most 360 high: the label as a `LayoutJob` with matched chars in `SEMIBOLD`, and `place` on the right (`kbd` for a shortcut, `INK_3` text for a menu name). The highlighted row has `SELECTED` fill. A disabled entry (`command_state` `Err`) is `MUTED` with its reason on hover.
  - Enter or a click on an enabled entry closes the palette, then runs `run_command`. On a disabled entry it sets `edit_tool.message` to the reason and keeps the palette open.
  - No results: "No matching commands" in `INK_3`. Esc or a backdrop click closes.
- [ ] **Step 5: Keyboard sheet** on `modal(…, DIALOG_WIDE, icons::KEYBOARD, "Keyboard shortcuts", …)`: a two-column grid of `sheet_rows()` (label, `kbd`), footer with no Cancel and primary "Done".
- [ ] **Step 6: Menu bar.** On the right of the menu bar, a frameless button "`MAGNIFYING_GLASS` Search commands" (`icon_label`) followed by `kbd("Ctrl K")`, running `Command::CommandPalette`. Add `MAGNIFYING_GLASS` and `KEYBOARD` to `fonts_cover_app_symbols`.
- [ ] **Step 7: Snapshots** in `ui_snapshots.rs`: `command_palette` (press Ctrl K, type "fi"), `keyboard_sheet` (press Ctrl /). Refresh `menu_file_open` and the empty workspace pair for the new button. Read all.
- [ ] **Step 8: Rows.**
  - D-003, D-005 and D-044 get `fix app` and this commit.
  - D-034: "App does" becomes "Help holds Command palette, Keyboard shortcuts, Filters guide and Diagnostics. Check for updates… and About Cirrus are not present."; it stays `defer`.
  - New: the palette has no recent-commands footer (`missing feature`, `defer`).
  - New: the sheet lists every command with a key, including the menu-only Ctrl Q and Ctrl A, because it is generated from the registry (`behaviour`).
- [ ] **Step 9: Run the gate and the snapshots.** Commit `feat: command palette and keyboard sheet`.

### Task 7: Check

- [ ] **Step 1: One capture try.** Run `timeout 180 cargo run -p cirrus-app -- --open C:/Users/eugenio.moreira/cirrus-data/tja-drone.octree --screenshot .shots/plan04-welcome.png` (Bash). If a PNG appears, read it and capture the empty app too. If it hangs or saves nothing, stop trying; the snapshots and the code are the check.
- [ ] **Step 2: Run both snapshot suites** and read every PNG this plan added or changed: `unsaved_changes`, `new_class_dialog`, `filter_dialog`, `open_dialog`, `first_conversion`, `error_toast`, `missing_source`, `command_palette`, `keyboard_sheet`, `empty_workspace`, `empty_workspace_150`, `menu_file_open`.
- [ ] **Step 3: Compare** each against design-system sections 3, 4, 7 (command palette), 10, 11 and 13 and boards 05 (Dialogs) and 06 (States). Log every difference a user would see as a row, with causes and decisions per the Global Constraints.
- [ ] **Step 4: Real-app list.** Under a new "Plan 04" heading in the "Owner real-app checklist" of `divergences.md`, list what snapshots cannot show:
  - Dropping files onto the window: the Open dialog appears for sources, `.octree` folders open at once, and a second drop joins the list.
  - The first-conversion card over the dark viewport, its indeterminate bar, and the card giving way to the cloud.
  - The error toast over a cloud, beside the view bar, and its "Choose destination…" retry.
  - Ctrl K and Ctrl / from the viewport and from a focused text field; Enter and Esc in every dialog; the backdrop over the viewport.
  - 150 % scaling of every dialog and card.
- [ ] **Step 5: Revise design.** Where the app is right and the design is wrong or impossible in egui, mark the row `revise design` and edit `design-system.md` in the same commit.
- [ ] **Step 6: Run the gate and the snapshots.** Commit `docs: plan 04 check`.

### Task 8: Checkpoint (primary agent)

The owner has asked the controller to run this plan autonomously. The controller decides each row, and the owner reviews the decisions afterwards.

- [ ] **Step 1: Decide every open row** whose plan is 04, every row this plan created, and D-024 (decision `fix app` with no commit since plan 02).
  - Give each row a decision: `fix app`, `revise design`, `defer` or `won't fix`, in its Decision cell.
  - Add one line per row under a new `## Plan 04 rulings` heading after `## Plan 03 rulings` in `divergences.md`: `Ruling: D-0NN — <decision> — <one-sentence reason>. Controller, <date>; owner review pending.`
  - Preferences rows D-008, D-009 (Ctrl ,), D-030 (Preferences… item) and D-058: recommended `defer` to a later round with a settings store. Set their Plan cell to `later` and add `later` (work after round 04) to the Plan column values at the top of the log, so no row stays on 04.
- [ ] **Step 2: Apply the decisions.**
  - `fix app` rows small enough for this plan get one fix commit (gate, snapshots); larger ones become `defer` to plan 05.
  - `revise design` rows edit `design-system.md`; the primary agent updates the design artifact (`fff3f9b1-4f4e-4f08-8091-befe5c8b3703`).
  - Fill each closed row's Commit cell.
- [ ] **Step 3: Commit** `docs: close plan 04 review` with the PROGRESS row. Do not delegate this task. Report the rulings to the owner for review, with the snapshot list from Task 7.
