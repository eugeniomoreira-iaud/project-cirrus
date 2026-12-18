// Eye-dome lighting (Potree): darkens pixels that sit behind their neighbours
// and outlines point silhouettes against the background.

struct EdlUniforms {
    strength: f32,
    radius: f32,
    near_over_far: f32,
    orthographic: f32,
};

@group(0) @binding(0)
var color_texture: texture_2d<f32>;
@group(0) @binding(1)
var depth_texture: texture_depth_2d;
@group(0) @binding(2)
var<uniform> edl: EdlUniforms;

@vertex
fn vertex_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

// View distance over the near (perspective) or far (orthographic) plane for
// 0..1 depth. EDL only uses log2 differences, so the plane scale cancels.
fn linear_depth(depth: f32) -> f32 {
    if edl.orthographic != 0.0 {
        return edl.near_over_far + depth * (1.0 - edl.near_over_far);
    }
    return 1.0 / (1.0 - depth * (1.0 - edl.near_over_far));
}

@fragment
fn fragment_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let color = textureLoad(color_texture, pixel, 0);
    let depth = textureLoad(depth_texture, pixel, 0);
    let last = vec2<i32>(textureDimensions(depth_texture)) - 1;
    let center = log2(linear_depth(depth));
    var sum = 0.0;
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * 0.7853982;
        let offset = vec2<i32>(round(vec2<f32>(cos(angle), sin(angle)) * edl.radius));
        let neighbour = textureLoad(depth_texture, clamp(pixel + offset, vec2<i32>(0), last), 0);
        if depth >= 1.0 {
            // Background next to a point: Potree's silhouette outline.
            sum += select(0.0, 100.0, neighbour < 1.0);
        } else {
            sum += max(0.0, center - log2(linear_depth(neighbour)));
        }
    }
    // Potree averages the 8 responses before applying exp(-strength * 300 * x).
    let shade = exp(-edl.strength * 300.0 * sum / 8.0);
    return vec4<f32>(color.rgb * shade, color.a);
}
