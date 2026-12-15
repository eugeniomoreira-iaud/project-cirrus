struct Uniforms {
    view_projection: mat4x4<f32>,
    rotation_0: vec4<f32>,
    rotation_1: vec4<f32>,
    rotation_2: vec4<f32>,
    base_relative: vec4<f32>,
    pivot_point_size: vec4<f32>,
    viewport: vec2<f32>,
    pick_slot: vec2<u32>,
    uniform_color: vec4<f32>,
    intensity_range: vec4<f32>,
    elevation: vec4<f32>,
    // Local position to the unit cube of the cloud's (rows 0-2), the
    // scene's (rows 3-5) and the section's (rows 6-8) clip boxes.
    clip_rows: array<vec4<f32>, 9>,
    flags: vec4<u32>,
    // World to view rotation rows; view_rows[0].w is 1 for orthographic.
    view_rows: array<vec4<f32>, 3>,
    // See-through stills: view-space toward-sun direction and lighting mix,
    // sun colour, sky colour.
    light: array<vec4<f32>, 3>,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

// One 0xVVBBGGRR entry per class index (LAS codes 0-255, deletion classes
// from 256); a zero top byte hides the class.
@group(0) @binding(1)
var<storage, read> palette: array<u32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) circle: vec2<f32>,
    @location(1) encoded_color: vec3<f32>,
    @location(2) local_position: vec3<f32>,
    @location(3) @interpolate(flat) record_index: u32,
    @location(4) @interpolate(flat) hidden: u32,
    // View space, facing the camera.
    @location(5) @interpolate(flat) normal: vec3<f32>,
};

fn srgb_channel_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        return value / 12.92;
    }
    return pow((value + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_channel_to_linear(value.x),
        srgb_channel_to_linear(value.y),
        srgb_channel_to_linear(value.z),
    );
}

fn elevation_gradient(value: f32) -> vec3<f32> {
    let t = clamp(value, 0.0, 1.0);
    return vec3<f32>(t, t * t, 1.0 - t);
}

// `SCALAR_RAMP` and `SCALAR_NONE` in types.rs, gamma-encoded sRGB.
const SCALAR_RAMP_0 = vec3<f32>(44.0, 123.0, 182.0) / 255.0;
const SCALAR_RAMP_1 = vec3<f32>(171.0, 217.0, 233.0) / 255.0;
const SCALAR_RAMP_2 = vec3<f32>(255.0, 255.0, 191.0) / 255.0;
const SCALAR_RAMP_3 = vec3<f32>(253.0, 174.0, 97.0) / 255.0;
const SCALAR_RAMP_4 = vec3<f32>(215.0, 25.0, 28.0) / 255.0;
const SCALAR_NONE = vec3<f32>(138.0, 147.0, 158.0) / 255.0;

// Diverging ramp over -limit to limit. NaN, infinities and limit <= 0 have
// no colour on the ramp. Segments are mixed one by one: naga's SPIR-V output
// handles dynamic indexing of a const array poorly.
fn scalar_ramp(value: f32, limit: f32) -> vec3<f32> {
    if (bitcast<u32>(value) & 0x7f800000u) == 0x7f800000u || limit <= 0.0 {
        return SCALAR_NONE;
    }
    let s = (clamp(value / limit, -1.0, 1.0) + 1.0) * 2.0;
    if s < 1.0 {
        return mix(SCALAR_RAMP_0, SCALAR_RAMP_1, s);
    }
    if s < 2.0 {
        return mix(SCALAR_RAMP_1, SCALAR_RAMP_2, s - 1.0);
    }
    if s < 3.0 {
        return mix(SCALAR_RAMP_2, SCALAR_RAMP_3, s - 2.0);
    }
    return mix(SCALAR_RAMP_3, SCALAR_RAMP_4, s - 3.0);
}

// Inverse of `pack_normal` in gpu.rs; `packed` is not 0.
fn unpack_normal(packed: u32) -> vec3<f32> {
    let e = (vec2<f32>(f32(packed & 0xffffu), f32(packed >> 16u)) - 1.0) / 65534.0 * 2.0 - 1.0;
    var v = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    let t = max(-v.z, 0.0);
    v.x -= select(-t, t, v.x >= 0.0);
    v.y -= select(-t, t, v.y >= 0.0);
    return normalize(v);
}

fn view_rotate(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(uniforms.view_rows[0].xyz, v),
        dot(uniforms.view_rows[1].xyz, v),
        dot(uniforms.view_rows[2].xyz, v),
    );
}

@vertex
fn vertex_main(
    @builtin(vertex_index) vertex_index: u32,
    @location(0) local_position: vec3<f32>,
    @location(1) record_index: u32,
    @location(2) rgb_intensity: vec4<f32>,
    @location(3) class_index: u32,
    @location(4) packed_normal: u32,
) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vertex_index];
    let local_from_pivot = local_position - uniforms.pivot_point_size.xyz;
    let rotated = vec3<f32>(
        dot(uniforms.rotation_0.xyz, local_from_pivot),
        dot(uniforms.rotation_1.xyz, local_from_pivot),
        dot(uniforms.rotation_2.xyz, local_from_pivot),
    );
    let center_relative = uniforms.base_relative.xyz + rotated;
    let center_clip = uniforms.view_projection * vec4<f32>(center_relative, 1.0);
    let pixel_ndc = vec2<f32>(2.0 / uniforms.viewport.x, 2.0 / uniforms.viewport.y);

    var encoded_color = uniforms.uniform_color.xyz;
    if uniforms.flags.x == 0u && uniforms.flags.y != 0u {
        encoded_color = rgb_intensity.xyz;
    } else if uniforms.flags.x == 1u && uniforms.flags.z != 0u {
        let span = uniforms.intensity_range.y - uniforms.intensity_range.x;
        var intensity = 0.5;
        if span > 0.0 {
            intensity = clamp((rgb_intensity.w - uniforms.intensity_range.x) / span, 0.0, 1.0);
        }
        encoded_color = vec3<f32>(intensity);
    } else if uniforms.flags.x == 2u {
        let span = uniforms.elevation.y;
        var elevation = 0.5;
        if span > 0.0 {
            elevation = clamp((center_relative.z - uniforms.elevation.x) / span, 0.0, 1.0);
        }
        encoded_color = elevation_gradient(elevation);
    } else if uniforms.flags.x == 5u {
        // The intensity slot holds the scalar overlay's value.
        encoded_color = scalar_ramp(rgb_intensity.w, uniforms.intensity_range.z);
    }
    let class_style = palette[class_index];
    if uniforms.flags.x == 4u || (class_style >> 24u) == 2u {
        encoded_color = vec3<f32>(
            f32(class_style & 0xffu),
            f32((class_style >> 8u) & 0xffu),
            f32((class_style >> 16u) & 0xffu),
        ) / 255.0;
    }

    var output: VertexOutput;
    // Adaptive size: a splat covers its node's point spacing on screen, so
    // coarse nodes draw large and shrink as finer levels load. The user size
    // is the minimum. The view-projection y row length is the projection's
    // y scale (the view is a rotation), and stays consistent in the pick pass.
    var size_px = uniforms.pivot_point_size.w;
    let spacing = uniforms.base_relative.w;
    if spacing > 0.0 {
        let vp = uniforms.view_projection;
        let y_scale = length(vec3<f32>(vp[0].y, vp[1].y, vp[2].y));
        let pixels_per_unit = y_scale * uniforms.viewport.y * 0.5 / max(center_clip.w, 1e-6);
        size_px = clamp(spacing * pixels_per_unit, size_px, 64.0);
    }
    let clip_offset = corner * (size_px * 0.5) * pixel_ndc * center_clip.w;
    output.position = vec4<f32>(center_clip.xy + clip_offset, center_clip.zw);
    output.circle = corner;
    output.encoded_color = encoded_color;
    output.local_position = local_position;
    output.record_index = record_index;
    output.hidden = u32((class_style >> 24u) == 0u);
    // Two-sided: a normal is flipped towards the camera; none faces it.
    var to_camera = vec3<f32>(0.0, 0.0, 1.0);
    if uniforms.view_rows[0].w == 0.0 {
        to_camera = normalize(-view_rotate(center_relative));
    }
    var normal = to_camera;
    if packed_normal != 0u {
        let n = unpack_normal(packed_normal);
        normal = normalize(view_rotate(vec3<f32>(
            dot(uniforms.rotation_0.xyz, n),
            dot(uniforms.rotation_1.xyz, n),
            dot(uniforms.rotation_2.xyz, n),
        )));
        if dot(normal, to_camera) < 0.0 {
            normal = -normal;
        }
    }
    output.normal = normal;
    return output;
}

// Shared by the color and pick passes so both keep exactly the same pixels.
// Returns the brightness: 1.0, or 0.25 for a point outside the section slab
// when flags.w bit 6 dims instead of hiding it. The colour pass scales the
// display (gamma-encoded) colour, so dimmed context looks a quarter as bright.
fn clip_shade(input: VertexOutput) -> f32 {
    if input.hidden != 0u || dot(input.circle, input.circle) > 1.0 {
        discard;
    }
    let p = vec4<f32>(input.local_position, 1.0);
    var shade = 1.0;
    for (var slot = 0u; slot < 3u; slot++) {
        let mode = (uniforms.flags.w >> (2u * slot)) & 3u;
        let unit = vec3<f32>(
            dot(uniforms.clip_rows[slot * 3u], p),
            dot(uniforms.clip_rows[slot * 3u + 1u], p),
            dot(uniforms.clip_rows[slot * 3u + 2u], p),
        );
        let inside = all(abs(unit) <= vec3<f32>(1.0));
        if (mode == 1u && !inside) || (mode == 2u && inside) {
            if slot == 2u && (uniforms.flags.w & 64u) != 0u {
                shade = 0.25;
            } else {
                discard;
            }
        }
    }
    return shade;
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let shade = clip_shade(input);
    return vec4<f32>(srgb_to_linear(shade * clamp(input.encoded_color, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}

struct PickOutput {
    @location(0) id: vec2<u32>,
    @location(1) depth: f32,
};

@fragment
fn fragment_pick(input: VertexOutput) -> PickOutput {
    if clip_shade(input) < 1.0 {
        discard;
    }
    var output: PickOutput;
    output.id = vec2<u32>(uniforms.pick_slot.x, input.record_index);
    output.depth = input.position.z;
    return output;
}
