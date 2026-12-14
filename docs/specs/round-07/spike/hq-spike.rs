// Throwaway spike: high-quality offscreen point render.
// prep: hq prep <octree> <cache>      (loads all points, PCA normals, writes cache)
// render: hq render <octree> <cache> key=value ...
use std::{collections::HashMap, io::Write, num::NonZero, path::Path, time::Instant};

use cirrus_core::{Descend, Octree};
use glam::{DMat4, DVec3, Mat4};
use kiddo::{immutable::float::kdtree::ImmutableKdTree, SquaredEuclidean};
use rayon::prelude::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "prep" => prep(&a[2], &a[3]),
        _ => render(&a[2], &a[3], &a[4..]),
    }
}

fn prep(octree: &str, cache: &str) {
    let t = Instant::now();
    let oct = Octree::open(Path::new(octree)).unwrap();
    let mut ids = Vec::new();
    oct.traverse(|n| {
        if n.num_points > 0 {
            ids.push(n.id);
        }
        Descend::Yes
    });
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut rgb: Vec<[u16; 3]> = Vec::new();
    for id in ids {
        let d = oct.read_node(id).unwrap();
        let c = d.rgb.clone().unwrap_or_else(|| vec![[65535; 3]; d.len()]);
        pos.extend_from_slice(&d.positions);
        rgb.extend_from_slice(&c);
    }
    let wide = rgb.iter().any(|c| c.iter().any(|&v| v > 255));
    println!("loaded {} points in {:.1}s (16-bit rgb: {wide})", pos.len(), t.elapsed().as_secs_f64());
    let t = Instant::now();
    let tree: ImmutableKdTree<f32, u32, 3, 32> = ImmutableKdTree::new_from_slice(&pos);
    println!("kd-tree {:.1}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let k = NonZero::new(16).unwrap();
    let nrm: Vec<u32> = pos
        .par_iter()
        .map(|p| {
            let nn = tree.nearest_n::<SquaredEuclidean>(p, k);
            let mut m = [0f64; 3];
            for n in &nn {
                let q = pos[n.item as usize];
                for i in 0..3 {
                    m[i] += q[i] as f64;
                }
            }
            let c = nn.len() as f64;
            let m = [m[0] / c, m[1] / c, m[2] / c];
            let mut cv = [[0f64; 3]; 3];
            for n in &nn {
                let q = pos[n.item as usize];
                let d = [q[0] as f64 - m[0], q[1] as f64 - m[1], q[2] as f64 - m[2]];
                for i in 0..3 {
                    for j in 0..3 {
                        cv[i][j] += d[i] * d[j];
                    }
                }
            }
            let n = smallest_eigvec(cv);
            pack_snorm(n)
        })
        .collect();
    println!("normals {:.1}s", t.elapsed().as_secs_f64());
    let pts: Vec<[u32; 4]> = pos
        .iter()
        .zip(&rgb)
        .map(|(p, c)| {
            let s = |v: u16| if wide { (v >> 8) as u32 } else { (v as u32).min(255) };
            [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), s(c[0]) | s(c[1]) << 8 | s(c[2]) << 16 | 255 << 24]
        })
        .collect();
    let mut f = std::io::BufWriter::new(std::fs::File::create(cache).unwrap());
    f.write_all(&(pts.len() as u64).to_le_bytes()).unwrap();
    f.write_all(bytemuck::cast_slice(&pts)).unwrap();
    f.write_all(bytemuck::cast_slice(&nrm)).unwrap();
}

fn pack_snorm(n: [f64; 3]) -> u32 {
    let q = |v: f64| ((v.clamp(-1.0, 1.0) * 127.0).round() as i32 as u32) & 0xff;
    q(n[0]) | q(n[1]) << 8 | q(n[2]) << 16
}

fn smallest_eigvec(a: [[f64; 3]; 3]) -> [f64; 3] {
    let p1 = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
    let q = (a[0][0] + a[1][1] + a[2][2]) / 3.0;
    let p2 = (a[0][0] - q).powi(2) + (a[1][1] - q).powi(2) + (a[2][2] - q).powi(2) + 2.0 * p1;
    let p = (p2 / 6.0).sqrt();
    if p < 1e-18 {
        return [0.0, 0.0, 1.0];
    }
    let mut b = a;
    for i in 0..3 {
        b[i][i] -= q;
        for j in 0..3 {
            b[i][j] /= p;
        }
    }
    let det = b[0][0] * (b[1][1] * b[2][2] - b[1][2] * b[2][1]) - b[0][1] * (b[1][0] * b[2][2] - b[1][2] * b[2][0])
        + b[0][2] * (b[1][0] * b[2][1] - b[1][1] * b[2][0]);
    let phi = (det / 2.0).clamp(-1.0, 1.0).acos() / 3.0;
    let l = q + 2.0 * p * (phi + 2.0 * std::f64::consts::PI / 3.0).cos();
    let r: Vec<DVec3> = (0..3)
        .map(|i| DVec3::new(a[i][0] - if i == 0 { l } else { 0.0 }, a[i][1] - if i == 1 { l } else { 0.0 }, a[i][2] - if i == 2 { l } else { 0.0 }))
        .collect();
    let c = [r[0].cross(r[1]), r[0].cross(r[2]), r[1].cross(r[2])];
    let best = c.iter().max_by(|x, y| x.length_squared().total_cmp(&y.length_squared())).unwrap();
    if best.length_squared() < 1e-30 {
        return [0.0, 0.0, 1.0];
    }
    let n = best.normalize();
    [n.x, n.y, n.z]
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct U {
    vp: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    inv_view: [[f32; 4]; 4],
    sun_vp: [[f32; 4]; 4],
    p: [[f32; 4]; 7],
}

const SHADER: &str = r#"
struct U { vp: mat4x4f, view: mat4x4f, inv_view: mat4x4f, sun_vp: mat4x4f, p0: vec4f, p1: vec4f, p2: vec4f, p3: vec4f, p4: vec4f, p5: vec4f, p6: vec4f };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> pts: array<vec4<u32>>;
@group(0) @binding(2) var<storage, read> nrm: array<u32>;

fn corner(v: u32) -> vec2f {
  var c = array<vec2f, 6>(vec2f(-1.,-1.), vec2f(1.,-1.), vec2f(1.,1.), vec2f(-1.,-1.), vec2f(1.,1.), vec2f(-1.,1.));
  return c[v];
}
fn wpos(i: u32) -> vec3f { let p = pts[i]; return vec3f(bitcast<f32>(p.x), bitcast<f32>(p.y), bitcast<f32>(p.z)); }
fn srgb_lin(c: vec3f) -> vec3f { return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045)); }

struct GOut { @builtin(position) pos: vec4f, @location(0) col: vec3f, @location(1) n: vec3f, @location(2) d: f32, @location(3) c: vec2f };

@vertex fn vs_g(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> GOut {
  let wp = wpos(i); let c = corner(v);
  var clip = u.vp * vec4f(wp, 1.0);
  clip = vec4f(clip.xy + c * u.p0.z / u.p0.xy * clip.w, clip.zw);
  var o: GOut; o.pos = clip; o.c = c;
  o.col = srgb_lin(unpack4x8unorm(pts[i].w).rgb);
  let vp = (u.view * vec4f(wp, 1.0)).xyz;
  var n = (u.view * vec4f(unpack4x8snorm(nrm[i]).xyz, 0.0)).xyz;
  if (dot(n, n) < 0.01) { n = vec3f(0., 0., 1.); }
  o.n = select(n, -n, dot(n, -vp) < 0.0);
  o.d = -vp.z;
  return o;
}
struct GTargets { @location(0) col: vec4f, @location(1) n: vec4f, @location(2) d: f32 };
@fragment fn fs_g(i: GOut) -> GTargets {
  if (dot(i.c, i.c) > 1.0) { discard; }
  var o: GTargets; o.col = vec4f(i.col, 1.0); o.n = vec4f(normalize(i.n), 0.0); o.d = i.d; return o;
}

@vertex fn vs_shadow(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> @builtin(position) vec4f {
  _ = nrm[0];
  var clip = u.sun_vp * vec4f(wpos(i), 1.0);
  return vec4f(clip.xy + corner(v) * u.p5.z / u.p5.w * clip.w, clip.zw);
}

struct SOut { @builtin(position) pos: vec4f, @location(0) col: vec3f, @location(1) c: vec2f };
@vertex fn vs_st(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SOut {
  let wp = wpos(i); let c = corner(v);
  var clip = u.vp * vec4f(wp, 1.0);
  clip = vec4f(clip.xy + c * u.p0.z / u.p0.xy * clip.w, clip.zw);
  var col = srgb_lin(unpack4x8unorm(pts[i].w).rgb);
  let cam = u.inv_view[3].xyz;
  var n = unpack4x8snorm(nrm[i]).xyz;
  if (dot(n, n) < 0.01) { n = vec3f(0., 0., 1.); }
  n = normalize(n);
  n = select(n, -n, dot(n, cam - wp) < 0.0);
  if (u.p6.z > 0.5) { col = col * (u.p3.x + u.p2.w * max(dot(n, u.p2.xyz), 0.0)); }
  let d = length(cam - wp);
  col = col * exp(-u.p5.y * d);
  var o: SOut; o.pos = clip; o.col = col; o.c = c; return o;
}
@fragment fn fs_st(i: SOut) -> @location(0) vec4f {
  if (dot(i.c, i.c) > 1.0) { discard; }
  let a = u.p5.x; return vec4f(i.col * a, a);
}
"#;

const FULL: &str = r#"
struct U { vp: mat4x4f, view: mat4x4f, inv_view: mat4x4f, sun_vp: mat4x4f, p0: vec4f, p1: vec4f, p2: vec4f, p3: vec4f, p4: vec4f, p5: vec4f, p6: vec4f };
@group(0) @binding(0) var<uniform> u: U;
@vertex fn vs_full(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
  let p = vec2f(f32((v << 1u) & 2u), f32(v & 2u)); return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const SHADE: &str = r#"
@group(0) @binding(1) var t_col: texture_2d<f32>;
@group(0) @binding(2) var t_nrm: texture_2d<f32>;
@group(0) @binding(3) var t_dep: texture_2d<f32>;
@group(0) @binding(4) var t_sh: texture_depth_2d;

fn vpos(f: vec2f, d: f32) -> vec3f {
  let ndc = vec2f(f.x / u.p0.x * 2.0 - 1.0, 1.0 - f.y / u.p0.y * 2.0);
  return vec3f(ndc.x * u.p1.x * u.p1.y * d, ndc.y * u.p1.x * d, -d);
}
fn hash(p: vec2u, s: u32) -> f32 {
  var h = p.x * 1973u + p.y * 9277u + s * 26699u; h = (h ^ (h >> 13u)) * 1274126177u; h = h ^ (h >> 16u);
  return f32(h & 0xffffu) / 65536.0;
}
fn dep(q: vec2i) -> f32 {
  let c = clamp(q, vec2i(0), vec2i(u.p0.xy) - 1); return textureLoad(t_dep, c, 0).r;
}
@fragment fn fs_shade(@builtin(position) fc: vec4f) -> @location(0) vec4f {
  let px = vec2i(fc.xy); let w = u.p4.w;
  let d = textureLoad(t_dep, px, 0).r;
  if (d <= 0.0) { return vec4f(u.p4.rgb * w, w); }
  let alb = textureLoad(t_col, px, 0).rgb;
  let n = normalize(textureLoad(t_nrm, px, 0).xyz);
  let P = vpos(fc.xy, d);
  // SSAO
  var ao = 1.0;
  if (u.p1.w > 0.0) {
    let R = u.p1.z; let rpx = R * u.p0.w / d;
    if (rpx > 1.0) {
      var occ = 0.0; let rot = hash(vec2u(px), u32(u.p3.w)) * 6.2831853;
      for (var k = 0; k < 16; k++) {
        let t = (f32(k) + 0.5) / 16.0; let ang = rot + f32(k) * 2.3999632;
        let q = px + vec2i(round(vec2f(cos(ang), sin(ang)) * sqrt(t) * rpx));
        let dq = dep(q); if (dq <= 0.0) { continue; }
        let v = vpos(vec2f(q) + 0.5, dq) - P; let l = length(v);
        if (l < 1e-5) { continue; }
        occ += max(0.0, dot(v / l, n) - 0.15) * (1.0 - smoothstep(0.5 * R, R, l));
      }
      ao = clamp(1.0 - u.p1.w * occ / 16.0 * 2.0, 0.0, 1.0);
    }
  }
  // shadow
  var sh = 1.0;
  if (u.p3.y > 0.5) {
    let nw = (u.inv_view * vec4f(n, 0.0)).xyz;
    let W = (u.inv_view * vec4f(P, 1.0)).xyz + nw * u.p6.w;
    let s = u.sun_vp * vec4f(W, 1.0);
    let uv = vec2f(s.x * 0.5 + 0.5, 0.5 - s.y * 0.5);
    if (all(uv > vec2f(0.0)) && all(uv < vec2f(1.0))) {
      let sd = textureLoad(t_sh, vec2i(uv * u.p5.w), 0);
      sh = select(0.0, 1.0, s.z - 0.0002 <= sd);
    }
  }
  // EDL
  var edl = 1.0;
  if (u.p3.z > 0.0) {
    let ld = log2(d); var s = 0.0; let r = u.p6.y;
    for (var k = 0; k < 8; k++) {
      let a = f32(k) * 0.7853982;
      let dq = dep(px + vec2i(round(vec2f(cos(a), sin(a)) * r)));
      if (dq > 0.0) { s += max(0.0, log2(dq) - ld); } else { s += 100.0; }
    }
    edl = exp(-s / 8.0 * 300.0 * u.p3.z * 0.01);
  }
  // ink lines: depth jumps (front side of a step) and silhouettes against background
  var ink = 0.0;
  if (u.p0.w < 0.0 || u.p3.z < 0.0) {
    let ld = log2(d); var bgc = 0.0; var jump = 0.0; let r = u.p6.y;
    for (var k = 0; k < 8; k++) {
      let a = f32(k) * 0.7853982;
      let q = px + vec2i(round(vec2f(cos(a), sin(a)) * r));
      let dq = dep(q);
      if (dq <= 0.0) { bgc += 1.0; } else { jump = max(jump, log2(dq) - ld); }
    }
    ink = max(smoothstep(0.03, 0.08, jump), smoothstep(3.5, 5.5, bgc));
    edl = 1.0;
  }
  var c: vec3f;
  if (u.p6.z > 0.5) {
    let L = normalize((u.view * vec4f(u.p2.xyz, 0.0)).xyz);
    c = alb * (u.p3.x * ao + u.p2.w * max(dot(n, L), 0.0) * sh * mix(1.0, ao, 0.5)) * edl;
  } else {
    c = alb * ao * edl;
  }
  c = mix(u.p4.rgb, c, exp(-u.p5.y * d));
  c = mix(c, vec3f(0.02), ink * -u.p3.z);
  return vec4f(c * w, w);
}
"#;

const RESOLVE: &str = r#"
@group(0) @binding(1) var t_st: texture_2d<f32>;
@fragment fn fs_resolve(@builtin(position) fc: vec4f) -> @location(0) vec4f {
  let s = textureLoad(t_st, vec2i(fc.xy), 0); let w = u.p4.w;
  let tr = exp(-s.a * u.p6.x);
  var c = u.p4.rgb * tr;
  if (s.a > 0.0) { c += s.rgb / s.a * (1.0 - tr); }
  return vec4f(c * w, w);
}
"#;

const TONE: &str = r#"
@group(0) @binding(1) var t_acc: texture_2d<f32>;
fn aces(x: vec3f) -> vec3f { return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0)); }
@fragment fn fs_tone(@builtin(position) fc: vec4f) -> @location(0) vec4f {
  var c = textureLoad(t_acc, vec2i(fc.xy), 0).rgb * u.p5.x;
  if (u.p5.y > 0.5) { c = aces(c); }
  return vec4f(clamp(c, vec3f(0.0), vec3f(1.0)), 1.0);
}
"#;

fn m4(m: DMat4) -> [[f32; 4]; 4] {
    m.as_mat4().to_cols_array_2d()
}

fn halton(mut i: u32, b: u32) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= b as f64;
        r += f * (i % b) as f64;
        i /= b;
    }
    r
}

fn render(octree: &str, cache: &str, args: &[String]) {
    let mut o: HashMap<String, String> = [
        ("out", "out.png"), ("w", "3840"), ("h", "2160"), ("spp", "32"), ("px", "1.0"), ("mode", "solid"),
        ("light", "1"), ("ssao", "1.0"), ("ssao_r", "0.4"), ("shadow", "1"), ("sun_az", "200"), ("sun_el", "35"),
        ("sun_soft", "0.5"), ("ambient", "0.35"), ("sun_i", "1.6"), ("edl", "0"), ("edl_r", "1.4"), ("dof", "0"),
        ("focus", "0"), ("opacity", "0.08"), ("absorb", "1.0"), ("fog", "0"), ("exposure", "1.0"), ("tm", "1"),
        ("bg", "0.006,0.006,0.008"), ("shadow_px", "2.5"), ("shadow_ext", "60"), ("shadow_off", "0.03"),
        ("zoom", "0.16"), ("yaw", "-60"), ("pitch", "20"), ("tx", "-0.02"), ("ty", "0.02"), ("tz", "0.0"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    for a in args {
        let (k, v) = a.split_once('=').unwrap();
        assert!(o.contains_key(k), "unknown key {k}");
        o.insert(k.into(), v.into());
    }
    let f = |k: &str| o[k].parse::<f64>().unwrap();
    let (w, h, spp) = (f("w") as u32, f("h") as u32, f("spp") as u32);
    let solid = o["mode"] == "solid";
    let bg: Vec<f32> = o["bg"].split(',').map(|v| v.parse().unwrap()).collect();

    // camera (same as cirrus Camera::fit + tweaks), coordinates relative to the target
    let oct = Octree::open(Path::new(octree)).unwrap();
    let md = oct.metadata();
    let (bmin, bmax) = (DVec3::from(md.bounding_box.min), DVec3::from(md.bounding_box.max));
    let mut cam = cirrus_render::Camera::fit(cirrus_core::Aabb::new(bmin.into(), bmax.into()), w as f64 / h as f64);
    cam.distance *= f("zoom");
    cam.yaw = f("yaw").to_radians();
    cam.pitch = f("pitch").to_radians();
    cam.target += DVec3::new(f("tx"), f("ty"), f("tz")) * (bmax - bmin);
    let shift = DVec3::from(md.offset) - cam.target;
    let (sy, cy) = cam.yaw.sin_cos();
    let (sp, cp) = cam.pitch.sin_cos();
    let fwd = DVec3::new(-cp * cy, -cp * sy, -sp);
    let right = DVec3::new(-sy, cy, 0.0);
    let up = right.cross(fwd);
    let eye = -fwd * cam.distance;
    let focus = if f("focus") > 0.0 { f("focus") } else { cam.distance };
    let (near, far) = (cam.distance * 0.01, cam.distance * 100.0);
    let proj = DMat4::perspective_rh(cam.vertical_fov, w as f64 / h as f64, near, far);
    let tan_half = (cam.vertical_fov * 0.5).tan();
    let focal_px = h as f64 / (2.0 * tan_half);

    // load cache
    let t = Instant::now();
    let bytes = std::fs::read(cache).unwrap();
    let n = u64::from_le_bytes(bytes[0..8].try_into().unwrap()) as usize;
    let mut pts: Vec<[u32; 4]> = bytemuck::pod_collect_to_vec(&bytes[8..8 + n * 16]);
    let nrm: Vec<u32> = bytemuck::pod_collect_to_vec(&bytes[8 + n * 16..8 + n * 20]);
    drop(bytes);
    pts.par_iter_mut().for_each(|p| {
        for i in 0..3 {
            p[i] = ((f32::from_bits(p[i]) as f64 + shift[i]) as f32).to_bits();
        }
    });
    println!("cache {n} pts {:.1}s", t.elapsed().as_secs_f64());

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: None,
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .unwrap();
    use wgpu::util::DeviceExt;
    let pbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&pts), usage: wgpu::BufferUsages::STORAGE });
    let nbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&nrm), usage: wgpu::BufferUsages::STORAGE });
    drop(pts);
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: std::mem::size_of::<U>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });

    let tex = |fmt: wgpu::TextureFormat, w: u32, h: u32, extra: wgpu::TextureUsages| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | extra,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    use wgpu::TextureFormat as F;
    let none = wgpu::TextureUsages::empty();
    let g_col = tex(F::Rgba16Float, w, h, none);
    let g_nrm = tex(F::Rgba16Float, w, h, none);
    let g_dep = tex(F::R32Float, w, h, none);
    let depth = tex(F::Depth32Float, w, h, none);
    let ssz = 8192u32;
    let shadow = tex(F::Depth32Float, ssz, ssz, none);
    let st = tex(F::Rgba16Float, w, h, none);
    let acc = tex(F::Rgba16Float, w, h, none);
    let out_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: F::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&Default::default());

    let module = |src: String| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
    let pts_mod = module(SHADER.into());
    let shade_mod = module(format!("{FULL}{SHADE}"));
    let res_mod = module(format!("{FULL}{RESOLVE}"));
    let tone_mod = module(format!("{FULL}{TONE}"));
    let add = Some(wgpu::BlendState {
        color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    });
    let tgt = |fmt, blend| Some(wgpu::ColorTargetState { format: fmt, blend, write_mask: wgpu::ColorWrites::ALL });
    let pipe = |m: &wgpu::ShaderModule, vs: &str, fs: Option<&str>, targets: &[Option<wgpu::ColorTargetState>], depth: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: m, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: depth.then(|| wgpu::DepthStencilState {
                format: F::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: fs.map(|fs| wgpu::FragmentState { module: m, entry_point: Some(fs), compilation_options: Default::default(), targets }),
            multiview: None,
            cache: None,
        })
    };
    let p_g = pipe(&pts_mod, "vs_g", Some("fs_g"), &[tgt(F::Rgba16Float, None), tgt(F::Rgba16Float, None), tgt(F::R32Float, None)], true);
    let p_sh = pipe(&pts_mod, "vs_shadow", None, &[], true);
    let p_st = pipe(&pts_mod, "vs_st", Some("fs_st"), &[tgt(F::Rgba16Float, add)], false);
    let p_shade = pipe(&shade_mod, "vs_full", Some("fs_shade"), &[tgt(F::Rgba16Float, add)], false);
    let p_res = pipe(&res_mod, "vs_full", Some("fs_resolve"), &[tgt(F::Rgba16Float, add)], false);
    let p_tone = pipe(&tone_mod, "vs_full", Some("fs_tone"), &[tgt(F::Rgba8UnormSrgb, None)], false);

    let ub = wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() };
    let bg_of = |p: &wgpu::RenderPipeline, extra: Vec<wgpu::BindGroupEntry>| {
        let mut e = vec![ub.clone()];
        e.extend(extra);
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &e })
    };
    fn tv(b: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding: b, resource: wgpu::BindingResource::TextureView(v) } }
    let bufs = || vec![wgpu::BindGroupEntry { binding: 1, resource: pbuf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 2, resource: nbuf.as_entire_binding() }];
    let b_g = bg_of(&p_g, bufs());
    let b_sh = bg_of(&p_sh, bufs());
    let b_st = bg_of(&p_st, bufs());
    let b_shade = bg_of(&p_shade, vec![tv(1, &g_col), tv(2, &g_nrm), tv(3, &g_dep), tv(4, &shadow)]);
    let b_res = bg_of(&p_res, vec![tv(1, &st)]);
    let b_tone = bg_of(&p_tone, vec![tv(1, &acc)]);

    let att = |v: &wgpu::TextureView, clear: Option<wgpu::Color>| {
        Some(wgpu::RenderPassColorAttachment {
            view: unsafe { &*(v as *const wgpu::TextureView) },
            resolve_target: None,
            ops: wgpu::Operations { load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear), store: wgpu::StoreOp::Store },
            depth_slice: None,
        })
    };
    let datt = |v: &wgpu::TextureView| {
        Some(wgpu::RenderPassDepthStencilAttachment {
            view: unsafe { &*(v as *const wgpu::TextureView) },
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        })
    };
    let z = Some(wgpu::Color::TRANSPARENT);

    let sun_dir = {
        let (az, el) = (f("sun_az").to_radians(), f("sun_el").to_radians());
        DVec3::new(el.cos() * az.cos(), el.cos() * az.sin(), el.sin())
    };
    let t = Instant::now();
    for s in 0..spp {
        let (jx, jy) = (halton(s + 1, 2) - 0.5, halton(s + 1, 3) - 0.5);
        let jit = DMat4::from_translation(DVec3::new(jx * 2.0 / w as f64, -jy * 2.0 / h as f64, 0.0));
        // lens (depth of field)
        let (la, lr) = (halton(s + 1, 5) * std::f64::consts::TAU, halton(s + 1, 7).sqrt() * f("dof"));
        let lens = right * la.cos() * lr + up * la.sin() * lr;
        let view = DMat4::look_at_rh(eye + lens, eye + fwd * focus, up);
        // sun jitter (soft shadows)
        let (sa, sr) = (halton(s + 1, 11) * std::f64::consts::TAU, halton(s + 1, 13).sqrt() * f("sun_soft").to_radians().tan());
        let sside = sun_dir.cross(DVec3::Z).normalize_or(DVec3::X);
        let sup = sside.cross(sun_dir);
        let sd = (sun_dir + sside * sa.cos() * sr + sup * sa.sin() * sr).normalize();
        let ext = f("shadow_ext");
        let sun_vp = DMat4::orthographic_rh(-ext, ext, -ext, ext, 1.0, 1000.0) * DMat4::look_at_rh(sd * 500.0, DVec3::ZERO, if sd.z.abs() > 0.99 { DVec3::Y } else { DVec3::Z });
        let u = U {
            vp: m4(jit * proj * view),
            view: m4(view),
            inv_view: m4(view.inverse()),
            sun_vp: m4(sun_vp),
            p: [
                [w as f32, h as f32, f("px") as f32, focal_px as f32],
                [tan_half as f32, (w as f64 / h as f64) as f32, f("ssao_r") as f32, f("ssao") as f32],
                [sun_dir.x as f32, sun_dir.y as f32, sun_dir.z as f32, f("sun_i") as f32],
                [f("ambient") as f32, f("shadow") as f32, f("edl") as f32, s as f32],
                [bg[0], bg[1], bg[2], 1.0 / spp as f32],
                [f("opacity") as f32, f("fog") as f32, f("shadow_px") as f32, ssz as f32],
                [f("absorb") as f32, f("edl_r") as f32, f("light") as f32, f("shadow_off") as f32],
            ],
        };
        queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&u));
        let mut enc = device.create_command_encoder(&Default::default());
        let n32 = n as u32;
        if solid {
            if f("shadow") > 0.5 {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[], depth_stencil_attachment: datt(&shadow), timestamp_writes: None, occlusion_query_set: None });
                p.set_pipeline(&p_sh);
                p.set_bind_group(0, &b_sh, &[]);
                p.draw(0..6, 0..n32);
            }
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[att(&g_col, z), att(&g_nrm, z), att(&g_dep, z)], depth_stencil_attachment: datt(&depth), timestamp_writes: None, occlusion_query_set: None });
                p.set_pipeline(&p_g);
                p.set_bind_group(0, &b_g, &[]);
                p.draw(0..6, 0..n32);
            }
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[att(&acc, (s == 0).then_some(wgpu::Color::TRANSPARENT))], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None });
            p.set_pipeline(&p_shade);
            p.set_bind_group(0, &b_shade, &[]);
            p.draw(0..3, 0..1);
        } else {
            {
                let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[att(&st, z)], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None });
                p.set_pipeline(&p_st);
                p.set_bind_group(0, &b_st, &[]);
                p.draw(0..6, 0..n32);
            }
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[att(&acc, (s == 0).then_some(wgpu::Color::TRANSPARENT))], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None });
            p.set_pipeline(&p_res);
            p.set_bind_group(0, &b_res, &[]);
            p.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    }
    let render_s = t.elapsed().as_secs_f64();
    // tone map (uniform p5.x = exposure, p5.y = tm)
    let mut u = U { vp: [[0.0; 4]; 4], view: [[0.0; 4]; 4], inv_view: [[0.0; 4]; 4], sun_vp: [[0.0; 4]; 4], p: [[0.0; 4]; 7] };
    u.p[5] = [f("exposure") as f32, f("tm") as f32, 0.0, 0.0];
    queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&u));
    let row = (w * 4).div_ceil(256) * 256;
    let rb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: row as u64 * h as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[att(&out_view, z)], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None });
        p.set_pipeline(&p_tone);
        p.set_bind_group(0, &b_tone, &[]);
        p.draw(0..3, 0..1);
    }
    enc.copy_texture_to_buffer(
        out_tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &rb, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    rb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let m = rb.slice(..).get_mapped_range();
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        px.extend_from_slice(&m[(y * row) as usize..(y * row + w * 4) as usize]);
    }
    let file = std::fs::File::create(&o["out"]).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&px).unwrap();
    let _ = Mat4::IDENTITY;
    println!("{} {}x{} spp {} mode {} render {:.1}s ({:.0} ms/sample)", o["out"], w, h, spp, o["mode"], render_s, render_s * 1000.0 / spp as f64);
}
