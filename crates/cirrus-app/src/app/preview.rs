//! The Render tool's rendered preview and frame guide.

use cirrus_render::quality::Look;
use cirrus_render::{Camera, Projection};
use eframe::egui;

/// Samples the preview accumulates before it stops.
const PREVIEW_SAMPLES: u32 = 64;

/// Camera, viewport, resolved look and scrub time bits; a change restarts the preview.
pub type PreviewKey = (Camera, [u32; 2], Look, Option<u64>);

#[derive(Default)]
pub struct PreviewState {
    samples: u32,
    key: Option<PreviewKey>,
}

impl PreviewState {
    /// (index, accumulated) of the sample to draw this frame, or None when
    /// 64 are done. A changed key restarts at (0, 0).
    pub fn next(&mut self, key: PreviewKey) -> Option<(u32, u32)> {
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.samples = 0;
        }
        (self.samples < PREVIEW_SAMPLES).then(|| {
            self.samples += 1;
            (self.samples - 1, self.samples - 1)
        })
    }
}

/// Largest rect of `output` aspect centred in `viewport`.
pub fn frame_guide(viewport: egui::Rect, output: [u32; 2]) -> egui::Rect {
    let [w, h] = output.map(|side| side.max(1) as f32);
    let scale = (viewport.width() / w).min(viewport.height() / h);
    egui::Rect::from_center_size(viewport.center(), egui::vec2(w * scale, h * scale))
}

/// The still camera showing exactly the guide: unchanged when the output
/// is no wider than the viewport; otherwise vertical FOV (perspective,
/// `2·atan(tan(fov/2)·va/oa)`) or ortho height scaled by `va/oa`.
pub fn frame_camera(camera: &Camera, viewport: [u32; 2], output: [u32; 2]) -> Camera {
    let aspect = |[w, h]: [u32; 2]| f64::from(w.max(1)) / f64::from(h.max(1));
    let ratio = aspect(viewport) / aspect(output);
    let mut camera = camera.clone();
    if ratio < 1.0 {
        match camera.projection {
            Projection::Perspective => {
                camera.vertical_fov = 2.0 * ((camera.vertical_fov / 2.0).tan() * ratio).atan();
            }
            Projection::Orthographic => camera.ortho_height *= ratio,
        }
    }
    camera
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirrus_core::Aabb;

    fn camera() -> Camera {
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0)
    }

    #[test]
    fn preview_accumulates_to_64_then_stops_and_restarts_on_change() {
        let key = (camera(), [100, 100], Look::default(), None);
        let mut state = PreviewState::default();
        for i in 0..64 {
            assert_eq!(state.next(key.clone()), Some((i, i)));
        }
        assert_eq!(state.next(key.clone()), None);
        let mut moved = key.clone();
        moved.0.yaw += 0.1;
        assert_eq!(state.next(moved), Some((0, 0)));
        state.next(key.clone());
        state.next(key.clone());
        assert_eq!(
            state.next((key.0.clone(), [200, 100], key.2.clone(), None)),
            Some((0, 0))
        );
        let mut look = key.2.clone();
        look.exposure += 0.5;
        assert_eq!(
            state.next((key.0.clone(), [200, 100], look, None)),
            Some((0, 0))
        );
    }

    #[test]
    fn preview_restarts_when_the_scrub_time_changes() {
        let key = (camera(), [100, 100], Look::default(), None);
        let mut state = PreviewState::default();
        state.next(key.clone());
        assert_eq!(state.next(key.clone()), Some((1, 1)));
        let scrubbed = (key.0, key.1, key.2, Some(1.5f64.to_bits()));
        assert_eq!(state.next(scrubbed), Some((0, 0)));
    }

    #[test]
    fn frame_guide_fits_the_output_aspect() {
        let viewport =
            egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(1600.0, 1000.0));
        let guide = frame_guide(viewport, [1920, 1080]);
        assert_eq!(guide.size(), egui::vec2(1600.0, 900.0));
        assert_eq!(guide.center(), viewport.center());
        let guide = frame_guide(viewport, [1000, 1000]);
        assert_eq!(guide.size(), egui::vec2(1000.0, 1000.0));
        assert_eq!(guide.center(), viewport.center());
    }

    #[test]
    fn frame_camera_matches_the_guide() {
        let live = camera();
        let wide = frame_camera(&live, [1000, 1000], [2000, 1000]);
        let half = (live.vertical_fov / 2.0).tan() / 2.0;
        assert!(((wide.vertical_fov / 2.0).tan() - half).abs() < 1e-12);
        assert_eq!(frame_camera(&live, [1000, 1000], [500, 1000]), live);
        let mut ortho = live.clone();
        ortho.projection = Projection::Orthographic;
        let framed = frame_camera(&ortho, [1000, 1000], [2000, 1000]);
        assert!((framed.ortho_height - ortho.ortho_height / 2.0).abs() < 1e-12);
    }

    #[test]
    #[ignore = "needs a GPU adapter"]
    fn leaving_the_render_tool_releases_quality() {
        use crate::app::Tool;
        let mut harness = crate::app::tests::app_harness();
        let state =
            egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup());
        let app = harness.state_mut();
        app.startup_error = None;
        app.engine = Some(cirrus_render::ViewerEngine::new(
            &state.device,
            &state.queue,
            state.target_format,
            Default::default(),
        ));
        app.render_state = Some(state);
        app.set_tool(Tool::Render);
        harness.run_steps(2);
        let resident = |h: &egui_kittest::Harness<'_, crate::app::CirrusApp>| {
            h.state().engine.as_ref().unwrap().quality_resident()
        };
        assert!(resident(&harness));
        harness.state_mut().set_tool(Tool::Navigate);
        harness.run_steps(1);
        assert!(!resident(&harness));
    }
}
