# Usability test, 2026-12-18

Real-app walkthrough on Windows. Builds: 0.6.0 (main walkthrough), 0.6.2 (re-checks). Data: slam001 (19 M points), slam003.

## Covered

Open cloud, orbit, command palette, Detect planes (59), Find clutter (380 objects; footer fix confirmed in 0.6.2), Export dialog, Clean (statistical outlier), Clip box (save, scene save, reopen: box kept), Classify Ground, Geometric features, visualization modes, point budget, Merge (33.3 M points), Export LAS (counts match). Delete all (19 M points) then Restore all deleted (command palette): cloud came back whole.

## Findings

Open:

- **Scene dock dead while maximized** (0.6.2). Not a Nebula bug. On 0.6.4 a debug build logged the pointer position egui receives: it stopped updating past about x=1320 on a 1920-wide screen. `WindowFromPoint` returned `nebula-app` up to x=1371 and the Claude desktop app from x=1380 on: a transparent topmost window at x 1372 to 1908 sat over the right side of the screen and took the clicks. A restored window sits left of it, which is why restoring seemed to fix the dock. No code change.
- **Export size estimate low.** Dialog said up to 1.1 GB; the files total 3.2 GB. Fixed after 0.6.3: the estimate now adds 4 bytes per ticked scalar field.
- **Open-cloud picker cannot pick an `.octree` folder.** A native dialog cannot pick a file or a folder. Fixed after 0.6.3: the welcome card now has an Open .octree folder… button (File > Open .octree folder always worked).
- **Align by pairs opened unexpectedly** once. Not reproduced; no cause found.
- **Apply in Align by pairs and Fine align left the command open** (reported after the test). Fixed in 0.6.3: Apply returns to Navigate.
- **Performance popover.** Auto, High and Medium behaviour looked unclear during the test. Code review found no defect: Auto picks a tier from the GPU, each tier sets a point budget (High 2 M, Medium 1 M, Low 250 k). Possibly a wording issue; not pursued.
- **Merge size estimate low.** 667 MB estimated, 795 MB on disk. Fixed in 0.6.3: the estimate counts the Source field.

Not applicable: Purge is not a feature (Delete moves points to a Deleted layer).

## Not done

No test scope was set, so the list above is what was run.

## macOS pass, 0.6.5

Second pass, same day, on macOS 26.6.2 (Apple M5). Build: the released `nebula-0.6.5-universal-apple-darwin.dmg` installed to `/Applications/Nebula.app`, not a local `cargo run`. Data: the 400 k-point `terrain.octree` fixture, the only cloud on this Mac. The app was driven in the background through accessibility tooling while the user worked elsewhere, which limits what could be reached (see Not done). The DMG was fetched with `gh release download`, so Gatekeeper and the quarantine flag were not exercised.

### Covered

Install from the DMG, first launch, welcome card, the Mac menu bar, About, Help > Keyboard shortcuts, command palette, opening a cloud from the command line, orbit by drag, wheel zoom, View > Top view, the Export LAS/LAZ dialog, Help > Check for updates.

### Findings

- **Shortcut labels say `Ctrl` on macOS, but the bindings are `Cmd`.** The header badge reads `Ctrl K`, the command palette lists `Ctrl O`, `Ctrl S`, `Ctrl Shift S` and `Ctrl E`, and Help > Keyboard shortcuts lists `Ctrl O/S/Shift S/E/Q/Z/Y/A/I`. `Cmd-K` opens the palette; `Ctrl-K` does nothing. The labels need the platform modifier, and `Ctrl Q` in particular reads wrong next to the Mac menu bar's own `Cmd-Q`. Fixed after 0.6.5: `shortcut_text` spells the modifier per platform.
- **Redo is advertised as `Ctrl Y`.** The label now reads `Cmd Y`, but on macOS redo is `Cmd-Shift-Z`. The binding itself still needs a platform case; not done.
- **The View menu carries AppKit's window-tab items.** `Show Tab Bar` and `Show All Tabs` sit above the app's own entries. They come from the system unless window tabbing is disabled, and they do nothing useful in a single-window app.
- **The default window is 800x632.** With all three docks open the viewport is about 440 px wide. Everything stays legible and the Export dialog still fits, but it is tight for a first run; the dev screenshots use 1600x1000.

Checked and not defects:

- About shows "Nebula, Version 0.6.5 (0.6.5)". An earlier read that it did nothing was wrong: the panel had opened on another Space.
- Check for updates says "Nebula v0.6.5 is up to date", so the renamed repository constant resolves.
- The status bar reads `-- fps` at rest by design: `HealthTracker::update` clears its window when the viewport is not repainting.
- Quitting with an unsaved scene asks "Save changes to Untitled scene?" with Don't save, Cancel and Save, and adds "Point data on disk is never changed." Cancel returns to the app.
- The yellow block in the terrain fixture reads as data, not a render artifact: Top view shows it as a rectangle in plan, and yellow is the top of the height ramp. The fixture generator was not read to confirm it.

### Not done

- Native Open and Save panels. On macOS they run in a separate process, and the background accessibility tooling used here is not allowed to act on another process's panel beyond pressing Cancel, so Open cloud…, Open .octree folder…, Open scene… and every save or export that ends in a panel were not completed. Covering them needs full-screen control or a human at the keyboard. This is a limitation of the test harness, not a reported app problem. What was seen before cancelling: the panel opens at the last folder, the sidebar and list respond, and with a folder selected the Open button enables, so the Windows finding that a native dialog cannot pick a folder does not apply here.
- Scene save and reopen, drag and drop onto the welcome card, and conversion of a raw LAS/PLY through the UI.
- Any analysis tool, and anything at scale: the largest cloud on this Mac is 400 k points, so the Windows findings on large clouds do not have a macOS counterpart.
