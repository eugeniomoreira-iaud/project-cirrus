# Usability test, 2026-12-18

Real-app walkthrough on Windows. Builds: 0.6.0 (main walkthrough), 0.6.2 (re-checks). Data: slam001 (19 M points), slam003.

## Covered

Open cloud, orbit, command palette, Detect planes (59), Find clutter (380 objects; footer fix confirmed in 0.6.2), Export dialog, Clean (statistical outlier), Clip box (save, scene save, reopen: box kept), Classify Ground, Geometric features, visualization modes, point budget, Merge (33.3 M points), Export LAS (counts match). Delete all (19 M points) then Restore all deleted (command palette): cloud came back whole.

## Findings

Open:

- **Scene dock dead while maximized** (0.6.2). The Scene eye toggle and the Measures tab ignore clicks; they work once the window is restored. Menu bar still works. Cause unknown. Follow-up on 0.6.3: with the window maximized, the left rail and the menu bar respond but nothing right of about x=1050 does (dock, view cube, Search commands). The injected clicks land exactly where intended (checked with the cursor position in physical pixels), and the app uses default eframe window options with no scale override. Only seen with injected mouse input on a 132% DPI display; not reported with a real mouse. Treated as a likely input-injection artifact, not an app bug; recheck with a real mouse on a maximized window.
- **Export size estimate low.** Dialog said up to 1.1 GB; the files total 3.2 GB. Fixed after 0.6.3: the estimate now adds 4 bytes per ticked scalar field.
- **Open-cloud picker cannot pick an `.octree` folder.** A native dialog cannot pick a file or a folder. Fixed after 0.6.3: the welcome card now has an Open .octree folder… button (File > Open .octree folder always worked).
- **Align by pairs opened unexpectedly** once. Not reproduced; no cause found.
- **Apply in Align by pairs and Fine align left the command open** (reported after the test). Fixed in 0.6.3: Apply returns to Navigate.
- **Performance popover.** Auto, High and Medium behaviour looked unclear during the test. Code review found no defect: Auto picks a tier from the GPU, each tier sets a point budget (High 2 M, Medium 1 M, Low 250 k). Possibly a wording issue; not pursued.
- **Merge size estimate low.** 667 MB estimated, 795 MB on disk. Fixed in 0.6.3: the estimate counts the Source field.

Not applicable: Purge is not a feature (Delete moves points to a Deleted layer).

## Not done

No test scope was set, so the list above is what was run.
