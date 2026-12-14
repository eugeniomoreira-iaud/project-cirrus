# Native menus on macOS

Owner-agreed direction (December 2026). On macOS the app's menus move from the
in-window menu bar to the system menu bar. Windows and Linux keep the in-window
menu bar unchanged.

## 1. Why

In macOS full screen, touching the top edge of the screen slides the system
menu bar and the window's title bar down over the top ~52 pt of the window
(~65 pt with a notch). That overlay covers Cirrus's in-window menu bar, and a
click there reaches macOS, not the app: winit reports `CursorLeft` on the press,
egui sees `PointerGone`, and the menu button flashes without opening. Confirmed
with an input log from the owner's session.

macOS users also expect File, Edit and View in the system menu bar, together
with the standard application menu (Hide, Quit), the Window menu (Minimize,
Zoom, Enter Full Screen) and Help search. Cross-platform desktop apps built on
native toolkits (Qt apps such as CloudCompare and QGIS) follow this split.

## 2. Scope

- macOS only: a system menu bar built with the `muda` crate (a
  `cfg(target_os = "macos")` dependency of `cirrus-app`).
- One source of commands: the existing `MENUS` table in `commands.rs` drives
  both the native menus and the in-window menus. A native menu click runs the
  same `run_command` path as an in-window click.
- On macOS the in-window bar keeps the app lockup, the scene name and the
  command search button; its File…Help menu buttons are not drawn.
- Out of scope: native context menus, native dialogs beyond what exists, a
  custom title bar, any Windows or Linux change.

## 3. Menu layout on macOS

| Menu | Contents |
| --- | --- |
| Cirrus (app menu) | About Cirrus, separator, Hide Cirrus, Hide Others, Show All, separator, Quit Cirrus (Cmd Q) |
| File | `MENUS` File without Quit |
| Edit, Select, View, Classes, Filters, Tools | As `MENUS`, same order and separators |
| Window | Minimize, Zoom, Enter Full Screen (macOS items), separator, then `MENUS` Window (panel check rows, panel icons, Reset layout) |
| Help | `MENUS` Help; registered as the help menu so macOS adds its search field |

- Quit Cirrus runs `Command::Quit`, not the system terminate action, so the
  unsaved-changes prompt still appears.
- About Cirrus shows the macOS standard about panel with the app name and
  version.
- Dynamic rows expand as they do in-window: `Classes` (assign submenu, one row
  per class), `ColorModes` (one check row per colour mode), `Filters` (one row
  per filter), `Panels` (one check row per closable panel), `Diagnostics`.

## 4. State

Each frame the app computes a menu model (per row: id, label, enabled,
checked) from the same state the in-window menu reads (`command_state`,
selected cloud colour, panel visibility, class list). The native menu is
updated only where the model changed:

- enabled, checked and label changes update the existing native item;
- a change in a dynamic list (a class added, renamed or removed) rebuilds that
  submenu's rows only.

While a modal is open (`modal_open()`: unsaved prompt, class form, open dialog,
palette, shortcut sheet, export dialog) every command row is disabled, matching
the in-window rule that shortcuts and menus do not act behind a modal. The app
menu (Hide, Quit) and the macOS Window items stay enabled.

Disabled native rows cannot show the in-window "why disabled" hover text. That
is accepted; the in-window palette and tooltips keep it.

## 5. Keyboard shortcuts

Native rows bind a key equivalent only for shortcuts that carry Command:
Cmd O, Cmd S, Cmd Shift S, Cmd E, Cmd K, Cmd /, Cmd Z, Cmd Y, Cmd A, Cmd I,
Cmd Q. macOS then handles those keys through the menu, and egui no longer sees
them as key presses.

- Plain-key shortcuts (F, Shift F, 1, 3, 5, 7, E, T, C, I, M, L, P, R, Del,
  Enter, Esc) are not bound natively: a menu key equivalent would fire while
  typing in a text field. They stay handled by egui, as today, and the native
  rows show no key for them. The Keyboard Shortcuts sheet lists them.
- When a text field has keyboard focus (`ctx.wants_keyboard_input()`) and a
  native Cmd shortcut arrives for Undo, Redo or Select All, the app feeds the
  same key to egui instead of running the command, so the text field keeps its
  own undo and select-all. Today's in-window rule (shortcuts never fire while a
  text field has focus, except Cmd K and Cmd /) is preserved.
- Redo also accepts Cmd Shift Z on macOS, the platform's usual redo key, in
  addition to Cmd Y.

## 6. Events

`muda` delivers clicks on its own channel. The app installs an event handler
that stores the menu id and requests an egui repaint; the next frame maps the
id back to a `Command` (or a dynamic row) and runs it with the same rules as an
in-window click.

## 7. Structure

- A platform-neutral builder turns `MENUS` plus app state into the menu model
  (testable on every platform).
- A small macOS-only module owns the `muda` objects, applies model diffs and
  maps ids back to commands.
- `menu_bar` in `panels.rs` skips the menu buttons on macOS.

## 8. Checks

- Unit tests on the model: it mirrors `MENUS` (File without Quit on macOS),
  disables command rows under a modal, ticks the current colour mode and the
  open panels, expands one row per class.
- Unit test: a Cmd Z menu event with a text field focused reaches the text
  field, not `Command::Undo`.
- In-window menu tests and snapshots stay as they are for Windows and Linux;
  the macOS menu bar snapshot loses the menu titles.
- Real-app check on macOS, owner-run: in full screen, open each menu from the
  system bar; Quit with unsaved changes shows the prompt; Cmd Z in a Clip
  dialog field undoes the text, not the scene.

## 9. Open points for the plan

- Confirm `muda`'s current API for initialising the app menu after winit has
  launched `NSApplication` (eframe creation context) and for replacing winit's
  default menu.
- Confirm that a native key equivalent consumes the key before winit's
  `keyDown`, so a Cmd shortcut never runs twice.

## 10. Settled calls (agent, after the builder check)

- Cmd K and Cmd / stay enabled while the palette or the shortcut sheet is
  open, so each closes its own modal with its own key, as today.
- Whether the in-window menu buttons are hidden is a runtime flag set only
  when the native menu was built successfully. Headless runs, a failed `muda`
  init and Windows and Linux keep the in-window menus. Tests set the flag
  either way, so both layouts are covered on every CI runner.
- With a text field focused, every native Cmd shortcut except Cmd K and Cmd /
  is fed to egui as its key event (a synthetic `egui::Event::Key` with
  Command) instead of running the command. This keeps today's rule for all
  keys, not only Undo, Redo and Select All.
