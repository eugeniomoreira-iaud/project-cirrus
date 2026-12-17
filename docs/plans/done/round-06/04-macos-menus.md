# Plan 04 — Native menus on macOS

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On macOS, the app's menus live in the system menu bar (reachable in
full screen); Windows and Linux keep the in-window menu bar.

**Architecture:** A platform-neutral menu model is computed each frame from
`MENUS` and app state. A macOS-only module owns the `muda` objects, applies the
model, and turns menu clicks into `Command`s that go through the same rules as
keyboard shortcuts. A runtime flag (`native_menus`) hides the in-window menu
buttons only when the native menu was built.

**Tech Stack:** Rust, egui/eframe 0.33.3, winit 0.30, `muda` 0.22 (macOS only).

**Spec:** [macos-menus.md](../../../specs/done/round-06/macos-menus.md)

## Global Constraints

- `muda` is a `[target.'cfg(target_os = "macos")'.dependencies]` entry of
  `cirrus-app` only. No change to Windows or Linux behaviour.
- One source of commands: `MENUS` in `commands.rs`. No second hand-written
  menu list (the app menu and the macOS Window items are the only additions).
- Native key equivalents only for shortcuts with Command; plain-key shortcuts
  are never bound natively.
- Quit Cirrus runs `Command::Quit` (unsaved prompt), never the system
  terminate item.
- While `modal_open()`, every command row is disabled except
  `Command::CommandPalette` and `Command::KeyboardShortcuts`.
- With a text field focused, a native Cmd shortcut other than Cmd K and Cmd /
  is fed to egui as its key event instead of running the command.
- `native_menus` is false in tests, in `--screenshot` runs and when `muda`
  fails; then the in-window menu bar is unchanged.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Review Focus

- Cmd Z while renaming a saved box (Clip window) with native menus on: the
  text edit undoes, the scene does not. Test in Task 2.
- A native menu click while the Open dialog is open: nothing runs. Test in
  Task 1 (rows disabled) and Task 2 (event ignored).
- A class created while the app runs: the native "Assign to" submenu lists it
  on the next frame. Test in Task 1 (model) and Task 3 (rebuild on change).
- Cmd O pressed with native menus on: the open action runs once, not twice.
  Test in Task 2; real-app check in Task 3.
- `muda` init fails, or `--screenshot` run: in-window menus stay. Test in
  Task 2 (flag false keeps titles); Task 3 sets the flag only on success.

---

### Task 1: Menu model

**Files:**
- Create: `crates/cirrus-app/src/app/menu_model.rs`
- Modify: `crates/cirrus-app/src/app.rs` (add `mod menu_model;`)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Debug, PartialEq)]
  pub(crate) enum MenuRow {
      Item { command: Command, label: String, enabled: bool,
             checked: Option<bool>, shortcut: Option<egui::KeyboardShortcut> },
      Submenu { title: String, enabled: bool, rows: Vec<MenuRow> },
      Separator,
  }
  #[derive(Clone, Debug, PartialEq)]
  pub(crate) struct MenuModel { pub title: &'static str, pub rows: Vec<MenuRow> }
  /// The native key equivalent: Command shortcuts only; Redo is Cmd Shift Z.
  pub(crate) fn native_shortcut(command: Command) -> Option<egui::KeyboardShortcut>;
  impl CirrusApp { pub(super) fn menu_model(&self) -> Vec<MenuModel>; }
  ```
- Expansion matches `menu_item` in `app/panels.rs`: `Classes` → Submenu
  "Assign to" (enabled when `scene.selection.is_some()`, rows
  `AssignClass(index)` labelled `"{index} {name}"` from `class_choices()`);
  `ColorModes` → Submenu "Color by" (checked = same discriminant as the
  selected cloud's colour); `Filters` → items from `filter_commands()`;
  `Diagnostics` → Submenu "Diagnostics" (`ToggleDebugMode` checked =
  `dev_log.is_some()`); `Panels` → check items `TogglePanel(panel)` for
  `Panel::MENU`, checked = `dock.find_tab(&panel).is_some()`;
  `TogglePanelIcons` checked = `dock_icons`. File omits `Quit` (it moves to the
  app menu in Task 3). `enabled` = `command_state(command).is_ok()` and, under
  `modal_open()`, false except Cmd K / Cmd / rows.

- [ ] **Step 1: Write the failing tests** (in `menu_model.rs`, using
  `super::tests::app_harness()` / `two_cloud_scene()` as other app tests do)
  - `model_mirrors_menus_without_quit`: titles equal `MENUS` titles in order;
    File labels contain "Open cloud…"-style labels of every `MENUS` File
    command except `Command::Quit`.
  - `modal_disables_all_but_palette_and_sheet`: with `open_dialog = Some(..)`,
    every `Item` has `enabled == false` except `CommandPalette` and
    `KeyboardShortcuts`.
  - `color_mode_and_panels_are_ticked`: selected cloud colour row has
    `checked == Some(true)`, others `Some(false)`; History panel row
    `Some(true)` by default layout.
  - `assign_submenu_lists_every_class_and_a_new_one`: row count equals
    `class_choices().len()`; after registering a new class, one more row.
  - `native_shortcuts_are_command_keys_only`: `native_shortcut(FitAll)` and
    `native_shortcut(Tool(Clip))` are `None`; `OpenCloud` is Cmd O; `Redo` is
    Cmd Shift Z.
- [ ] **Step 2: Run** `cargo test -p cirrus-app menu_model` — expected FAIL
  (module missing).
- [ ] **Step 3: Implement** the types, `native_shortcut` and `menu_model`.
- [ ] **Step 4: Run** `cargo test -p cirrus-app menu_model` — expected PASS.
- [ ] **Step 5: Commit** `feat: add the platform-neutral menu model`
  (with `PROGRESS.md` row).

### Task 2: Native events, shortcut routing, in-window bar

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (fields `native_menus: bool`,
  `pending_keys: Vec<egui::Event>`; `raw_input_hook` that appends
  `pending_keys` to `raw.events`)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`menu_bar` skips the
  `MENUS` buttons when `native_menus`; `handle_shortcuts` skips a command whose
  pressed shortcut equals `native_shortcut(command)` when `native_menus`)
- Modify: `crates/cirrus-app/src/app/menu_model.rs` (event entry point, tests)

**Interfaces:**
- Consumes: `native_shortcut`, `MenuRow` (Task 1).
- Produces:
  ```rust
  impl CirrusApp {
      /// Runs a native menu click under the shortcut rules.
      pub(super) fn native_menu_event(&mut self, ctx: &egui::Context, command: Command);
  }
  ```
  Rules, in order: under `modal_open()` only `CommandPalette` and
  `KeyboardShortcuts` run; with `ctx.wants_keyboard_input()` and a command
  other than those two, push `egui::Event::Key { key, physical_key: None,
  pressed: true, repeat: false, modifiers }` and the matching release for
  `native_shortcut(command)` (or `command.shortcut()`) into `pending_keys` and
  request a repaint; otherwise `command_state` then `run_command`, or set
  `edit_tool.message` to the reason (same as `handle_shortcuts`).

- [ ] **Step 1: Write the failing tests**
  - `menu_titles_hide_with_native_menus`: harness with `native_menus = true`
    → `query_by_label("File")` is `None`, "Search commands" still present;
    with `false` → "File" present.
  - `native_undo_in_a_text_field_reaches_the_field`: make one undoable scene
    edit, focus a `TextEdit` (Boxes tab rename field), call
    `native_menu_event(ctx, Command::Undo)`, run → the edit is still applied
    and `pending_keys` was drained into a `Key::Z` press with Command.
  - `native_events_do_nothing_behind_a_modal`: `open_dialog = Some(..)`,
    `native_menu_event(ctx, Command::SelectAll)` → selection unchanged;
    `Command::CommandPalette` → palette opens.
  - `command_keys_skip_egui_with_native_menus`: `native_menus = true`, press
    Cmd A through egui input → selection unchanged (the native menu owns
    Cmd A); press `F` → the camera fits (plain keys still run in egui). Use
    Cmd A, not Cmd O: Open shows a blocking file dialog.
- [ ] **Step 2: Run** `cargo test -p cirrus-app native_` and
  `menu_titles_hide` — expected FAIL.
- [ ] **Step 3: Implement** the fields, `raw_input_hook`,
  `native_menu_event`, the `menu_bar` skip and the `handle_shortcuts` skip.
- [ ] **Step 4: Run** `cargo test -p cirrus-app` — expected PASS (existing
  menu tests unchanged, `native_menus` defaults to false).
- [ ] **Step 5: Commit** `feat: route native menu events through the shortcut rules`.

### Task 3: macOS menu bar with muda

**Files:**
- Modify: `crates/cirrus-app/Cargo.toml` (`muda = "0.22"` under the existing
  `[target.'cfg(target_os = "macos")'.dependencies]`)
- Create: `crates/cirrus-app/src/macos_menu.rs` (`#[cfg(target_os = "macos")]`)
- Modify: `crates/cirrus-app/src/lib.rs` (`#[cfg(target_os = "macos")] mod macos_menu;`)
- Modify: `crates/cirrus-app/src/app.rs` (`launch` builds it when
  `options.screenshot.is_none()`, sets `native_menus` on success, logs the
  error otherwise; `update` calls `sync` then drains events)

**Interfaces:**
- Consumes: `MenuModel`, `MenuRow`, `native_shortcut` (Task 1),
  `native_menu_event` (Task 2).
- Produces:
  ```rust
  pub(crate) struct NativeMenuBar { /* muda::Menu, top Submenus, item handles,
      id → Command map, last applied Vec<MenuModel>, event queue */ }
  impl NativeMenuBar {
      pub(crate) fn new(ctx: &egui::Context, model: &[MenuModel]) -> muda::Result<Self>;
      /// Applies changes: enabled/checked/text in place; a top menu whose
      /// structure (kinds, labels of submenus, row count) changed is rebuilt.
      pub(crate) fn sync(&mut self, model: &[MenuModel]);
      pub(crate) fn drain(&mut self) -> Vec<Command>;
  }
  ```
- Layout (spec section 3): app menu "Cirrus" = About (`PredefinedMenuItem::about`
  with name "Cirrus" and `env!("CARGO_PKG_VERSION")`), separator, hide,
  hide_others, show_all, separator, a `MenuItem` "Quit Cirrus" mapped to
  `Command::Quit` with Cmd Q. Then one `Submenu` per `MenuModel`. The Window
  submenu starts with `minimize`, `maximize` (Zoom), `fullscreen`, separator.
  `set_as_windows_menu_for_nsapp` on Window, `set_as_help_menu_for_nsapp` on
  Help, `init_for_nsapp` on the menu. Item ids are row paths
  (`"{menu}/{row}/{sub}"`), mapped to `Command`.
- Events: `MenuEvent::set_event_handler` pushes the id into an
  `Arc<Mutex<Vec<MenuId>>>` and calls `ctx.request_repaint()`.
- Accelerators: convert `native_shortcut` to `muda::accelerator::Accelerator`
  (Command → the macOS command modifier, keys O, S, E, K, Slash, Z, Y, A, I, Q).
  Confirm modifier and `Code` names with `cargo doc -p muda`.

- [ ] **Step 1: Add the dependency** and run `cargo build -p cirrus-app` on
  macOS — expected: builds. (The Windows build is checked by CI.)
- [ ] **Step 2: Implement** `NativeMenuBar` and wire it into `launch` and
  `update` (`sync(&self.menu_model())` each frame, then
  `for command in drain() { native_menu_event(ctx, command) }`).
- [ ] **Step 3: Real-app check A (double fire)**: run
  `cargo run --release -p cirrus-app`, open a cloud, press Cmd O once →
  exactly one file dialog. If two appear, the menu does not consume the key:
  stop and report (the Task 2 skip should already prevent it).
- [ ] **Step 4: Real-app check B (owner-run, full screen)**: each menu opens
  from the system bar; ticks follow the Window panels and Color by; creating a
  class adds it under Edit > Assign to; Cmd Q with unsaved changes shows the
  prompt; Cmd Z in a Boxes rename field undoes the text only; Help shows the
  macOS search field.
- [ ] **Step 5: Gate** (Global Constraints command) — expected PASS.
- [ ] **Step 6: Commit** `feat: show the menus in the macOS menu bar`.

### Task 4: Docs

**Files:**
- Modify: `docs/site/src/interface.md` (Menu bar section: on macOS the menus
  are in the system menu bar; app menu holds Quit; Window menu adds Minimize,
  Zoom, Enter Full Screen; Help has search)
- Modify: `docs/site/src/keyboard.md` (Redo also Cmd Shift Z on macOS)
- Modify: `docs/README.md` (spec status implemented, plan row)
- Modify: `docs/plans/done/round-06/PROGRESS.md` (Plan 04 table)

- [ ] **Step 1: Edit** the pages above.
- [ ] **Step 2: Gate** — expected PASS.
- [ ] **Step 3: Commit** `docs: describe the macOS menus`.
