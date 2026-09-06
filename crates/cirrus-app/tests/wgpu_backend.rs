#[cfg(target_os = "windows")]
#[test]
fn shipping_build_enables_a_windows_wgpu_backend() {
    let enabled = wgpu::Instance::enabled_backend_features();
    assert!(enabled.intersects(wgpu::Backends::DX12 | wgpu::Backends::VULKAN));
}
