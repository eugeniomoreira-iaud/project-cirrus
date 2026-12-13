# Adaptive render memory

Status: implemented by plan 03b (updated 2026-12-13). Approved by owner 2026-12-11. Amends the performance tiers of round 02
(`docs/plans/round-02/05-performance.md`).

## 1. Intent

Cirrus runs on Windows and macOS (and Linux), with or without a dedicated
graphics card, on machines from 8 GiB laptops to workstations. The render
memory limits and the performance tier must follow the machine, not fixed
numbers. Today the tier comes from the adapter type alone and each tier has
fixed limits (High 512 MiB GPU), so a 24 GiB Mac and an 8 GiB laptop with a
dedicated card both get 512 MiB, and a dedicated card's own memory is never
read.

## 2. Goals

- Read how much memory the GPU can use: dedicated video memory for a
  dedicated card, system RAM for an integrated GPU that shares it.
- Size the GPU node memory and the CPU decoded-node cache as fractions of
  that memory, with floors.
- Pick the Auto tier from the resulting GPU memory, not the adapter type
  alone.
- Keep manual tier choice: a lower tier scales the limits down.
- Never fail: any probe that cannot read memory falls back to a
  conservative value.

## 3. Non-goals

- Live memory pressure (current free VRAM, other apps). Limits are set when
  the renderer is built.
- Changing how the renderer evicts; it already keeps within its budgets.

## 4. Design

### 4.1 Memory probe

`GpuMemory { ram: u64, dedicated: Option<u64> }`, read once at startup from
the wgpu adapter the app uses:

| Platform, adapter | Dedicated memory source |
|---|---|
| Windows, any backend | DXGI: enumerate adapters, match the wgpu adapter's vendor and device IDs, take `DedicatedVideoMemory` |
| Linux, Vulkan | the adapter's Vulkan memory heaps marked device-local (largest), via `Adapter::as_hal` |
| macOS, discrete GPU (Intel Macs) | Metal: largest `recommendedMaxWorkingSetSize` of non-low-power devices |
| Integrated, Apple Silicon, software | none (shares RAM) |

RAM comes from `sysinfo`. A dedicated adapter whose probe fails is assumed
to have 2 GiB.

### 4.2 Limits

For the Auto (High) scale:

- Dedicated card: GPU = 60 % of dedicated memory.
- Shared memory: GPU = 25 % of RAM.
- CPU cache = 15 % of RAM.
- Floors: GPU 128 MiB, CPU 256 MiB.

Manual tiers scale the High limits: High 1, Medium 1/2, Low 1/4, each still
above the floors. Default point budgets stay High 2 M, Medium 1 M,
Low 250 k, clamped to what the GPU memory holds (128 bytes a point).

### 4.3 Auto tier

- Software, virtual and unknown adapters: Low.
- Otherwise by the High-scale GPU memory: at least 1 GiB High, at least
  384 MiB Medium, else Low.

The Auto label names the detected memory, e.g.
`Auto (High: dedicated GPU, 8 GiB)` or `Auto (High: shared memory, 24 GiB)`.

## 5. Constraints

- Probes are unsafe FFI; each is isolated in one function per platform,
  returns `Option<u64>`, and never panics.
- New dependencies, target-gated: `windows` 0.58 (same as wgpu-hal) on
  Windows, `ash` 0.38 (same as wgpu-hal) on Linux, `metal` 0.32
  (same as wgpu-hal) on macOS.
- The Windows and Linux probes are compile-checked on the macOS dev machine
  only; they are verified when run on such machines.
