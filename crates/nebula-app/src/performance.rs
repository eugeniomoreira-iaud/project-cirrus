//! Performance tiers: render limits picked from the graphics adapter, and the
//! coarser draw while the camera moves.

use std::time::{Duration, Instant};

use nebula_render::RenderLimits;

use crate::gpu_memory::GpuMemory;

const MIB: u64 = 1024 * 1024;
const MIN_GPU_BYTES: u64 = 128 * MIB;
const MIN_CPU_BYTES: u64 = 256 * MIB;
/// How long the draw stays coarse after the last interacting frame.
pub const SETTLE: Duration = Duration::from_millis(250);
/// Frame interval the moving cap aims for while the camera moves.
pub const MOVING_TARGET: Duration = Duration::from_millis(33);
/// The moving cap never drops below this many points.
pub const MIN_MOVING_CAP: u64 = 20_000;
/// Lowest point budget the user can pick.
pub const MIN_BUDGET: u64 = 50_000;
/// GPU bytes allowed per budgeted point. A point is 40 bytes, but nodes are
/// resident whole while the blend draws only part of the next band, and the
/// LRU keeps recent nodes plus staging: the --dev-log measured 90 to 124 bytes
/// per selected point. 128 keeps the budget inside the tier's GPU memory.
const GPU_BYTES_PER_POINT: u64 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    High,
    Medium,
    Low,
}

/// High-tier limits for `memory`: 60 % of a dedicated card's memory or a
/// quarter of shared RAM for the GPU, 15 % of RAM for the decoded-node cache.
pub fn high_limits(memory: GpuMemory) -> RenderLimits {
    let gpu_bytes = match memory.dedicated {
        Some(dedicated) => dedicated * 60 / 100,
        None => memory.ram / 4,
    }
    .max(MIN_GPU_BYTES);
    RenderLimits {
        point_budget: 2_000_000.min(gpu_bytes / GPU_BYTES_PER_POINT),
        cpu_bytes: (memory.ram * 15 / 100).max(MIN_CPU_BYTES),
        gpu_bytes,
    }
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::High, Tier::Medium, Tier::Low];

    /// Software, virtual and unknown adapters are usually remote desktops,
    /// VMs or odd drivers, so they start Low; the user can raise the tier.
    /// Others start by how much GPU memory the High tier gets.
    pub fn detect(device: wgpu::DeviceType, memory: GpuMemory) -> Self {
        match device {
            wgpu::DeviceType::Cpu | wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => {
                Tier::Low
            }
            _ => match high_limits(memory).gpu_bytes {
                gpu if gpu >= 1024 * MIB => Tier::High,
                gpu if gpu >= 384 * MIB => Tier::Medium,
                _ => Tier::Low,
            },
        }
    }

    /// The High limits scaled by 1, 1/2 or 1/4, above the floors, with the
    /// tier's default point budget clamped to what the GPU memory holds.
    pub fn limits(self, memory: GpuMemory) -> RenderLimits {
        let high = high_limits(memory);
        let (divisor, budget) = match self {
            Tier::High => (1, 2_000_000),
            Tier::Medium => (2, 1_000_000),
            Tier::Low => (4, 250_000),
        };
        let gpu_bytes = (high.gpu_bytes / divisor).max(MIN_GPU_BYTES);
        RenderLimits {
            point_budget: budget.min(gpu_bytes / GPU_BYTES_PER_POINT),
            cpu_bytes: (high.cpu_bytes / divisor).max(MIN_CPU_BYTES),
            gpu_bytes,
        }
    }

    pub fn edl_default(self) -> bool {
        self != Tier::Low
    }

    /// Highest point budget the tier's GPU memory holds without evicting.
    pub fn max_budget(self, memory: GpuMemory) -> u64 {
        self.limits(memory).gpu_bytes / GPU_BYTES_PER_POINT
    }

    /// Share of the selection budget first drawn while the camera moves,
    /// before the moving cap adapts to measured frames.
    pub fn motion_fraction(self) -> f64 {
        match self {
            Tier::High => 0.5,
            Tier::Medium => 0.35,
            Tier::Low => 0.25,
        }
    }

    /// Texels per side of the still's shadow map (R77).
    pub fn shadow_map(self) -> u32 {
        match self {
            Tier::High | Tier::Medium => 4096,
            Tier::Low => 2048,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::High => "High",
            Tier::Medium => "Medium",
            Tier::Low => "Low",
        }
    }
}

/// Auto follows the detected tier; the others pin one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Auto,
    Fixed(Tier),
}

pub struct Performance {
    pub choice: Choice,
    pub detected: Tier,
    /// This machine's memory, which sizes every tier's limits.
    pub memory: GpuMemory,
    /// Why Auto picked `detected`, for example "software renderer".
    pub adapter_kind: &'static str,
    /// Memory pool named in the Auto label; none for software adapters.
    pool: Option<u64>,
    /// The user toggled EDL this run, so tier changes leave it alone.
    pub edl_touched: bool,
    /// CPU and GPU limits waiting for an empty scene to rebuild the engine.
    pub pending: Option<RenderLimits>,
    /// Points selected, loaded and drawn at rest; the user may change it.
    pub budget: u64,
    /// Splats sized from node spacing, so loading refines visibly.
    pub adaptive_points: bool,
    /// Points drawn while moving, adapted to `MOVING_TARGET` from measured
    /// frame intervals.
    moving: u64,
    /// Last interacting frame.
    last_motion: Option<Instant>,
    /// Begin of the previous frame and whether it was interacting.
    last_frame: Option<(Instant, bool)>,
    /// Smoothed interval between interacting frames, in seconds.
    interval: Option<f64>,
}

impl Performance {
    pub fn new(device: Option<wgpu::DeviceType>, memory: GpuMemory) -> Self {
        let device = device.unwrap_or(wgpu::DeviceType::DiscreteGpu);
        let detected = Tier::detect(device, memory);
        let budget = detected.limits(memory).point_budget;
        Self {
            choice: Choice::Auto,
            detected,
            memory,
            pool: match device {
                wgpu::DeviceType::DiscreteGpu => Some(memory.dedicated.unwrap_or(memory.ram)),
                wgpu::DeviceType::IntegratedGpu => Some(memory.ram),
                _ => None,
            },
            adapter_kind: match device {
                wgpu::DeviceType::DiscreteGpu => "dedicated GPU",
                wgpu::DeviceType::IntegratedGpu => "shared memory",
                wgpu::DeviceType::Cpu => "software renderer",
                wgpu::DeviceType::VirtualGpu => "virtual GPU",
                wgpu::DeviceType::Other => "unknown adapter",
            },
            edl_touched: false,
            pending: None,
            budget,
            adaptive_points: true,
            moving: (budget as f64 * detected.motion_fraction()) as u64,
            last_motion: None,
            last_frame: None,
            interval: None,
        }
    }

    /// Resets the budget and moving cap to the current tier's defaults.
    pub fn reset_budget(&mut self) {
        let tier = self.tier();
        self.budget = tier.limits(self.memory).point_budget;
        self.moving = (self.budget as f64 * tier.motion_fraction()) as u64;
    }

    pub fn tier(&self) -> Tier {
        match self.choice {
            Choice::Auto => self.detected,
            Choice::Fixed(tier) => tier,
        }
    }

    pub fn auto_label(&self) -> String {
        let tier = self.detected.name();
        match self.pool {
            Some(pool) => {
                let gib = ((pool + 512 * MIB) / (1024 * MIB)).max(1);
                format!("Auto ({tier}: {}, {gib} GiB)", self.adapter_kind)
            }
            None => format!("Auto ({tier}: {})", self.adapter_kind),
        }
    }

    /// Limits for a scene saved with `saved`. The saved point budget stays,
    /// up to what the tier's GPU memory holds; memory limits are this
    /// machine's tier limits, so a laptop scene uses a workstation's memory
    /// and a workstation scene fits a laptop.
    pub fn scene_limits(&self, saved: RenderLimits) -> RenderLimits {
        let tier = self.tier();
        RenderLimits {
            point_budget: saved.point_budget.min(tier.max_budget(self.memory)),
            ..tier.limits(self.memory)
        }
    }

    /// Slider maximum: what the tier's GPU memory holds, and no more than the
    /// open clouds' points (`total`, 0 when none is open).
    pub fn max_budget(&self, total: u64) -> u64 {
        let memory = self.tier().max_budget(self.memory);
        match total {
            0 => memory,
            total => memory.min(total),
        }
        .max(MIN_BUDGET)
    }

    /// Records a frame that began at `begin`. Between two interacting frames
    /// the interval measures a frame drawn at the moving cap, so the cap grows
    /// when frames beat `MOVING_TARGET` and shrinks when they miss. Intervals
    /// also carry input-event timing (8 to 50 ms on macOS while orbiting), so
    /// they are smoothed and a dead band ignores small misses: a cap that
    /// jumped every frame made the drawn set flicker.
    pub fn record_frame(&mut self, begin: Instant, interacting: bool) {
        if interacting {
            self.last_motion = Some(begin);
        }
        if let Some((previous, true)) = self.last_frame {
            if interacting {
                let interval = begin.saturating_duration_since(previous).as_secs_f64();
                let smoothed =
                    0.8 * self.interval.unwrap_or(MOVING_TARGET.as_secs_f64()) + 0.2 * interval;
                self.interval = Some(smoothed);
                let ratio = MOVING_TARGET.as_secs_f64() / smoothed.max(1e-6);
                if !(0.85..=1.15).contains(&ratio) {
                    let cap = (self.moving_cap() as f64 * ratio.clamp(0.9, 1.1)) as u64;
                    self.moving = cap.clamp(MIN_MOVING_CAP, self.budget.max(MIN_MOVING_CAP));
                }
            }
        }
        self.last_frame = Some((begin, interacting));
    }

    /// Draw cap for an interacting frame.
    pub fn moving_cap(&self) -> u64 {
        self.moving.min(self.budget)
    }

    /// Draw cap for a frame at `now` without interaction, and how long until
    /// it returns to the full budget.
    pub fn draw_cap(&self, now: Instant) -> (u64, Option<Duration>) {
        match self
            .last_motion
            .map(|last| now.saturating_duration_since(last))
        {
            Some(elapsed) if elapsed < SETTLE => (self.moving_cap(), Some(SETTLE - elapsed)),
            _ => (self.budget, None),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tier_shadow_map_defaults() {
        assert_eq!(Tier::High.shadow_map(), 4096);
        assert_eq!(Tier::Medium.shadow_map(), 4096);
        assert_eq!(Tier::Low.shadow_map(), 2048);
        let bad = crate::looks::RenderSettingsDto {
            shadow_map: Some(3000),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }

    use super::*;

    const GIB: u64 = 1024 * MIB;
    const BIG: GpuMemory = GpuMemory {
        ram: 16 * GIB,
        dedicated: None,
    };
    const SMALL: GpuMemory = GpuMemory {
        ram: GIB,
        dedicated: None,
    };

    fn shared(ram: u64) -> GpuMemory {
        GpuMemory {
            ram,
            dedicated: None,
        }
    }

    #[test]
    fn dedicated_card_uses_its_own_memory() {
        let memory = GpuMemory {
            ram: 16 * GIB,
            dedicated: Some(8 * GIB),
        };
        let high = high_limits(memory);
        assert_eq!(high.gpu_bytes, 8 * GIB * 60 / 100);
        assert_eq!(high.cpu_bytes, 16 * GIB * 15 / 100);
        assert_eq!(high.point_budget, 2_000_000);
        assert_eq!(
            Tier::detect(wgpu::DeviceType::DiscreteGpu, memory),
            Tier::High
        );
    }

    #[test]
    fn shared_memory_uses_a_quarter_of_ram() {
        let memory = shared(24 * GIB);
        let high = high_limits(memory);
        assert_eq!(high.gpu_bytes, 6 * GIB);
        assert_eq!(high.cpu_bytes, 24 * GIB * 15 / 100);
        assert_eq!(
            Tier::detect(wgpu::DeviceType::IntegratedGpu, memory),
            Tier::High
        );
    }

    #[test]
    fn small_machines_drop_tiers() {
        let integrated = wgpu::DeviceType::IntegratedGpu;
        assert_eq!(high_limits(shared(2 * GIB)).gpu_bytes, 512 * MIB);
        assert_eq!(Tier::detect(integrated, shared(2 * GIB)), Tier::Medium);
        assert_eq!(high_limits(shared(GIB)).gpu_bytes, 256 * MIB);
        assert_eq!(Tier::detect(integrated, shared(GIB)), Tier::Low);
        for device in [
            wgpu::DeviceType::Cpu,
            wgpu::DeviceType::VirtualGpu,
            wgpu::DeviceType::Other,
        ] {
            assert_eq!(
                Tier::detect(device, shared(64 * GIB)),
                Tier::Low,
                "{device:?}"
            );
        }
    }

    #[test]
    fn manual_tiers_scale_with_floors() {
        let high = Tier::High.limits(BIG);
        let medium = Tier::Medium.limits(BIG);
        let low = Tier::Low.limits(BIG);
        assert_eq!(medium.gpu_bytes, high.gpu_bytes / 2);
        assert_eq!(medium.cpu_bytes, high.cpu_bytes / 2);
        assert_eq!(low.gpu_bytes, high.gpu_bytes / 4);
        assert_eq!(low.cpu_bytes, high.cpu_bytes / 4);
        assert_eq!(
            (high.point_budget, medium.point_budget, low.point_budget),
            (2_000_000, 1_000_000, 250_000)
        );
        let tiny = Tier::Low.limits(shared(GIB / 2));
        assert_eq!((tiny.gpu_bytes, tiny.cpu_bytes), (128 * MIB, 256 * MIB));
        let clamped = Tier::High.limits(shared(GIB / 2));
        assert_eq!(
            clamped.point_budget,
            128 * MIB / 128,
            "budget fits GPU memory"
        );
    }

    #[test]
    fn auto_label_names_memory() {
        use wgpu::DeviceType::*;
        let dedicated = GpuMemory {
            ram: 16 * GIB,
            dedicated: Some(8 * GIB),
        };
        let label = |device, memory| Performance::new(Some(device), memory).auto_label();
        assert_eq!(
            label(DiscreteGpu, dedicated),
            "Auto (High: dedicated GPU, 8 GiB)"
        );
        assert_eq!(
            label(IntegratedGpu, shared(24 * GIB)),
            "Auto (High: shared memory, 24 GiB)"
        );
        assert_eq!(
            label(IntegratedGpu, shared(GIB / 4)),
            "Auto (Low: shared memory, 1 GiB)"
        );
        assert_eq!(label(Cpu, BIG), "Auto (Low: software renderer)");
        assert_eq!(label(VirtualGpu, BIG), "Auto (Low: virtual GPU)");
        assert_eq!(label(Other, BIG), "Auto (Low: unknown adapter)");
    }

    #[test]
    fn max_budget_stops_at_the_open_points() {
        let performance = Performance::new(Some(wgpu::DeviceType::Cpu), BIG);
        let memory = Tier::Low.max_budget(BIG);
        assert_eq!(performance.max_budget(0), memory);
        assert_eq!(performance.max_budget(300_000), 300_000);
        assert_eq!(performance.max_budget(u64::MAX), memory);
        assert_eq!(performance.max_budget(10), MIN_BUDGET);
    }

    #[test]
    fn cap_drops_while_moving_and_returns_after_settling() {
        let mut performance = Performance::new(Some(wgpu::DeviceType::Cpu), BIG);
        let t0 = Instant::now();
        assert_eq!(performance.draw_cap(t0), (250_000, None));
        assert_eq!(performance.moving_cap(), 62_500, "Low starts at a quarter");
        performance.record_frame(t0, true);
        assert_eq!(performance.draw_cap(t0), (62_500, Some(SETTLE)));
        let later = t0 + Duration::from_millis(100);
        performance.record_frame(later, false);
        assert_eq!(
            performance.draw_cap(later),
            (62_500, Some(Duration::from_millis(150)))
        );
        assert_eq!(performance.draw_cap(t0 + SETTLE), (250_000, None));
    }

    #[test]
    fn moving_cap_adapts_to_frame_intervals_within_bounds() {
        let mut performance = Performance::new(Some(wgpu::DeviceType::Cpu), BIG);
        let start = performance.moving_cap();
        let mut t = Instant::now();
        let mut drag = |performance: &mut Performance, step: Duration, frames: usize| {
            for _ in 0..frames {
                t += step;
                performance.record_frame(t, true);
            }
        };
        drag(&mut performance, Duration::from_millis(100), 1);
        assert_eq!(
            performance.moving_cap(),
            start,
            "first frame has no interval"
        );
        drag(&mut performance, Duration::from_millis(100), 1);
        assert_eq!(performance.moving_cap(), (start as f64 * 0.9) as u64);
        drag(&mut performance, Duration::from_millis(400), 50);
        assert_eq!(
            performance.moving_cap(),
            MIN_MOVING_CAP,
            "slow frames floor"
        );
        drag(&mut performance, Duration::from_millis(5), 100);
        assert_eq!(
            performance.moving_cap(),
            performance.budget,
            "fast frames cap at budget"
        );

        // A pause between drags is not a measured moving frame.
        performance.record_frame(t + Duration::from_secs(5), false);
        performance.record_frame(t + Duration::from_secs(10), true);
        assert_eq!(performance.moving_cap(), performance.budget);

        performance.budget = 100_000;
        assert_eq!(performance.moving_cap(), 100_000, "never above the budget");
        performance.reset_budget();
        assert_eq!(
            (performance.budget, performance.moving_cap()),
            (250_000, 62_500)
        );
        assert_eq!(
            Tier::Low.max_budget(BIG),
            Tier::Low.limits(BIG).gpu_bytes / 128
        );
    }

    #[test]
    fn moving_cap_holds_steady_under_jittery_event_intervals() {
        let mut performance = Performance::new(Some(wgpu::DeviceType::DiscreteGpu), BIG);
        let start = performance.moving_cap();
        let mut t = Instant::now();
        let mut previous = start;
        // Orbiting on macOS: intervals alternate 8 and 50 ms, mean 29 ms.
        for frame in 0..200 {
            t += Duration::from_millis(if frame % 2 == 0 { 8 } else { 50 });
            performance.record_frame(t, true);
            let cap = performance.moving_cap();
            assert!(cap >= start, "frame {frame}: {cap} below {start}");
            assert!(
                cap as f64 <= previous as f64 * 1.1 + 1.0,
                "frame {frame}: {previous} to {cap}"
            );
            previous = cap;
        }
    }

    #[test]
    fn scene_limits_use_the_tier_memory_and_clamp_the_budget() {
        let mut performance = Performance::new(Some(wgpu::DeviceType::Cpu), SMALL);
        let saved = RenderLimits {
            point_budget: 100_000,
            cpu_bytes: 1024 * MIB,
            gpu_bytes: 64 * MIB,
        };
        let auto = performance.scene_limits(saved);
        assert_eq!(
            (auto.point_budget, auto.cpu_bytes, auto.gpu_bytes),
            (100_000, 256 * MIB, 128 * MIB)
        );
        performance.choice = Choice::Fixed(Tier::High);
        let fixed = performance.scene_limits(saved);
        let high = Tier::High.limits(SMALL);
        assert_eq!(
            (fixed.point_budget, fixed.cpu_bytes, fixed.gpu_bytes),
            (100_000, high.cpu_bytes, high.gpu_bytes)
        );
        performance.choice = Choice::Auto;
        let huge = performance.scene_limits(RenderLimits {
            point_budget: 50_000_000,
            ..saved
        });
        assert_eq!(
            huge.point_budget,
            Tier::Low.max_budget(SMALL),
            "fits GPU memory"
        );
    }
}
