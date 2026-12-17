# Plan 03b — Adaptive render memory

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Size render memory and pick the Auto performance tier from the machine's real memory, reading dedicated video memory on Windows, Linux and Intel Macs.

**Spec:** [adaptive-memory-design.md](../../../specs/done/round-03/adaptive-memory-design.md)

**Architecture:** A new `gpu_memory` module probes RAM (sysinfo) and dedicated video memory per platform (DXGI, Vulkan heaps, Metal) into a `GpuMemory` value. `performance.rs` turns that value into `RenderLimits` per tier and picks the Auto tier. `CirrusApp::new` probes once from the eframe wgpu adapter.

**Tech stack:** Rust, wgpu 27, eframe 0.33, sysinfo 0.36; new target-gated deps `windows` 0.58, `ash` 0.38, `metal` 0.32 (all already in Cargo.lock through wgpu-hal).

## Global Constraints

- Fractions (High scale): dedicated GPU = 60 % of dedicated memory; shared GPU = 25 % of RAM; CPU cache = 15 % of RAM. Floors: GPU 128 MiB, CPU 256 MiB.
- Tier scale: High 1, Medium 1/2, Low 1/4 of the High limits, floors still apply.
- Default point budgets: High 2 000 000, Medium 1 000 000, Low 250 000, clamped to `gpu_bytes / 128`.
- Auto tier: `DeviceType::Cpu | VirtualGpu | Other` → Low; else High-scale GPU ≥ 1 GiB → High, ≥ 384 MiB → Medium, else Low.
- A dedicated adapter whose probe returns `None` is treated as 2 GiB dedicated.
- Auto label copy: `"Auto ({tier}: dedicated GPU, {n} GiB)"`, `"Auto ({tier}: shared memory, {n} GiB)"`, `"Auto ({tier}: software renderer)"` (and the existing virtual/unknown kinds); `{n}` rounded to the nearest GiB, at least 1.
- Probes: one function per platform, `-> Option<u64>`, no panics, no `unwrap` on FFI results.
- Gate per AGENTS.md, plus `cargo check -p cirrus-app --target x86_64-pc-windows-msvc` and `--target x86_64-unknown-linux-gnu` (targets are installed).

---

### Task 1: Memory probe (`gpu_memory.rs`)

**Files:**
- Create: `crates/cirrus-app/src/gpu_memory.rs`
- Modify: `crates/cirrus-app/src/lib.rs` (or wherever modules are declared: `mod gpu_memory;`), `crates/cirrus-app/Cargo.toml`

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct GpuMemory { pub ram: u64, pub dedicated: Option<u64> }`
  - `pub fn probe(adapter: &wgpu::Adapter) -> GpuMemory` — `ram` from sysinfo; `dedicated` = `None` unless `adapter.get_info().device_type == DiscreteGpu`, then the platform probe, else `Some(2 GiB)` fallback.
  - Platform probes (private, `cfg`-gated):
    - `#[cfg(windows)] fn dxgi_dedicated(vendor: u32, device: u32) -> Option<u64>` — `CreateDXGIFactory1::<IDXGIFactory1>`, `EnumAdapters1(i)` until error, `GetDesc1`, max `DedicatedVideoMemory` among adapters with matching `VendorId`/`DeviceId`.
    - `#[cfg(target_os = "linux")] fn vulkan_dedicated(adapter: &wgpu::Adapter) -> Option<u64>` — `adapter.as_hal::<wgpu::hal::api::Vulkan>()`, `shared_instance().raw_instance().get_physical_device_memory_properties(raw_physical_device())`, largest heap with `vk::MemoryHeapFlags::DEVICE_LOCAL`.
    - `#[cfg(target_os = "macos")] fn metal_dedicated() -> Option<u64>` — `metal::Device::all()`, non-low-power devices, max `recommended_max_working_set_size()`.
    - Other targets: `None`.
- Cargo.toml:
  ```toml
  [target.'cfg(windows)'.dependencies]
  windows = { version = "0.58", features = ["Win32_Graphics_Dxgi", "Win32_Foundation"] }
  [target.'cfg(target_os = "linux")'.dependencies]
  ash = { version = "0.38", default-features = false }
  [target.'cfg(target_os = "macos")'.dependencies]
  metal = "0.32"
  ```
  Versions must resolve to the ones already in Cargo.lock (no new crate versions downloaded except features).

- [ ] **Step 1:** Add deps and module; write the probes.
- [ ] **Step 2:** Run `cargo build -p cirrus-app` and both cross-target `cargo check`s — Expected: PASS.
- [ ] **Step 3:** Add `#[ignore]` test `probe_reads_this_machine` that builds a wgpu instance/adapter (`pollster` or the existing test helper if any; skip if no adapter) and asserts `ram > 0`; prints the result. Run it locally with `--ignored`.
- [ ] **Step 4:** Gate. Commit `feat: probe GPU and system memory` with the PROGRESS row.

### Task 2: Limits and Auto tier from memory (`performance.rs`)

**Files:**
- Modify: `crates/cirrus-app/src/performance.rs`, `crates/cirrus-app/src/app.rs` (`CirrusApp::new`: probe and pass to `Performance::new`)
- Test: `performance.rs` unit tests

**Interfaces:**
- Consumes: Task 1 `GpuMemory`, `probe`.
- Produces:
  - `pub fn high_limits(memory: GpuMemory) -> RenderLimits` (memory parts per Global Constraints; `point_budget` 2 000 000 clamped).
  - `Tier::limits(self, memory: GpuMemory) -> RenderLimits` (scale + floors + clamped default budget); `Tier::max_budget(self, memory: GpuMemory) -> u64`.
  - `Tier::detect(device: wgpu::DeviceType, memory: GpuMemory) -> Tier`.
  - `Performance::new(device: Option<wgpu::DeviceType>, memory: GpuMemory)`; `Performance` stores `memory`; `tier()`-based callers use `self.memory`.
  - Removes `total_memory()`, `high_memory()`, `APPLE_SILICON` special-casing from the previous commit (Apple Silicon is just shared memory).
- [ ] **Step 1: Write failing tests:**
  - `dedicated_card_uses_its_own_memory`: `GpuMemory { ram: 16 GiB, dedicated: Some(8 GiB) }` → High limits GPU = 8 GiB × 0.6, CPU = 16 GiB × 0.15; `detect(DiscreteGpu)` == High.
  - `shared_memory_uses_a_quarter_of_ram`: `{ ram: 24 GiB, dedicated: None }` → GPU 6 GiB, CPU 15 %; `detect(IntegratedGpu)` == High.
  - `small_machines_drop_tiers`: `{ ram: 2 GiB, None }` → GPU 512 MiB → Medium; `{ ram: 1 GiB, None }` → 256 MiB → Low; `detect(Cpu, big)` == Low.
  - `manual_tiers_scale_with_floors`: Medium = half of High, Low = quarter, never below 128 MiB GPU / 256 MiB CPU.
  - `auto_label_names_memory`: `"Auto (High: dedicated GPU, 8 GiB)"`, `"Auto (High: shared memory, 24 GiB)"`, `"Auto (Low: software renderer)"`.
  - Update existing tests to construct `Performance::new(.., memory)` with explicit memory values (no dependence on the test machine).
- [ ] **Step 2: Run** `cargo test -p cirrus-app performance` — Expected: FAIL.
- [ ] **Step 3: Implement.** `CirrusApp::new` calls `gpu_memory::probe(&state.adapter)` when a wgpu render state exists, else `GpuMemory { ram: <sysinfo>, dedicated: None }`.
- [ ] **Step 4: Run** gate and both cross-target checks — Expected: PASS.
- [ ] **Step 5: Commit** `feat: size render memory from the machine` with the PROGRESS row.
