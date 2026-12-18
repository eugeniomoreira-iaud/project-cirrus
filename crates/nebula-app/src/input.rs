use nebula_render::Camera;

const ORBIT_RADIANS_PER_PIXEL: f64 = 0.005;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewportInput {
    pub hovered: bool,
    pub dragging: bool,
    pub keyboard_owned: bool,
    pub pointer_delta: [f64; 2],
    pub wheel: f64,
    pub middle_down: bool,
    pub left_down: bool,
    /// Right-drag orbits in every tool.
    pub right_down: bool,
    /// Shift turns an orbit drag into a pan.
    pub shift_down: bool,
}

pub fn apply_navigation(camera: &mut Camera, input: ViewportInput, viewport: [u32; 2]) {
    if input.keyboard_owned {
        return;
    }

    if input.dragging {
        let orbiting = input.left_down || input.right_down;
        if input.middle_down || (input.shift_down && orbiting) {
            camera.pan(input.pointer_delta, viewport);
        } else if orbiting {
            // Dragging right turns the scene right (the camera goes left).
            camera.orbit([
                -input.pointer_delta[0] * ORBIT_RADIANS_PER_PIXEL,
                input.pointer_delta[1] * ORBIT_RADIANS_PER_PIXEL,
            ]);
        }
    }

    if input.hovered {
        camera.zoom(input.wheel);
    }
}

pub fn logical_delta_to_physical(delta: [f32; 2], pixels_per_point: f32) -> [f64; 2] {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    [f64::from(delta[0] * scale), f64::from(delta[1] * scale)]
}

pub fn logical_position_to_physical(
    position: [f32; 2],
    viewport_origin: [f32; 2],
    pixels_per_point: f32,
    viewport: [u32; 2],
) -> [u32; 2] {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    std::array::from_fn(|axis| {
        let pixel = ((position[axis] - viewport_origin[axis]) * scale)
            .floor()
            .max(0.0);
        (pixel as u32).min(viewport[axis].saturating_sub(1))
    })
}
