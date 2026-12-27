//! wgpu compositor. Every shader stage mirrors the integer maths in `maths.rs`.

use std::sync::Arc;
use std::sync::mpsc;

use sc_geometry::SizePx;
use sc_platform::{Error, Result};

use crate::cpu::check_job;
use crate::finish::FinishPlan;
use crate::maths::{self, CameraPlan, ScreenPlan};
use crate::stage::{Ctx, Pipelines, Read, Stage};
use crate::surface::NativeSurface;
use crate::{AdapterSummary, FrameJob, OutputFormat, Pixels, RenderedFrame};

macro_rules! ctx {
    ($gpu:ident) => {
        Ctx {
            device: &$gpu.device,
            queue: &$gpu.queue,
            pipelines: &$gpu.stages,
            max_dim: $gpu.max_dim,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            cv_cache: $gpu.cv_cache.as_ref(),
        }
    };
}

const VS: &str = r#"
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
  let y = f32(i & 2u) * 2.0 - 1.0;
  return vec4<f32>(x, y, 0.0, 1.0);
}
"#;

/// Reads the prefiltered picture; a shader using it declares `u` with `dst`, `sk`, `p`, `at` and
/// `full`, and `tp`. Mirrors `ScreenPlan::sample` in `maths.rs`.
const SAMPLE: &str = r#"
fn axis(at: i32, s: i32, d: i32, k: i32, p: i32, e: i32) -> vec3<i32> {
  let den = 2 * d * k;
  let n = at * s - d * k + e;
  var i0 = n / den;
  if (i0 * den > n) {
    i0 = i0 - 1;
  }
  let rem = n - i0 * den;
  let w = (rem * 256 + d * k) / den;
  return vec3<i32>(clamp(i0, 0, p - 1), clamp(i0 + 1, 0, p - 1), w);
}

fn texel(x: i32, y: i32) -> vec4<i32> {
  return vec4<i32>(textureLoad(tp, vec2<i32>(x, y), 0));
}

fn tap(rx: i32, ry: i32, ex: i32, ey: i32) -> vec4<i32> {
  let ax = axis((2 * rx + 1) * u.at.x + 2 * u.at.y, u.sk.x, u.full.x, u.sk.z, u.p.x, ex);
  let ay = axis((2 * ry + 1) * u.at.x + 2 * u.at.z, u.sk.y, u.full.y, u.sk.w, u.p.y, ey);
  let top = texel(ax.x, ay.x) * (256 - ax.z) + texel(ax.y, ay.x) * ax.z;
  let bot = texel(ax.x, ay.y) * (256 - ax.z) + texel(ax.y, ay.y) * ax.z;
  return (top * (256 - ay.z) + bot * ay.z + vec4<i32>(32768)) >> vec4<u32>(16u);
}

fn sample(rx: i32, ry: i32) -> vec4<i32> {
  let ex = u.full.z;
  let ey = u.full.w;
  if (ex == 0 && ey == 0) {
    return tap(rx, ry, 0, 0);
  }
  let s = tap(rx, ry, -ex, -ey) + tap(rx, ry, ex, -ey) + tap(rx, ry, -ex, ey) + tap(rx, ry, ex, ey);
  return (s + vec4<i32>(2)) >> vec4<u32>(2u);
}
"#;

const COMPOSITE: &str = r#"
struct Comp { dst: vec4<i32>, sk: vec4<i32>, p: vec4<i32>, at: vec4<i32>, full: vec4<i32> };
@group(0) @binding(0) var<uniform> u: Comp;
@group(0) @binding(1) var tp: texture_2d<u32>;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let v = sample(i32(pos.x) - u.dst.x, i32(pos.y) - u.dst.y);
  return vec4<f32>(vec3<f32>(v.rgb) / 255.0, 1.0);
}
"#;

const TO_I420: &str = r#"
@group(0) @binding(0) var tt: texture_2d<f32>;

fn px(x: i32, y: i32) -> vec3<i32> {
  return vec3<i32>(round(textureLoad(tt, vec2<i32>(x, y), 0).rgb * 255.0));
}

@fragment
fn fs_y(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<u32> {
  let c = px(i32(pos.x), i32(pos.y));
  let y = clamp((11966 * c.r + 40254 * c.g + 4064 * c.b + 1081344) >> 16u, 0, 255);
  return vec4<u32>(u32(y), 0u, 0u, 1u);
}

struct Uv { @location(0) u: vec4<u32>, @location(1) v: vec4<u32> };

@fragment
fn fs_uv(@builtin(position) pos: vec4<f32>) -> Uv {
  let x = 2 * i32(pos.x);
  let y = 2 * i32(pos.y);
  let s = px(x, y) + px(x + 1, y) + px(x, y + 1) + px(x + 1, y + 1);
  let cb = clamp((-6596 * s.r - 22189 * s.g + 28785 * s.b + 33685504) >> 18u, 0, 255);
  let cr = clamp((28785 * s.r - 26145 * s.g - 2640 * s.b + 33685504) >> 18u, 0, 255);
  var o: Uv;
  o.u = vec4<u32>(u32(cb), 0u, 0u, 1u);
  o.v = vec4<u32>(u32(cr), 0u, 0u, 1u);
  return o;
}
"#;

const CAMERA: &str = r#"
struct Cam { dst: vec4<i32>, sk: vec4<i32>, p: vec4<i32>, at: vec4<i32>, full: vec4<i32>, misc: vec4<i32>, border: vec4<i32>, f: vec4<f32> };
@group(0) @binding(0) var<uniform> u: Cam;
@group(0) @binding(1) var tp: texture_2d<u32>;
@group(0) @binding(2) var tu: texture_2d<f32>;

fn sdf(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
  let qx = abs(px) - hw + r;
  let qy = abs(py) - hh + r;
  let mx = max(qx, 0.0);
  let my = max(qy, 0.0);
  return sqrt(mx * mx + my * my) + min(max(qx, qy), 0.0) - r;
}

fn cov(d: f32) -> i32 {
  return i32(floor(clamp(0.5 - d, 0.0, 1.0) * 256.0 + 0.5));
}

fn shadow_a(ds: f32, blur: f32, strength: i32) -> i32 {
  let t = clamp((blur - ds) / (2.0 * blur), 0.0, 1.0);
  let s = t * t * (3.0 - 2.0 * t);
  return i32(floor(s * f32(strength) * 0.45 / 255.0 * 256.0 + 0.5));
}

fn mix256(a: i32, b: i32, w: i32) -> i32 {
  return (a * w + b * (256 - w) + 128) >> 8u;
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let x = i32(pos.x);
  let y = i32(pos.y);
  var c = vec4<i32>(round(textureLoad(tu, vec2<i32>(x, y), 0) * 255.0));
  let hw = f32(u.dst.z) * 0.5;
  let hh = f32(u.dst.w) * 0.5;
  let px = f32(x) + 0.5 - (f32(u.dst.x) + hw);
  let py = f32(y) + 0.5 - (f32(u.dst.y) + hh);
  let r = u.f.x;
  if (u.misc.y > 0) {
    let sa = shadow_a(sdf(px, py - f32(u.misc.z), hw, hh, r), u.f.z, u.misc.y);
    c = vec4<i32>(mix256(0, c.r, sa), mix256(0, c.g, sa), mix256(0, c.b, sa), mix256(255, c.a, sa));
  }
  let d = sdf(px, py, hw, hh, r);
  let k = cov(d);
  if (k > 0) {
    var rx = x - u.dst.x;
    if (u.misc.x != 0) {
      rx = u.dst.z - 1 - rx;
    }
    let s = sample(rx, y - u.dst.y);
    var v = min(s + (c * (255 - s.a) + vec4<i32>(127)) / 255, vec4<i32>(255));
    if (u.misc.w != 0) {
      let ci = cov(d + u.f.y);
      v = vec4<i32>(mix256(v.r, u.border.r, ci), mix256(v.g, u.border.g, ci), mix256(v.b, u.border.b, ci), v.a);
    }
    c = vec4<i32>(mix256(v.r, c.r, k), mix256(v.g, c.g, k), mix256(v.b, c.b, k), mix256(v.a, c.a, k));
  }
  return vec4<f32>(c) / 255.0;
}
"#;

const TEXT: &str = r#"
struct Txt { inv0: vec4<f32>, inv1: vec4<f32>, size: vec4<i32> };
@group(0) @binding(0) var<uniform> u: Txt;
@group(0) @binding(1) var tt: texture_2d<u32>;
@group(0) @binding(2) var under: texture_2d<f32>;

fn texel(x: i32, y: i32) -> vec4<i32> {
  if (x < 0 || y < 0 || x >= u.size.x || y >= u.size.y) {
    return vec4<i32>(0);
  }
  return vec4<i32>(textureLoad(tt, vec2<i32>(x, y), 0));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let x = i32(pos.x);
  let y = i32(pos.y);
  let px = f32(x) + 0.5;
  let py = f32(y) + 0.5;
  let uu = u.inv0.x * px + u.inv0.z * py + u.inv1.x;
  let vv = u.inv0.y * px + u.inv0.w * py + u.inv1.y;
  let fx = i32(floor(uu * 256.0 + 0.5)) - 128;
  let fy = i32(floor(vv * 256.0 + 0.5)) - 128;
  let tx = fx >> 8u;
  let ty = fy >> 8u;
  let wx = fx & 255;
  let wy = fy & 255;
  let top = texel(tx, ty) * (256 - wx) + texel(tx + 1, ty) * wx;
  let bot = texel(tx, ty + 1) * (256 - wx) + texel(tx + 1, ty + 1) * wx;
  let v = (top * (256 - wy) + bot * wy + vec4<i32>(32768)) >> vec4<u32>(16u);
  let s = (v * u.size.z + vec4<i32>(128)) >> vec4<u32>(8u);
  let d = vec4<i32>(round(textureLoad(under, vec2<i32>(x, y), 0) * 255.0));
  let o = s + (d * (255 - s.a) + vec4<i32>(127)) / 255;
  return vec4<f32>(clamp(vec4<f32>(o), vec4<f32>(0.0), vec4<f32>(255.0)) / 255.0);
}
"#;

/// Mirrors `blend` in `cpu.rs`.
const MIX: &str = r#"
@group(0) @binding(0) var<uniform> u: vec4<i32>;
@group(0) @binding(1) var going: texture_2d<f32>;
@group(0) @binding(2) var coming: texture_2d<f32>;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  let p = vec2<i32>(pos.xy);
  let n = u.y;
  if (u.x == 0) {
    let a = vec4<i32>(round(textureLoad(going, p, 0) * 255.0));
    let b = vec4<i32>(round(textureLoad(coming, p, 0) * 255.0));
    return vec4<f32>((b * n + a * (256 - n) + vec4<i32>(128)) >> vec4<u32>(8u)) / 255.0;
  }
  if (u.x == 3) {
    if (p.x < n) {
      return textureLoad(coming, p, 0);
    }
    return textureLoad(going, p, 0);
  }
  var by = vec2<i32>(n, 0);
  var left = u.z - n - p.x;
  if (u.x == 2) {
    by = vec2<i32>(0, n);
    left = u.w - n - p.y;
  }
  if (left > 0) {
    return textureLoad(going, p + by, 0);
  }
  return textureLoad(coming, p + by - select(vec2<i32>(u.z, 0), vec2<i32>(0, u.w), u.x == 2), 0);
}
"#;

const BLIT: &str = r#"
@group(0) @binding(0) var<uniform> origin: vec4<i32>;
@group(0) @binding(1) var src: texture_2d<f32>;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
  return textureLoad(src, vec2<i32>(pos.xy) - origin.xy, 0);
}
"#;

const TARGET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const ROW_ALIGN: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

pub(crate) struct Tex {
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
}

pub(crate) struct Gpu {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    instance: wgpu::Instance,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    blit: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    blit_ubuf: wgpu::Buffer,
    summary: AdapterSummary,
    max_dim: u32,
    stages: Pipelines,
    screen: Stage,
    cam: Stage,
    /// One for each moving picture laid over the video.
    films: Vec<Stage>,
    composite: wgpu::RenderPipeline,
    to_y: wgpu::RenderPipeline,
    to_uv: wgpu::RenderPipeline,
    camera: wgpu::RenderPipeline,
    text: wgpu::RenderPipeline,
    mix: wgpu::RenderPipeline,
    mix_ubuf: wgpu::Buffer,
    /// The picture that goes in a mix.
    going: Option<Tex>,
    text_tex: std::collections::HashMap<u64, Tex>,
    comp_ubuf: wgpu::Buffer,
    cam_ubuf: wgpu::Buffer,
    framed_ubuf: wgpu::Buffer,
    under: Option<Tex>,
    target: Option<Tex>,
    bg: Option<Tex>,
    bg_key: Option<u64>,
    pub(crate) camera_in_place: u64,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    cv_cache: Option<crate::iosurface::TextureCache>,
    out_y: Option<Tex>,
    out_u: Option<Tex>,
    out_v: Option<Tex>,
    readback: Option<wgpu::Buffer>,
}

/// Render threads are plain threads with no autorelease pool, so the Metal and CoreVideo objects
/// a frame autoreleases would otherwise live as long as the thread.
#[cfg(any(target_os = "macos", target_os = "ios"))]
fn drain_autoreleased<T>(f: impl FnOnce() -> T) -> T {
    objc2::rc::autoreleasepool(|_| f())
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
fn drain_autoreleased<T>(f: impl FnOnce() -> T) -> T {
    f()
}

fn other(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Other(format!("sc_render: {what}: {e}"))
}

pub(crate) fn summarize(info: &wgpu::AdapterInfo) -> AdapterSummary {
    let lname = info.name.to_ascii_lowercase();
    let software = info.device_type == wgpu::DeviceType::Cpu
        || [
            "llvmpipe",
            "lavapipe",
            "swiftshader",
            "warp",
            "basic render",
        ]
        .iter()
        .any(|n| lname.contains(n));
    AdapterSummary {
        name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        software,
    }
}

/// wgpu 31 tries out indirect command buffers, which we don't use, on every new Metal device, and
/// the iOS simulator aborts on that instead of failing. An adapter made strict leaves it out (a whole
/// strict instance would refuse the simulator's GPU for its limits), and devices take the same path.
#[cfg(target_os = "ios")]
fn ios_adapter(instance: &wgpu::Instance) -> std::result::Result<wgpu::Adapter, String> {
    use wgpu_hal::Instance as _;
    let desc = wgpu_hal::InstanceDescriptor {
        name: "sc_render",
        flags: wgpu::InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
        memory_budget_thresholds: Default::default(),
        backend_options: Default::default(),
        telemetry: None,
        display: None,
    };
    // SAFETY: a Metal instance has no requirements, and its adapter keeps what it needs alive.
    unsafe {
        let hal = wgpu_hal::metal::Instance::init(&desc).map_err(|e| e.to_string())?;
        let adapter = hal.enumerate_adapters(None).into_iter().next();
        let adapter = adapter.ok_or("no Metal device")?;
        Ok(instance.create_adapter_from_hal::<wgpu_hal::api::Metal>(adapter))
    }
}

/// `Ok(None)` only for `Auto` with no usable adapter.
pub(crate) fn open(backends: wgpu::Backends, auto: bool) -> Result<Option<Gpu>> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    let instance = wgpu::Instance::new(desc);
    #[cfg(not(target_os = "ios"))]
    let hardware = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }));
    #[cfg(target_os = "ios")]
    let hardware = ios_adapter(&instance);
    let mut tried = Vec::new();
    let mut candidates = Vec::new();
    match hardware {
        Ok(a) if !summarize(&a.get_info()).software => candidates.push(a),
        Ok(a) => {
            let fallback =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    ..Default::default()
                }));
            candidates.extend(fallback.ok());
            candidates.push(a);
        }
        Err(e) => {
            tried.push(format!("hardware: {e}"));
            match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: true,
                ..Default::default()
            })) {
                Ok(a) => candidates.push(a),
                Err(e) => tried.push(format!("software: {e}")),
            }
        }
    }
    for adapter in candidates {
        let info = adapter.get_info();
        match Gpu::new(&instance, &adapter) {
            Ok(gpu) => {
                tracing::info!(adapter = %info.name, backend = ?info.backend, "sc_render: wgpu adapter");
                return Ok(Some(gpu));
            }
            Err(e) => tried.push(format!("{} ({:?}): {e}", info.name, info.backend)),
        }
    }
    if auto {
        tracing::warn!(tried = ?tried, "sc_render: no wgpu adapter, using the CPU renderer");
        return Ok(None);
    }
    Err(Error::Other(format!(
        "sc_render: no wgpu adapter for {backends:?}: {}",
        tried.join("; ")
    )))
}

pub(crate) fn pipeline(
    device: &wgpu::Device,
    label: &str,
    fs_src: &str,
    entry: &str,
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(format!("{VS}{fs_src}").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets,
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) fn uint_target(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

pub(crate) fn ensure_tex(
    device: &wgpu::Device,
    slot: &mut Option<Tex>,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) {
    if let Some(t) = slot
        && t.tex.width() == size.0
        && t.tex.height() == size.1
    {
        return;
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());
    *slot = Some(Tex { tex, view });
}

pub(crate) fn tex_of(slot: &Option<Tex>) -> Result<&Tex> {
    slot.as_ref()
        .ok_or_else(|| Error::Other("sc_render: internal texture missing".into()))
}

pub(crate) fn i32s(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_ne_bytes()).collect()
}

/// `dst`, `sk`, `p`, `at` and `full` of the shaders that use [`SAMPLE`].
fn sample_uniforms(p: &ScreenPlan) -> [i32; 20] {
    let [dx, dy, dw, dh] = p.dst;
    let [_, _, sw, sh] = p.src;
    [
        dx, dy, dw, dh, sw, sh, p.k[0], p.k[1], p.p[0], p.p[1], 0, 0, p.q, p.off[0], p.off[1], 0,
        p.full[0], p.full[1], p.tap[0], p.tap[1],
    ]
}

pub(crate) fn pass<'e>(
    enc: &'e mut wgpu::CommandEncoder,
    views: &[&wgpu::TextureView],
    load: bool,
) -> wgpu::RenderPass<'e> {
    let attachments: Vec<Option<wgpu::RenderPassColorAttachment>> = views
        .iter()
        .map(|v| {
            Some(wgpu::RenderPassColorAttachment {
                view: v,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })
        })
        .collect();
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &attachments,
        ..Default::default()
    })
}

impl Gpu {
    fn new(instance: &wgpu::Instance, adapter: &wgpu::Adapter) -> Result<Gpu> {
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = instance;
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("sc_render"),
            required_limits: limits.clone(),
            ..Default::default()
        }))
        .map_err(|e| other("request_device", e))?;
        device.on_uncaptured_error(Arc::new(|e| {
            tracing::error!(error = %e, "sc_render: uncaptured wgpu error");
        }));
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let refused = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let stages = Pipelines::new(&device);
        let composite = pipeline(
            &device,
            "sc_render composite",
            &[SAMPLE, COMPOSITE].concat(),
            "fs",
            &[Some(wgpu::ColorTargetState {
                format: TARGET,
                blend: Some(wgpu::BlendState {
                    color: blend,
                    alpha: blend,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        );
        let to_y = pipeline(
            &device,
            "sc_render to_y",
            TO_I420,
            "fs_y",
            &[uint_target(wgpu::TextureFormat::R8Uint)],
        );
        let to_uv = pipeline(
            &device,
            "sc_render to_uv",
            TO_I420,
            "fs_uv",
            &[
                uint_target(wgpu::TextureFormat::R8Uint),
                uint_target(wgpu::TextureFormat::R8Uint),
            ],
        );
        let camera = pipeline(
            &device,
            "sc_render camera",
            &[SAMPLE, CAMERA].concat(),
            "fs",
            &[Some(wgpu::ColorTargetState {
                format: TARGET,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        );
        let text = pipeline(
            &device,
            "sc_render text",
            TEXT,
            "fs",
            &[Some(wgpu::ColorTargetState {
                format: TARGET,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        );
        let mix = pipeline(
            &device,
            "sc_render mix",
            MIX,
            "fs",
            &[Some(wgpu::ColorTargetState {
                format: TARGET,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        );
        let ubuf = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 128,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let comp_ubuf = ubuf("sc_render comp uniforms");
        let cam_ubuf = ubuf("sc_render camera uniforms");
        let framed_ubuf = ubuf("sc_render framed screen uniforms");
        let blit_ubuf = ubuf("sc_render blit uniforms");
        let mix_ubuf = ubuf("sc_render mix uniforms");
        let screen = Stage::new(&device, Read::Kept);
        let cam = Stage::new(&device, Read::InPlace);
        let refused = pollster::block_on(refused.pop());
        if let Some(e) = refused.or(pollster::block_on(scope.pop())) {
            return Err(other("pipeline setup", e));
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let cv_cache = crate::iosurface::TextureCache::new(&device);
        Ok(Gpu {
            summary: summarize(&adapter.get_info()),
            max_dim: limits.max_texture_dimension_2d,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            instance: instance.clone(),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            adapter: adapter.clone(),
            device,
            queue,
            blit: None,
            blit_ubuf,
            stages,
            screen,
            cam,
            films: Vec::new(),
            composite,
            to_y,
            to_uv,
            camera,
            text,
            mix,
            mix_ubuf,
            going: None,
            text_tex: std::collections::HashMap::new(),
            comp_ubuf,
            cam_ubuf,
            framed_ubuf,
            under: None,
            target: None,
            bg: None,
            bg_key: None,
            camera_in_place: 0,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            cv_cache,
            out_y: None,
            out_u: None,
            out_v: None,
            readback: None,
        })
    }

    pub(crate) fn summary(&self) -> &AdapterSummary {
        &self.summary
    }

    pub(crate) fn render(&mut self, job: &FrameJob, out: OutputFormat) -> Result<RenderedFrame> {
        check_job(job, out)?;
        self.fits(job.canvas)?;
        self.scoped(|gpu| gpu.render_inner(job, out))
    }

    pub(crate) fn present(
        &mut self,
        job: &FrameJob,
        surface: &mut NativeSurface,
        drawable: SizePx,
        at: (u32, u32),
        clear: [u8; 3],
    ) -> Result<bool> {
        check_job(job, OutputFormat::Rgba8)?;
        self.fits(job.canvas)?;
        maths::check_size("drawable", drawable)?;
        let canvas = job.canvas;
        if u64::from(at.0) + u64::from(canvas.w) > u64::from(drawable.w)
            || u64::from(at.1) + u64::from(canvas.h) > u64::from(drawable.h)
        {
            return Err(Error::Other(format!(
                "sc_render: canvas {}x{} at {at:?} does not fit the {}x{} drawable",
                canvas.w, canvas.h, drawable.w, drawable.h
            )));
        }
        self.fits(drawable)?;
        self.scoped(|gpu| gpu.present_inner(job, surface, drawable, at, clear))
    }

    fn fits(&self, size: SizePx) -> Result<()> {
        if size.w > self.max_dim || size.h > self.max_dim {
            return Err(Error::Other(format!(
                "sc_render: {}x{} exceeds the adapter's {} px texture limit",
                size.w, size.h, self.max_dim
            )));
        }
        Ok(())
    }

    fn scoped<T>(&mut self, f: impl FnOnce(&mut Gpu) -> Result<T>) -> Result<T> {
        drain_autoreleased(|| {
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let result = f(self);
            let oom = pollster::block_on(oom.pop());
            let validation = pollster::block_on(scope.pop());
            if let Some(e) = validation.or(oom) {
                return Err(other("wgpu", e));
            }
            result
        })
    }

    fn render_inner(&mut self, job: &FrameJob, out: OutputFormat) -> Result<RenderedFrame> {
        let mut enc = self.compose(job)?;
        let (copies, total) = self.encode_output(&mut enc, job.canvas, out)?;
        self.queue.submit([enc.finish()]);
        let data = self.read(&copies, total);
        self.release_frames();
        Ok(RenderedFrame {
            size: job.canvas,
            format: out,
            data: data?,
        })
    }

    /// # Safety
    /// `layer` points to a live `CAMetalLayer`.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(crate) unsafe fn metal_layer_surface(
        &self,
        layer: std::ptr::NonNull<std::ffi::c_void>,
    ) -> Result<NativeSurface> {
        // SAFETY: a live CAMetalLayer, which wgpu retains for the surface's lifetime.
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                    layer.as_ptr(),
                ))
        }
        .map_err(|e| other("create_surface", e))?;
        NativeSurface::new(surface, &self.adapter)
    }

    fn present_inner(
        &mut self,
        job: &FrameJob,
        surface: &mut NativeSurface,
        drawable: SizePx,
        at: (u32, u32),
        clear: [u8; 3],
    ) -> Result<bool> {
        let Some(frame) = surface.acquire(&self.device, drawable)? else {
            return Ok(false);
        };
        let mut enc = self.compose(job)?;
        let format = surface.format;
        if self.blit.as_ref().is_none_or(|(f, _)| *f != format) {
            let target = wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            };
            let p = pipeline(&self.device, "sc_render blit", BLIT, "fs", &[Some(target)]);
            self.blit = Some((format, p));
        }
        let Some((_, blit)) = &self.blit else {
            return Err(Error::Other("sc_render: blit pipeline missing".into()));
        };
        let origin = [at.0 as i32, at.1 as i32, 0, 0];
        self.queue.write_buffer(&self.blit_ubuf, 0, &i32s(&origin));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &blit.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.blit_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&tex_of(&self.target)?.view),
                },
            ],
        });
        let view = frame.texture.create_view(&Default::default());
        let [r, g, b] = clear.map(|c| f64::from(c) / 255.0);
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sc_render present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let canvas = job.canvas;
            p.set_pipeline(blit);
            p.set_bind_group(0, &bind, &[]);
            p.set_viewport(
                at.0 as f32,
                at.1 as f32,
                canvas.w as f32,
                canvas.h as f32,
                0.0,
                1.0,
            );
            p.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
        self.release_frames();
        Ok(true)
    }

    fn release_frames(&mut self) {
        let mut any = self.cam.release();
        for f in &mut self.films {
            any |= f.release();
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if any && let Some(cache) = &self.cv_cache {
            cache.flush();
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = any;
    }

    /// The whole job into `self.target`, its last part recorded but not submitted.
    fn compose(&mut self, job: &FrameJob) -> Result<wgpu::CommandEncoder> {
        let layers =
            |j: &FrameJob| -> Vec<u64> { j.text.iter().chain(&j.pointer).map(|l| l.key).collect() };
        let mut keep = layers(job);
        if let Some(mix) = &job.mix {
            keep.extend(layers(&mix.from));
            keep.extend(mix.over.iter().map(|l| l.key));
        }
        self.text_tex.retain(|k, _| keep.contains(k));
        match &job.mix {
            None => self.compose_one(job),
            Some(mix) => self.compose_mix(job, mix),
        }
    }

    /// Uniforms and uploads are written when an encoder is submitted, so each picture has its own.
    fn compose_mix(
        &mut self,
        job: &FrameJob,
        mix: &crate::Mix<'_>,
    ) -> Result<wgpu::CommandEncoder> {
        let canvas = job.canvas;
        let whole = [0, 0, canvas.w as i32, canvas.h as i32];
        let mut enc = self.compose_one(&mix.from)?;
        ensure_tex(
            &self.device,
            &mut self.going,
            "sc_render going",
            (canvas.w, canvas.h),
            TARGET,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        copy_region(&mut enc, tex_of(&self.target)?, tex_of(&self.going)?, whole);
        self.queue.submit([enc.finish()]);

        let mut enc = self.compose_one(job)?;
        self.ensure_under(canvas);
        let (target, under) = (tex_of(&self.target)?, tex_of(&self.under)?);
        copy_region(&mut enc, target, under, whole);
        let [kind, n] = maths::plan_mix(canvas, mix.kind, mix.amount);
        self.queue
            .write_buffer(&self.mix_ubuf, 0, &i32s(&[kind, n, whole[2], whole[3]]));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mix.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.mix_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&tex_of(&self.going)?.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&under.view),
                },
            ],
        });
        {
            let mut p = pass(&mut enc, &[&target.view], true);
            p.set_pipeline(&self.mix);
            p.set_bind_group(0, &bind, &[]);
            p.draw(0..3, 0..1);
        }
        let film = |l: &&crate::TextLayer<'_>| matches!(l.pixels, Pixels::Film(_));
        let mut films = job.text.iter().filter(film).count();
        if let Some(layer) = &mix.camera {
            self.queue.submit([enc.finish()]);
            enc = self.device.create_command_encoder(&Default::default());
            self.encode_camera(&mut enc, canvas, layer)?;
            films = 0;
        }
        self.encode_layers(&mut enc, canvas, mix.over, films)?;
        Ok(enc)
    }

    /// Background, screen, camera and text into `self.target`, recorded but not submitted.
    fn compose_one(&mut self, job: &FrameJob) -> Result<wgpu::CommandEncoder> {
        let canvas = job.canvas;
        let rw = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST;
        ensure_tex(
            &self.device,
            &mut self.target,
            "sc_render target",
            (canvas.w, canvas.h),
            TARGET,
            rw,
        );
        let bg = job.background;
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bg.stride as u32),
            rows_per_image: Some(canvas.h),
        };
        let mut bg_copy = false;
        match job.background_key {
            Some(key) => {
                let same = self.bg_key == Some(key)
                    && self
                        .bg
                        .as_ref()
                        .is_some_and(|t| (t.tex.width(), t.tex.height()) == (canvas.w, canvas.h));
                if !same {
                    ensure_tex(
                        &self.device,
                        &mut self.bg,
                        "sc_render background",
                        (canvas.w, canvas.h),
                        TARGET,
                        wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                    );
                    self.queue.write_texture(
                        tex_of(&self.bg)?.tex.as_image_copy(),
                        &bg.data,
                        layout,
                        extent(canvas.w, canvas.h),
                    );
                    self.bg_key = Some(key);
                }
                bg_copy = true;
            }
            None => {
                self.bg_key = None;
                self.queue.write_texture(
                    tex_of(&self.target)?.tex.as_image_copy(),
                    &bg.data,
                    layout,
                    extent(canvas.w, canvas.h),
                );
            }
        }

        let mut enc = self.device.create_command_encoder(&Default::default());
        if bg_copy {
            enc.copy_texture_to_texture(
                tex_of(&self.bg)?.tex.as_image_copy(),
                tex_of(&self.target)?.tex.as_image_copy(),
                extent(canvas.w, canvas.h),
            );
        }
        if let Some(layer) = &job.screen {
            self.encode_screen(&mut enc, canvas, layer)?;
        }
        self.encode_layers(&mut enc, canvas, job.pointer.as_slice(), 0)?;
        if let Some(layer) = &job.camera {
            self.encode_camera(&mut enc, canvas, layer)?;
        }
        self.encode_layers(&mut enc, canvas, job.text, 0)?;
        Ok(enc)
    }

    /// Layers over what is drawn, in order; the moving ones use the stages from `film` on.
    fn encode_layers(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: SizePx,
        layers: &[crate::TextLayer<'_>],
        mut film: usize,
    ) -> Result<()> {
        if !layers.is_empty() {
            self.ensure_under(canvas);
        }
        for layer in layers {
            let (plan, view) = match &layer.pixels {
                Pixels::Image(img) => {
                    let Some(plan) = maths::plan_text(canvas, layer, img.size, layer.to_canvas)
                    else {
                        continue;
                    };
                    (plan, self.image_view(layer.key, img))
                }
                Pixels::Film(shown) => {
                    let drawn = self.encode_film(enc, canvas, layer, shown, film)?;
                    film += 1;
                    let Some(drawn) = drawn else {
                        continue;
                    };
                    drawn
                }
            };
            self.encode_layer(enc, &plan, &view)?;
        }
        Ok(())
    }

    fn image_view(&mut self, key: u64, img: &sc_core::image::RgbaImage) -> wgpu::TextureView {
        let (device, queue) = (&self.device, &self.queue);
        let tex = self.text_tex.entry(key).or_insert_with(|| {
            let mut slot = None;
            ensure_tex(
                device,
                &mut slot,
                "sc_render layer",
                (img.size.w, img.size.h),
                wgpu::TextureFormat::Rgba8Uint,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            let tex = slot.expect("just made");
            queue.write_texture(
                tex.tex.as_image_copy(),
                &img.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(img.stride as u32),
                    rows_per_image: Some(img.size.h),
                },
                extent(img.size.w, img.size.h),
            );
            tex
        });
        tex.view.clone()
    }

    fn encode_film(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: SizePx,
        layer: &crate::TextLayer<'_>,
        film: &crate::Film<'_>,
        at: usize,
    ) -> Result<Option<(maths::TextPlan, wgpu::TextureView)>> {
        while self.films.len() <= at {
            self.films.push(Stage::new(&self.device, Read::InPlace));
        }
        let ctx = ctx!(self);
        let stage = &mut self.films[at];
        let frame = film.frame.0.size();
        let planned = stage.load(&ctx, film.frame, film.src, false, |size, full_range, _| {
            maths::plan_film(film, layer.to_canvas, size, full_range)
        })?;
        let Some((plan, to_canvas)) = planned else {
            return Ok(None);
        };
        let size = SizePx {
            w: plan.p[0] as u32,
            h: plan.p[1] as u32,
        };
        let Some(text) = maths::plan_text(canvas, layer, size, to_canvas) else {
            return Ok(None);
        };
        let finish = FinishPlan::new(&film.finish, &plan, frame);
        let tex = stage.encode(&ctx, enc, &plan, &[], finish.as_ref())?;
        Ok(Some((text, tex.view.clone())))
    }

    fn encode_layer(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        plan: &maths::TextPlan,
        view: &wgpu::TextureView,
    ) -> Result<()> {
        let mut uniforms = Vec::with_capacity(48);
        for f in plan.inv.into_iter().chain([0.0, 0.0]) {
            uniforms.extend_from_slice(&f.to_ne_bytes());
        }
        uniforms.extend_from_slice(&i32s(&[plan.size[0], plan.size[1], plan.op256, 0]));
        let ubuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sc_render text uniforms"),
            size: uniforms.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&ubuf, 0, &uniforms);
        let under = tex_of(&self.under)?;
        let target = tex_of(&self.target)?;
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.text.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&under.view),
                },
            ],
        });
        copy_region(enc, target, under, plan.region);
        let [x0, y0, x1, y1] = plan.region;
        let mut p = pass(enc, &[&target.view], true);
        p.set_pipeline(&self.text);
        p.set_bind_group(0, &bind, &[]);
        p.set_scissor_rect(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
        p.draw(0..3, 0..1);
        Ok(())
    }

    fn encode_screen(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: SizePx,
        layer: &crate::ScreenLayer<'_>,
    ) -> Result<()> {
        self.ensure_under(canvas);
        let ctx = ctx!(self);
        let planned = self.screen.load(
            &ctx,
            layer.frame,
            layer.src,
            false,
            |size, full_range, src| {
                maths::plan_screen(
                    canvas,
                    size,
                    layer.finish.turn,
                    full_range,
                    src,
                    layer.dst,
                    layer.style.view,
                )
            },
        )?;
        let Some(plan) = planned else {
            return Ok(());
        };
        let rects = maths::redact_rects(plan.p, layer.redact);
        let finish = FinishPlan::new(&layer.finish, &plan, layer.frame.0.size());
        let shown = self
            .screen
            .encode(&ctx, enc, &plan, &rects, finish.as_ref())?;
        let (target, under) = (tex_of(&self.target)?, tex_of(&self.under)?);
        if let Some(framed) = maths::plan_framed(canvas, &plan, layer) {
            encode_shape(
                &ctx,
                &self.camera,
                enc,
                &framed,
                &self.framed_ubuf,
                shown,
                (target, under),
            );
            return Ok(());
        }
        self.queue
            .write_buffer(&self.comp_ubuf, 0, &i32s(&sample_uniforms(&plan)));
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.composite.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.comp_ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shown.view),
                },
            ],
        });
        let [x0, y0, x1, y1] = plan.clip;
        let mut p = pass(enc, &[&target.view], true);
        p.set_pipeline(&self.composite);
        p.set_bind_group(0, &bind, &[]);
        p.set_scissor_rect(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
        p.draw(0..3, 0..1);
        Ok(())
    }

    fn encode_camera(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: SizePx,
        layer: &crate::CameraLayer<'_>,
    ) -> Result<()> {
        self.ensure_under(canvas);
        let ctx = ctx!(self);
        let part = layer.finish.is_plain();
        let planned = self.cam.load(
            &ctx,
            layer.frame,
            layer.src,
            part,
            |size, full_range, src| maths::plan_camera(canvas, size, full_range, src, layer),
        )?;
        let Some(plan) = planned else {
            return Ok(());
        };
        self.camera_in_place += u64::from(self.cam.in_place());
        let finish = FinishPlan::new(&layer.finish, &plan.sample, layer.frame.0.size());
        let pre = self
            .cam
            .encode(&ctx, enc, &plan.sample, &[], finish.as_ref())?;
        let onto = (tex_of(&self.target)?, tex_of(&self.under)?);
        encode_shape(&ctx, &self.camera, enc, &plan, &self.cam_ubuf, pre, onto);
        Ok(())
    }

    fn ensure_under(&mut self, canvas: SizePx) {
        ensure_tex(
            &self.device,
            &mut self.under,
            "sc_render under camera",
            (canvas.w, canvas.h),
            TARGET,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
    }

    fn encode_output(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: SizePx,
        out: OutputFormat,
    ) -> Result<(Vec<Plane>, u64)> {
        let (w, h) = (canvas.w, canvas.h);
        let mut copies = Vec::new();
        let mut offset = 0u64;
        let mut add = |copies: &mut Vec<Plane>, row: u32, rows: u32| {
            let bpr = row.div_ceil(ROW_ALIGN) * ROW_ALIGN;
            copies.push(Plane {
                offset,
                bpr,
                row,
                rows,
            });
            offset += u64::from(bpr) * u64::from(rows);
        };
        let target = tex_of(&self.target)?.tex.clone();
        match out {
            OutputFormat::Rgba8 => {
                add(&mut copies, w * 4, h);
                self.ensure_readback(offset);
                self.copy_out(enc, &target, &copies[0])?;
            }
            OutputFormat::I420Bt709Limited => {
                let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
                let r8 = wgpu::TextureFormat::R8Uint;
                ensure_tex(
                    &self.device,
                    &mut self.out_y,
                    "sc_render y",
                    (w, h),
                    r8,
                    usage,
                );
                ensure_tex(
                    &self.device,
                    &mut self.out_u,
                    "sc_render u",
                    (w / 2, h / 2),
                    r8,
                    usage,
                );
                ensure_tex(
                    &self.device,
                    &mut self.out_v,
                    "sc_render v",
                    (w / 2, h / 2),
                    r8,
                    usage,
                );
                let target = tex_of(&self.target)?;
                let bind = |pipe: &wgpu::RenderPipeline| {
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: None,
                        layout: &pipe.get_bind_group_layout(0),
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&target.view),
                        }],
                    })
                };
                let (y_bind, uv_bind) = (bind(&self.to_y), bind(&self.to_uv));
                let (ty, tu, tv) = (
                    tex_of(&self.out_y)?,
                    tex_of(&self.out_u)?,
                    tex_of(&self.out_v)?,
                );
                {
                    let mut p = pass(enc, &[&ty.view], false);
                    p.set_pipeline(&self.to_y);
                    p.set_bind_group(0, &y_bind, &[]);
                    p.draw(0..3, 0..1);
                }
                {
                    let mut p = pass(enc, &[&tu.view, &tv.view], false);
                    p.set_pipeline(&self.to_uv);
                    p.set_bind_group(0, &uv_bind, &[]);
                    p.draw(0..3, 0..1);
                }
                add(&mut copies, w, h);
                add(&mut copies, w / 2, h / 2);
                add(&mut copies, w / 2, h / 2);
                self.ensure_readback(offset);
                let (ty, tu, tv) = (
                    tex_of(&self.out_y)?.tex.clone(),
                    tex_of(&self.out_u)?.tex.clone(),
                    tex_of(&self.out_v)?.tex.clone(),
                );
                for (tex, c) in [ty, tu, tv].iter().zip(&copies) {
                    self.copy_out(enc, tex, c)?;
                }
            }
        }
        Ok((copies, offset))
    }

    fn ensure_readback(&mut self, size: u64) {
        if self.readback.as_ref().is_some_and(|b| b.size() >= size) {
            return;
        }
        self.readback = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sc_render readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }));
    }

    fn copy_out(
        &self,
        enc: &mut wgpu::CommandEncoder,
        tex: &wgpu::Texture,
        c: &Plane,
    ) -> Result<()> {
        let buffer = self
            .readback
            .as_ref()
            .ok_or_else(|| Error::Other("sc_render: readback buffer missing".into()))?;
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: c.offset,
                    bytes_per_row: Some(c.bpr),
                    rows_per_image: Some(c.rows),
                },
            },
            extent(tex.width(), tex.height()),
        );
        Ok(())
    }

    fn read(&self, copies: &[Plane], total: u64) -> Result<Vec<u8>> {
        let buffer = self
            .readback
            .as_ref()
            .ok_or_else(|| Error::Other("sc_render: readback buffer missing".into()))?;
        let slice = buffer.slice(..total);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| other("poll", e))?;
        rx.recv()
            .map_err(|e| other("map callback", e))?
            .map_err(|e| other("map readback", e))?;
        let packed: usize = copies.iter().map(|c| (c.row * c.rows) as usize).sum();
        let mut data = Vec::with_capacity(packed);
        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|e| other("mapped range", e))?;
            for c in copies {
                for r in 0..c.rows as usize {
                    let s = c.offset as usize + r * c.bpr as usize;
                    data.extend_from_slice(&mapped[s..s + c.row as usize]);
                }
            }
        }
        buffer.unmap();
        debug_assert_eq!(data.len(), packed);
        Ok(data)
    }
}

/// `pre` inside the plan's rounded rectangle, with its shadow and border, over the target.
fn encode_shape(
    ctx: &Ctx<'_>,
    camera: &wgpu::RenderPipeline,
    enc: &mut wgpu::CommandEncoder,
    plan: &CameraPlan,
    ubuf: &wgpu::Buffer,
    pre: &Tex,
    (target, under): (&Tex, &Tex),
) {
    let border = plan.border_rgb.unwrap_or([0; 3]);
    let mut uniforms = i32s(&sample_uniforms(&plan.sample));
    uniforms.extend(i32s(&[
        i32::from(plan.mirror),
        plan.shadow,
        plan.shadow_dy,
        i32::from(plan.border_rgb.is_some()),
        border[0],
        border[1],
        border[2],
        0,
    ]));
    for f in [plan.radius, plan.border_px, plan.shadow_blur, 0.0f32] {
        uniforms.extend_from_slice(&f.to_ne_bytes());
    }
    ctx.queue.write_buffer(ubuf, 0, &uniforms);
    let bind = ctx.bind(camera, ubuf, &[&pre.view, &under.view]);
    copy_region(enc, target, under, plan.region);
    let [x0, y0, x1, y1] = plan.region;
    let mut p = pass(enc, &[&target.view], true);
    p.set_pipeline(camera);
    p.set_bind_group(0, &bind, &[]);
    p.set_scissor_rect(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    p.draw(0..3, 0..1);
}

struct Plane {
    offset: u64,
    bpr: u32,
    row: u32,
    rows: u32,
}

/// Copies the part of `from` that is about to be drawn over: the shaders read nothing else of it.
fn copy_region(enc: &mut wgpu::CommandEncoder, from: &Tex, to: &Tex, region: [i32; 4]) {
    let [x0, y0, x1, y1] = region.map(|v| v as u32);
    let origin = wgpu::Origin3d { x: x0, y: y0, z: 0 };
    enc.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo {
            origin,
            ..from.tex.as_image_copy()
        },
        wgpu::TexelCopyTextureInfo {
            origin,
            ..to.tex.as_image_copy()
        },
        extent(x1 - x0, y1 - y0),
    );
}

pub(crate) fn extent(w: u32, h: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    }
}
