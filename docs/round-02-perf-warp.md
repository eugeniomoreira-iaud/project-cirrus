# Round 02 performance and quality report: WARP, 2026-12-10

Machine: development laptop, no usable GPU. Adapter: Microsoft Basic Render
Driver (Dx12, `Cpu`), detected tier Low. Dataset: TJA drone octree,
30,736,350 points. Raw data and captures: `target/perf-report/` (not in Git).

## How it was measured

- **Offscreen harness** (`crates/cirrus-render/tests/visual_metrics.rs`,
  release build, 1280×720, 2 M budget, RGB, point size 2, EDL on unless
  noted). Each frame is prepare + submit + blocking GPU wait. It captures PNGs
  during loading and at fixed draw caps, sweeps frame cost against points
  drawn, and orbits 360° in 90 frames at four caps. Two views: "overview"
  (fitted) and "close" (5× closer). Run it with:

  ```powershell
  $env:CIRRUS_VISUAL_OCTREE="C:\Users\eugenio.moreira\cirrus-data\tja-drone.octree"
  cargo test -p cirrus-render --release --test visual_metrics -- --ignored --nocapture
  ```

- **Driven app session**: release build, Auto (Low), maximized window, three
  mouse orbit drags and a wheel zoom driven by computer use, recorded with
  `--dev-log`.
- Quality metric: mean absolute RGB difference from the settled 2 M image
  (0 = identical, lower is better), plus pixel coverage.

## Results

### Gate

Workspace tests: 361 passed, 16 ignored tests run and passed, except 2
`potree_compat` tests that fail because the external fixture is not
downloaded (`scripts/fetch-potree-fixture.ps1`). Unrelated to this work.

### Frame cost against points drawn (offscreen, overview)

| Points drawn | EDL on (ms) | EDL off (ms) |
| -----------: | ----------: | -----------: |
| 27 k         | 103         | 5            |
| 58 k         | 109         | 10           |
| 105 k        | 122         | 19           |
| 247 k        | 144         | 45           |
| 476 k        | 184         | 87           |
| 997 k        | 287         | 192          |
| 2.0 M        | 476         | 379          |

About 190 ns per point plus a fixed ~100 ms for eye-dome lighting at
1280×720. **EDL is the largest fixed cost on WARP.** Low already defaults it
off.

### Progressive loading (offscreen, 2 M budget)

First points after about 2 s (cold engine, warm disk cache); 2 M points
settled in about 13.5–14 s. Quality during loading, close view:

| Time  | Points | Fixed: coverage / diff | Adaptive: coverage / diff |
| ----: | -----: | ---------------------: | ------------------------: |
| 2.0 s | 124 k  | 36 % / 46.0            | 52 % / 25.1               |
| 3.4 s | 406 k  | 53 % / 29.6            | 54 % / 19.3               |
| 8.5 s | 1.36 M | 54 % / 5.4             | 54 % / 5.4                |

At moving caps, close view:

| Cap   | Fixed: coverage / diff | Adaptive: coverage / diff |
| ----: | ---------------------: | ------------------------: |
| 20 k  | 16 % / 46.6            | 53 % / 25.9               |
| 250 k | 46 % / 41.8            | 54 % / 20.6               |

Adaptive point size roughly halves the error while loading or moving, at the
same frame cost. Settled images are identical. In the overview the building
covers only 5 % of the screen, so 117 k points already fill it; more points
change little there, which is why the earlier test showed only the counter
rising. Side by side: `target/perf-report/comparison_close.png`.

### Orbit (offscreen, overview, EDL on)

| Cap   | fps | p95 frame (ms) | Refine after stop |
| ----: | --: | -------------: | ----------------: |
| 20 k  | 5.1 | 390            | 2.9 s             |
| 62 k  | 8.8 | 120            | 2.9 s             |
| 250 k | 6.7 | 157            | 3.0 s             |
| 2 M   | 2.1 | 506            | 2.9 s             |

No reload thrash: the cap never changed residency.

### Real app, driven drags (release, Low, maximized)

| Phase  | Frame interval p50 / p95 | App update | Render encode | Points drawn |
| ------ | -----------------------: | ---------: | ------------: | -----------: |
| Moving | 302 / 327 ms             | 1 ms       | 1 ms          | 27 k         |
| Rest   | 258 ms                   | 1 ms       | 1 ms          | 250 k        |

The adaptive moving cap fell from 62.5 k to its 20 k floor within four
frames, as designed. The root node alone holds 26.7 k points, so 27 k is the
practical minimum.

## Conclusions

1. **On WARP the window, not the points, limits speed.** Offscreen, 27 k
   points cost 5 ms without EDL, but the app frame takes about 300 ms. With
   app work and encoding at 1–2 ms, the rest is egui composition of the whole
   window, sampling the viewport texture, and presentation, all on the CPU.
   It grows with window size: about 120 ms in a small window, about 260 ms
   maximized.
2. **Adaptive point size is a clear quality win** during loading and motion,
   at no cost. Keep it on by default.
3. **EDL costs about 100 ms per frame on WARP.** Keep it off on Low.
4. Loading is now about 5× faster than before the frame-scaled uploads
   (2 M in about 14 s offscreen with EDL; about 6 s in the app at High).
5. The screen-capture tools show the viewport as blank on this machine;
   offscreen captures show correct rendering.

## Bottleneck probe (after the report)

Before building reduced-resolution rendering, the window cost was isolated.

| Run | Points drawn | Frame interval p50 | App render work |
| --- | --- | --- | --- |
| Empty scene, 1225x988 window | 0 | 288 ms | 0.1 ms |
| Scripted orbit, Low, Fifo | 250 k | 424 ms | 0.8 ms |
| Scripted orbit, Low, Immediate | 250 k | 421 ms | 0.8 ms |
| Scripted orbit, Low, Mailbox | 250 k | 425 ms | 0.8 ms |

Findings:

- With zero points the frame still takes about 290 ms. The point pass is not
  the bottleneck, so rendering points at reduced resolution would not help.
- Present mode (Fifo, Immediate, Mailbox, with frame latency 1) changes
  nothing. Present pacing is ruled out.
- The cost grows with window area and sits outside Cirrus code: egui's
  full-window composite and swapchain present on WARP.
- This machine is a QEMU virtual machine (512 GiB RAM) with no GPU, used
  through Remote Desktop (session `RDP-Tcp#0`). WARP is the only adapter, and
  every presented frame is remoted. The Low-tier numbers in this report
  describe this VM, not the RTX 4050 laptop used for earlier GPU evidence.

## Suggested next steps

- Do not build reduced-resolution rendering; the probe above shows it misses
  the bottleneck.
- Run the same harness at the physical console, or on a machine with a GPU,
  to get real Low/Medium/High numbers.
