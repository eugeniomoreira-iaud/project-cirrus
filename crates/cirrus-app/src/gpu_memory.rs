//! System RAM and dedicated video memory, probed once at startup.

const FALLBACK_DEDICATED: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuMemory {
    pub ram: u64,
    /// Dedicated video memory; `None` when the adapter shares system RAM.
    pub dedicated: Option<u64>,
}

/// Total system RAM in bytes.
pub fn system_ram() -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    system.total_memory()
}

pub fn probe(adapter: &wgpu::Adapter) -> GpuMemory {
    let info = adapter.get_info();
    let dedicated = (info.device_type == wgpu::DeviceType::DiscreteGpu)
        .then(|| platform_dedicated(adapter, &info).unwrap_or(FALLBACK_DEDICATED));
    GpuMemory {
        ram: system_ram(),
        dedicated,
    }
}

#[cfg(windows)]
fn platform_dedicated(_adapter: &wgpu::Adapter, info: &wgpu::AdapterInfo) -> Option<u64> {
    dxgi_dedicated(info.vendor, info.device)
}

#[cfg(target_os = "linux")]
fn platform_dedicated(adapter: &wgpu::Adapter, _info: &wgpu::AdapterInfo) -> Option<u64> {
    vulkan_dedicated(adapter)
}

#[cfg(target_os = "macos")]
fn platform_dedicated(_adapter: &wgpu::Adapter, _info: &wgpu::AdapterInfo) -> Option<u64> {
    metal_dedicated()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_dedicated(_adapter: &wgpu::Adapter, _info: &wgpu::AdapterInfo) -> Option<u64> {
    None
}

/// Largest `DedicatedVideoMemory` among DXGI adapters with the wgpu adapter's
/// vendor and device IDs, so it covers both the DX12 and Vulkan backends.
#[cfg(windows)]
fn dxgi_dedicated(vendor: u32, device: u32) -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: plain DXGI factory and adapter queries; every result is checked.
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .filter(|desc| desc.VendorId == vendor && desc.DeviceId == device)
            .map(|desc| desc.DedicatedVideoMemory as u64)
            .max()
    }
}

/// Largest device-local Vulkan memory heap of the adapter.
#[cfg(target_os = "linux")]
fn vulkan_dedicated(adapter: &wgpu::Adapter) -> Option<u64> {
    use ash::vk;
    // SAFETY: the hal adapter is only read while the guard is alive, and the
    // physical device belongs to the instance it is queried through.
    unsafe {
        let hal = adapter.as_hal::<wgpu::hal::api::Vulkan>()?;
        let properties = hal
            .shared_instance()
            .raw_instance()
            .get_physical_device_memory_properties(hal.raw_physical_device());
        properties
            .memory_heaps_as_slice()
            .iter()
            .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
            .map(|heap| heap.size)
            .max()
    }
}

/// Largest recommended working set among non-low-power Metal devices
/// (discrete GPUs on Intel Macs).
#[cfg(target_os = "macos")]
fn metal_dedicated() -> Option<u64> {
    metal::Device::all()
        .iter()
        .filter(|device| !device.is_low_power())
        .map(|device| device.recommended_max_working_set_size())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a GPU adapter"]
    fn probe_reads_this_machine() {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        else {
            eprintln!("no adapter, skipping");
            return;
        };
        let memory = probe(&adapter);
        println!("{:?}: {memory:?}", adapter.get_info());
        assert!(memory.ram > 0);
    }
}
