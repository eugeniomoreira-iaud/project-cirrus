// Still-image passes, appended to points.wgsl as one module. The shade and
// finish passes use bindings 2-7 of group 0, so they never collide with the
// point uniforms and palette at bindings 0 and 1.

struct GBuffer {
    @location(0) colour: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) depth: f32,
};

@fragment
fn fragment_gbuffer(input: VertexOutput) -> GBuffer {
    discard_masked(input);
    var output: GBuffer;
    output.colour = vec4<f32>(srgb_to_linear(clamp(input.encoded_color, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
    // Camera-facing until point normals arrive; stored as n * 0.5 + 0.5.
    output.normal = vec4<f32>(0.5, 0.5, 1.0, 0.0);
    // 0..1 depth; the shade pass turns it into a view distance.
    output.depth = input.position.z;
    return output;
}

struct Quality {
    // rgb: linear background; w: weight of this sample, 1 / (accumulated + 1).
    background: vec4<f32>,
    // rgb: fog colour; w: fog amount.
    fog: vec4<f32>,
    // EDL strength, EDL radius, near, far.
    edl: vec4<f32>,
    // 2^exposure, contrast, saturation, filmic (0 or 1).
    image: vec4<f32>,
    // x: orthographic (0 or 1); y: transparent (0 or 1).
    flags: vec4<f32>,
};

@group(0) @binding(2)
var<uniform> quality: Quality;
@group(0) @binding(3)
var g_colour: texture_2d<f32>;
@group(0) @binding(4)
var g_normal: texture_2d<f32>;
@group(0) @binding(5)
var g_depth: texture_2d<f32>;
@group(0) @binding(6)
var previous_mean: texture_2d<f32>;
@group(0) @binding(7)
var mean: texture_2d<f32>;

@vertex
fn vertex_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

// View distance for 0..1 depth.
fn view_depth(depth: f32) -> f32 {
    let near = quality.edl.z;
    let far = quality.edl.w;
    if quality.flags.x != 0.0 {
        return near + depth * (far - near);
    }
    return near * far / (far - depth * (far - near));
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fragment_shade(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let depth = textureLoad(g_depth, pixel, 0).r;
    var shaded = vec4<f32>(quality.background.rgb, 0.0);
    if depth < 1.0 {
        let colour = textureLoad(g_colour, pixel, 0).rgb;
        let normal = textureLoad(g_normal, pixel, 0).xyz * 2.0 - 1.0;
        // Lighting comes later; the flat look keeps the point colour.
        let lit = colour * max(normal.z, 0.0);
        var c = mix(colour, lit, 0.0);
        let view_distance = view_depth(depth);
        if quality.edl.x > 0.0 {
            // edl.wgsl's response; background neighbours outline the points.
            let last = vec2<i32>(textureDimensions(g_depth)) - 1;
            let center = log2(view_distance);
            var sum = 0.0;
            for (var i = 0; i < 8; i++) {
                let angle = f32(i) * 0.7853982;
                let offset = vec2<i32>(round(vec2<f32>(cos(angle), sin(angle)) * quality.edl.y));
                let neighbour = textureLoad(g_depth, clamp(pixel + offset, vec2<i32>(0), last), 0).r;
                if neighbour >= 1.0 {
                    sum += 100.0;
                } else {
                    sum += max(0.0, center - log2(view_depth(neighbour)));
                }
            }
            c *= exp(-quality.edl.x * 300.0 * sum / 8.0);
        }
        let t = clamp((view_distance - quality.edl.z) / (quality.edl.w - quality.edl.z), 0.0, 1.0);
        c = mix(c, quality.fog.rgb, quality.fog.w * t);
        c *= quality.image.x;
        c = max(0.18 + (c - 0.18) * quality.image.y, vec3<f32>(0.0));
        let luminance = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
        c = max(luminance + (c - luminance) * quality.image.z, vec3<f32>(0.0));
        if quality.image.w != 0.0 {
            c = aces(c);
        }
        shaded = vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    let weight = quality.background.w;
    if weight >= 1.0 {
        return shaded;
    }
    let previous = textureLoad(previous_mean, pixel, 0);
    return previous + (shaded - previous) * weight;
}

@fragment
fn fragment_finish(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let m = textureLoad(mean, vec2<i32>(position.xy), 0);
    if quality.flags.y == 0.0 {
        return vec4<f32>(m.rgb, 1.0);
    }
    if m.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    // Background pixels added (background, 0); take them back out.
    let points = m.rgb - quality.background.rgb * (1.0 - m.a);
    return vec4<f32>(max(points / max(m.a, 1e-6), vec3<f32>(0.0)), m.a);
}
