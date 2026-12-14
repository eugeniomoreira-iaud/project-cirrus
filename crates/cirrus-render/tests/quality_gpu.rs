mod common;

use std::sync::Arc;

use cirrus_core::Aabb;
use cirrus_render::{Camera, RenderLimits, SelectionStatus, ViewerEngine};

use common::{real_device, test_octree, view};

fn settle(limits: RenderLimits) -> Result<(SelectionStatus, u64), String> {
    let (_, device, queue) = real_device()?;
    let fixture = test_octree(1000, &[1000, 1000]);
    let mut engine =
        ViewerEngine::new(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb, limits);
    engine.attach(view(1).key, Arc::clone(&fixture.octree));
    engine.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(1)],
    );
    for _ in 0..600 {
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let status = engine.selection_status();
        if status != SelectionStatus::Loading {
            return Ok((status, engine.stats().visible_points));
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    Ok((SelectionStatus::Loading, engine.stats().visible_points))
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_selection_completes_on_a_small_octree() -> Result<(), String> {
    let (status, points) = settle(RenderLimits::default())?;
    assert_eq!(status, SelectionStatus::Complete);
    assert_eq!(points, 3000);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_reports_budget_limited_instead_of_hanging() -> Result<(), String> {
    let (status, _) = settle(RenderLimits {
        gpu_bytes: 1000 * 36 + 64 * 1024,
        ..Default::default()
    })?;
    assert_eq!(status, SelectionStatus::BudgetLimited);
    Ok(())
}
