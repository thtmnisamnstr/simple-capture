//! What one frame goes through on the GPU before it is placed: uploaded or read in place,
//! prefiltered, its boxes hidden, and finished (turned, cut out, coloured).

use std::sync::Arc;

use sc_geometry::{RectPx, SizePx};
use sc_platform::{Error, FrameBuffer, Nv12View, Result};

use crate::cpu::check_view;
use crate::finish::{Behind, FinishPlan, Key};
use crate::gpu::{Tex, ensure_tex, extent, i32s, pass, pipeline, tex_of, uint_target};
use crate::maths::{self, RedactRect, ScreenPlan};

const PREFILTER: &str = r#"
struct Pre { src: vec4<i32>, k: vec4<i32>, c0: vec4<i32>, c1: vec4<i32>, tx: vec4<i32>, ty: vec4<i32> };
@group(0) @binding(0) var<uniform> u: Pre;
@group(0) @binding(1) var ty: texture_2d<u32>;
@group(0) @binding(2) var tuv: texture_2d<u32>;

fn rgb(tx: i32, tt: i32) -> vec3<i32> {
  let x = u.tx.x * tx + u.tx.y * tt + u.tx.z;
  let y = u.ty.x * tx + u.ty.y * tt + u.ty.z;
  let yy = i32(textureLoad(ty, vec2<i32>(x, y), 0).r);
  let c = textureLoad(tuv, vec2<i32>(x >> 1u, y >> 1u), 0);
  let du = i32(c.r) - 128;
  let dv = i32(c.g) - 128;
  let l = u.c0.x * (yy - u.c0.y) + 32768;
  let r = (l + u.c0.z * dv) >> 16u;
  let g = (l - u.c0.w * du - u.c1.x * dv) >> 16u;
  let b = (l + u.c1.y * du) >> 16u;
  return clamp(vec3<i32>(r, g, b), vec3<i32>(0), vec3<i32>(255));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<u32> {
  let x0 = i32(pos.x) * u.k.x;
  let x1 = min(x0 + u.k.x, u.src.z);
  let y0 = i32(pos.y) * u.k.y;
  let y1 = min(y0 + u.k.y, u.src.w);
  var s = vec3<i32>(0);
  for (var y = y0; y < y1; y = y + 1) {
    for (var x = x0; x < x1; x = x + 1) {
      s = s + rgb(u.src.x + x, u.src.y + y);
    }
  }
  let n = (x1 - x0) * (y1 - y0);
  let o = (s + vec3<i32>(n / 2)) / vec3<i32>(n);
  return vec4<u32>(vec3<u32>(o), 255u);
}
"#;

const REDACT: &str = r#"
struct Red { n: vec4<i32>, r: array<vec4<i32>, 8>, c: array<vec4<i32>, 8> };
@group(0) @binding(0) var<uniform> u: Red;
@group(0) @binding(1) var tp: texture_2d<u32>;

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<u32> {
  let x = i32(pos.x);
  let y = i32(pos.y);
  var o = textureLoad(tp, vec2<i32>(x, y), 0);
  for (var i = 0; i < u.n.x; i = i + 1) {
    let r = u.r[i];
    if (x < r.x || x >= r.z || y < r.y || y >= r.w) {
      continue;
    }
    let c = u.c[i].x;
    if (c == 0) {
      o = vec4<u32>(0u, 0u, 0u, 255u);
      continue;
    }
    let cx0 = r.x + (x - r.x) / c * c;
    let cy0 = r.y + (y - r.y) / c * c;
    let cw = min(cx0 + c, r.z) - cx0;
    let ch = min(cy0 + c, r.w) - cy0;
    var s = vec3<i32>(0);
    for (var j = 0; j < 4; j = j + 1) {
      let ty = cy0 + ((2 * j + 1) * ch) / 8;
      for (var k = 0; k < 4; k = k + 1) {
        let tx = cx0 + ((2 * k + 1) * cw) / 8;
        s = s + vec3<i32>(textureLoad(tp, vec2<i32>(tx, ty), 0).rgb);
      }
    }
    o = vec4<u32>(vec3<u32>((s + vec3<i32>(8)) / vec3<i32>(16)), 255u);
  }
  return o;
}
"#;

/// Mirrors `FinishPlan::texel`.
const FINISH: &str = r#"
struct Fin {
  p: vec4<i32>,
  is: vec4<i32>,
  t0: vec4<f32>, t1: vec4<f32>,
  m0: vec4<f32>, m1: vec4<f32>,
  b0: vec4<f32>, b1: vec4<f32>,
  round: vec4<f32>,
  around: vec4<f32>,
  key: vec4<i32>,
  near: vec4<f32>,
  back: vec4<i32>,
  g0: vec4<i32>, g1: vec4<i32>, g2: vec4<i32>,
  curve: array<vec4<i32>, 64>,
};
@group(0) @binding(0) var<uniform> u: Fin;
@group(0) @binding(1) var tp: texture_2d<u32>;
@group(0) @binding(2) var tm: texture_2d<u32>;
@group(0) @binding(3) var tb: texture_2d<u32>;

fn there(m0: vec4<f32>, m1: vec4<f32>, x: i32, y: i32) -> vec4<i32> {
  let px = f32(x) + 0.5;
  let py = f32(y) + 0.5;
  let uu = m0.x * px + m0.z * py + m1.x;
  let vv = m0.y * px + m0.w * py + m1.y;
  let fx = i32(floor(uu * 256.0 + 0.5)) - 128;
  let fy = i32(floor(vv * 256.0 + 0.5)) - 128;
  return vec4<i32>(fx >> 8u, fy >> 8u, fx & 255, fy & 255);
}

fn mix4(a: vec3<i32>, b: vec3<i32>, c: vec3<i32>, d: vec3<i32>, w: vec4<i32>) -> vec3<i32> {
  let top = a * (256 - w.z) + b * w.z;
  let bot = c * (256 - w.z) + d * w.z;
  return (top * (256 - w.w) + bot * w.w + vec3<i32>(32768)) >> vec3<u32>(16u);
}

fn pre(x: i32, y: i32) -> vec3<i32> {
  let at = clamp(vec2<i32>(x, y), vec2<i32>(0), u.p.xy - vec2<i32>(1));
  return vec3<i32>(textureLoad(tp, at, 0).rgb);
}

fn mask(x: i32, y: i32) -> vec3<i32> {
  let at = clamp(vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(textureDimensions(tm)) - vec2<i32>(1));
  return vec3<i32>(i32(textureLoad(tm, at, 0).r));
}

fn behind(x: i32, y: i32) -> vec3<i32> {
  let at = clamp(vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(textureDimensions(tb)) - vec2<i32>(1));
  return vec3<i32>(textureLoad(tb, at, 0).rgb);
}

fn chroma(v: vec3<i32>) -> vec2<i32> {
  return vec2<i32>(
    (-7509 * v.r - 25259 * v.g + 32768 * v.b + 32768) >> 16u,
    (32768 * v.r - 29763 * v.g - 3005 * v.b + 32768) >> 16u);
}

fn mix256(a: vec3<i32>, b: vec3<i32>, w: i32) -> vec3<i32> {
  return (a * w + b * (256 - w) + vec3<i32>(128)) >> vec3<u32>(8u);
}

fn sdf(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
  let qx = abs(px) - hw + r;
  let qy = abs(py) - hh + r;
  let mx = max(qx, 0.0);
  let my = max(qy, 0.0);
  return sqrt(mx * mx + my * my) + min(max(qx, qy), 0.0) - r;
}

fn curve(v: i32) -> i32 {
  let i = clamp(v, 0, 255);
  return u.curve[i >> 2u][i & 3];
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<u32> {
  let x = i32(pos.x);
  let y = i32(pos.y);
  var v = vec3<i32>(0);
  if (u.is.x == 0) {
    v = pre(x, y);
  } else {
    let t = there(u.t0, u.t1, x, y);
    v = mix4(pre(t.x, t.y), pre(t.x + 1, t.y), pre(t.x, t.y + 1), pre(t.x + 1, t.y + 1), t);
  }
  var keep = 256;
  if (u.is.y == 1) {
    let c = chroma(v) - u.key.xy;
    let t = clamp((sqrt(f32(c.x * c.x + c.y * c.y)) - u.near.x) * u.near.y, 0.0, 1.0);
    keep = i32(floor(t * 256.0 + 0.5));
    let own = vec3<i32>(0, 1, 2) == vec3<i32>(u.key.z);
    let others = select(v, vec3<i32>(0), own);
    let most = vec3<i32>(max(max(others.r, others.g), others.b));
    let over = select(vec3<i32>(0), max(v - most, vec3<i32>(0)), own);
    v = v - ((over * u.key.w + vec3<i32>(128)) >> vec3<u32>(8u));
  }
  if (u.is.y == 2) {
    let t = there(u.m0, u.m1, x, y);
    let m = mix4(mask(t.x, t.y), mask(t.x + 1, t.y), mask(t.x, t.y + 1), mask(t.x + 1, t.y + 1), t).x;
    keep = m + (m >> 7u);
  }
  if (u.is.w != 0) {
    let r = (u.g0.x * v.r + u.g0.y * v.g + u.g0.z * v.b + u.g0.w + 2048) >> 12u;
    let g = (u.g1.x * v.r + u.g1.y * v.g + u.g1.z * v.b + u.g1.w + 2048) >> 12u;
    let b = (u.g2.x * v.r + u.g2.y * v.g + u.g2.z * v.b + u.g2.w + 2048) >> 12u;
    v = vec3<i32>(curve(r), curve(g), curve(b));
  }
  var a = 255;
  if (keep < 256) {
    if (u.is.z == 0) {
      v = mix256(v, vec3<i32>(0), keep);
      a = (255 * keep + 128) >> 8u;
    } else {
      var back = u.back.rgb;
      if (u.is.z == 2) {
        let t = there(u.b0, u.b1, x, y);
        back = mix4(behind(t.x, t.y), behind(t.x + 1, t.y), behind(t.x, t.y + 1), behind(t.x + 1, t.y + 1), t);
      }
      v = mix256(v, back, keep);
    }
  }
  if (u.p.z > 0) {
    let fx = (f32(2 * x + 1) - u.around.x) / u.around.z;
    let fy = (f32(2 * y + 1) - u.around.y) / u.around.w;
    let t = clamp((fx * fx + fy * fy - 0.3) / 1.7, 0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    v = mix256(v, vec3<i32>(0), 256 - i32(floor(s * f32(u.p.z) * 0.9 + 0.5)));
  }
  if (u.p.w != 0) {
    let px = (f32(x) + 0.5) * u.round.x - u.round.z;
    let py = (f32(y) + 0.5) * u.round.y - u.round.w;
    let d = sdf(px, py, u.round.z, u.round.w, u.near.z) / max(u.round.x, u.round.y);
    let k = i32(floor(clamp(0.5 - d, 0.0, 1.0) * 256.0 + 0.5));
    v = mix256(v, vec3<i32>(0), k);
    a = (a * k + 128) >> 8u;
  }
  return vec4<u32>(vec3<u32>(v), u32(a));
}
"#;

/// The size of `Fin`.
const FINISH_BYTES: usize = (16 + 64) * 16;

const UINT4: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Uint;
const SAMPLED: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING;
const COPIED: wgpu::TextureUsages = wgpu::TextureUsages::COPY_DST;
const DRAWN: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT;

pub(crate) struct Pipelines {
    prefilter: wgpu::RenderPipeline,
    redact: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Pipelines {
        let one = |label, code| pipeline(device, label, code, "fs", &[uint_target(UINT4)]);
        Pipelines {
            prefilter: one("sc_render prefilter", PREFILTER),
            redact: one("sc_render redact", REDACT),
            finish: one("sc_render finish", FINISH),
        }
    }
}

/// How a stage gets at a frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// Copied to the GPU once and kept while the same frame is drawn again.
    Kept,
    /// Where it is when it is an IOSurface, else copied, and let go after the picture.
    InPlace,
}

pub(crate) struct Stage {
    read: Read,
    y: Option<Tex>,
    uv: Option<Tex>,
    imported: Option<(Tex, Tex)>,
    last: Option<(FrameBuffer, bool)>,
    pre: Option<Tex>,
    red: Option<Tex>,
    fin: Option<Tex>,
    mask: Option<Tex>,
    back: Option<Tex>,
    back_key: Option<u64>,
    pre_ubuf: wgpu::Buffer,
    red_ubuf: wgpu::Buffer,
    fin_ubuf: wgpu::Buffer,
}

/// What every stage draws with.
pub(crate) struct Ctx<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub pipelines: &'a Pipelines,
    pub max_dim: u32,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub cv_cache: Option<&'a crate::iosurface::TextureCache>,
}

impl Ctx<'_> {
    pub(crate) fn bind(
        &self,
        pipeline: &wgpu::RenderPipeline,
        ubuf: &wgpu::Buffer,
        views: &[&wgpu::TextureView],
    ) -> wgpu::BindGroup {
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }];
        entries.extend(
            views
                .iter()
                .zip(1..)
                .map(|(v, binding)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(v),
                }),
        );
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        })
    }

    fn write(&self, tex: &Tex, data: &[u8], stride: usize, row: usize, size: SizePx) {
        self.queue.write_texture(
            tex.tex.as_image_copy(),
            &data[..stride * (size.h as usize - 1) + row],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride as u32),
                rows_per_image: Some(size.h),
            },
            extent(size.w, size.h),
        );
    }
}

impl Stage {
    pub(crate) fn new(device: &wgpu::Device, read: Read) -> Stage {
        let ubuf = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sc_render stage uniforms"),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Stage {
            read,
            y: None,
            uv: None,
            imported: None,
            last: None,
            pre: None,
            red: None,
            fin: None,
            mask: None,
            back: None,
            back_key: None,
            pre_ubuf: ubuf(6 * 16),
            red_ubuf: ubuf(16 + 2 * 16 * crate::MAX_REDACTIONS as u64),
            fin_ubuf: ubuf(FINISH_BYTES as u64),
        }
    }

    /// Lets go of a frame read in place; `true` when there was one.
    pub(crate) fn release(&mut self) -> bool {
        self.imported.take().is_some()
    }

    pub(crate) fn in_place(&self) -> bool {
        self.imported.is_some()
    }

    /// Puts `frame` where the shaders read it and plans its layer: `plan` gets the size and range
    /// of what they will read and `src` in it. With `part`, `src` is in the frame as recorded and
    /// only that part is copied.
    pub(crate) fn load<P>(
        &mut self,
        ctx: &Ctx<'_>,
        frame: &FrameBuffer,
        src: RectPx,
        part: bool,
        plan: impl Fn(SizePx, bool, RectPx) -> Result<Option<P>>,
    ) -> Result<Option<P>> {
        self.imported = None;
        let size = frame.0.size();
        if let Some((_, full_range)) = self
            .last
            .as_ref()
            .filter(|(f, _)| Arc::ptr_eq(&f.0, &frame.0) && self.y.is_some())
        {
            return plan(size, *full_range, src);
        }
        self.last = None;
        maths::check_size("frame", size)?;
        if size.w > ctx.max_dim || size.h > ctx.max_dim {
            return Err(Error::Other(format!(
                "sc_render: frame {}x{} exceeds the adapter's {} px texture limit",
                size.w, size.h, ctx.max_dim
            )));
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if self.read == Read::InPlace
            && let (Some(cache), Some(pb)) = (ctx.cv_cache, frame.0.cv_pixel_buffer())
            // SAFETY: `frame` owns the pixel buffer and outlives this render.
            && let Some(planes) = unsafe { cache.import(ctx.device, pb, size) }
        {
            let planned = plan(size, planes.full_range, src)?;
            if planned.is_some() {
                let tex = |tex: wgpu::Texture| Tex {
                    view: tex.create_view(&Default::default()),
                    tex,
                };
                self.imported = Some((tex(planes.y), tex(planes.uv)));
            }
            return Ok(planned);
        }
        let mut result: Result<(Option<P>, bool)> = Ok((None, false));
        frame.0.with_nv12(&mut |view| {
            result = (|| {
                check_view(&view)?;
                let (shown, src) = if part {
                    crop_to_source(&view, src)
                } else {
                    (view, src)
                };
                let planned = plan(shown.size, shown.full_range, src)?;
                if planned.is_some() {
                    self.upload(ctx, &shown)?;
                }
                Ok((planned, shown.full_range))
            })();
        })?;
        let (planned, full_range) = result?;
        if planned.is_some() && self.read == Read::Kept {
            self.last = Some((frame.clone(), full_range));
        }
        Ok(planned)
    }

    fn upload(&mut self, ctx: &Ctx<'_>, view: &Nv12View<'_>) -> Result<()> {
        let (w, h) = (view.size.w, view.size.h);
        let half = SizePx {
            w: w.div_ceil(2),
            h: h.div_ceil(2),
        };
        let (r8, rg8) = (wgpu::TextureFormat::R8Uint, wgpu::TextureFormat::Rg8Uint);
        let usage = SAMPLED | COPIED;
        ensure_tex(ctx.device, &mut self.y, "sc_render y", (w, h), r8, usage);
        ensure_tex(
            ctx.device,
            &mut self.uv,
            "sc_render uv",
            (half.w, half.h),
            rg8,
            usage,
        );
        ctx.write(
            tex_of(&self.y)?,
            view.y,
            view.y_stride,
            w as usize,
            view.size,
        );
        ctx.write(
            tex_of(&self.uv)?,
            view.uv,
            view.uv_stride,
            2 * half.w as usize,
            half,
        );
        Ok(())
    }

    /// The loaded frame's texels, ready to be placed by a plan with `plan` in it.
    pub(crate) fn encode(
        &mut self,
        ctx: &Ctx<'_>,
        enc: &mut wgpu::CommandEncoder,
        plan: &ScreenPlan,
        rects: &[RedactRect],
        finish: Option<&FinishPlan<'_>>,
    ) -> Result<&Tex> {
        let c = maths::coeffs(plan.full_range);
        let [sx, sy, sw, sh] = plan.src;
        let [kx, ky] = plan.k;
        let [ax, bx, ox, ay, by, oy] = plan.turn;
        let size = (plan.p[0] as u32, plan.p[1] as u32);
        ctx.queue.write_buffer(
            &self.pre_ubuf,
            0,
            &i32s(&[
                sx, sy, sw, sh, kx, ky, 0, 0, c.y_mul, c.y_off, c.rv, c.gu, c.gv, c.bu, 0, 0, ax,
                bx, ox, 0, ay, by, oy, 0,
            ]),
        );
        let usage = DRAWN | SAMPLED;
        let label = "sc_render prefiltered";
        ensure_tex(ctx.device, &mut self.pre, label, size, UINT4, usage);
        let (y, uv) = match &self.imported {
            Some((y, uv)) => (y, uv),
            None => (tex_of(&self.y)?, tex_of(&self.uv)?),
        };
        let bind = ctx.bind(
            &ctx.pipelines.prefilter,
            &self.pre_ubuf,
            &[&y.view, &uv.view],
        );
        draw(enc, &ctx.pipelines.prefilter, &bind, tex_of(&self.pre)?);
        if !rects.is_empty() {
            let label = "sc_render redacted";
            ensure_tex(ctx.device, &mut self.red, label, size, UINT4, usage);
            ctx.queue
                .write_buffer(&self.red_ubuf, 0, &i32s(&redact_uniforms(rects)));
            let view = &tex_of(&self.pre)?.view;
            let bind = ctx.bind(&ctx.pipelines.redact, &self.red_ubuf, &[view]);
            draw(enc, &ctx.pipelines.redact, &bind, tex_of(&self.red)?);
        }
        if let Some(f) = finish {
            let label = "sc_render finished";
            ensure_tex(ctx.device, &mut self.fin, label, size, UINT4, usage);
            self.finish_inputs(ctx, f)?;
            let from = tex_of(if rects.is_empty() {
                &self.pre
            } else {
                &self.red
            })?;
            let bind = ctx.bind(
                &ctx.pipelines.finish,
                &self.fin_ubuf,
                &[
                    &from.view,
                    &tex_of(&self.mask)?.view,
                    &tex_of(&self.back)?.view,
                ],
            );
            draw(enc, &ctx.pipelines.finish, &bind, tex_of(&self.fin)?);
        }
        tex_of(if finish.is_some() {
            &self.fin
        } else if rects.is_empty() {
            &self.pre
        } else {
            &self.red
        })
    }

    fn finish_inputs(&mut self, ctx: &Ctx<'_>, f: &FinishPlan<'_>) -> Result<()> {
        let r8 = wgpu::TextureFormat::R8Uint;
        let mask = match &f.key {
            Some(Key::Mask(m)) => Some(*m),
            _ => None,
        };
        let size = mask.map_or((1, 1), |m| (m.size.w, m.size.h));
        let label = "sc_render mask";
        ensure_tex(
            ctx.device,
            &mut self.mask,
            label,
            size,
            r8,
            SAMPLED | COPIED,
        );
        if let Some(m) = mask {
            let row = m.size.w as usize;
            if m.stride < row || m.data.len() < m.stride * (m.size.h as usize - 1) + row {
                return Err(Error::Other("sc_render: a mask with short rows".into()));
            }
            ctx.write(tex_of(&self.mask)?, &m.data, m.stride, row, m.size);
        }
        let (image, key) = match &f.behind {
            Behind::Picture { image, key } => (Some(*image), Some(*key)),
            Behind::Frame(image) => (Some(*image), None),
            _ => (None, None),
        };
        let size = image.map_or((1, 1), |i| (i.size.w, i.size.h));
        let kept = key.is_some()
            && self.back_key == key
            && (self.back.as_ref()).is_some_and(|t| (t.tex.width(), t.tex.height()) == size);
        if !kept {
            let label = "sc_render behind";
            ensure_tex(
                ctx.device,
                &mut self.back,
                label,
                size,
                UINT4,
                SAMPLED | COPIED,
            );
            if let Some(i) = image {
                let row = i.size.w as usize * 4;
                ctx.write(tex_of(&self.back)?, &i.data, i.stride, row, i.size);
            }
            self.back_key = key;
        }
        ctx.queue
            .write_buffer(&self.fin_ubuf, 0, &finish_uniforms(f));
        Ok(())
    }
}

fn draw(
    enc: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    to: &Tex,
) {
    let mut p = pass(enc, &[&to.view], false);
    p.set_pipeline(pipeline);
    p.set_bind_group(0, bind, &[]);
    p.draw(0..3, 0..1);
}

fn redact_uniforms(rects: &[RedactRect]) -> Vec<i32> {
    let mut u = vec![rects.len() as i32, 0, 0, 0];
    let mut cells = Vec::new();
    for i in 0..crate::MAX_REDACTIONS {
        let rr = rects
            .get(i)
            .copied()
            .unwrap_or(RedactRect { r: [0; 4], cell: 0 });
        u.extend_from_slice(&rr.r);
        cells.extend_from_slice(&[rr.cell, 0, 0, 0]);
    }
    u.extend(cells);
    u
}

fn finish_uniforms(f: &FinishPlan<'_>) -> Vec<u8> {
    let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_ne_bytes()).collect() };
    let map = |m: &[f32; 6]| f32s(&[m[0], m[1], m[2], m[3], m[4], m[5], 0.0, 0.0]);
    let (key_kind, key, near) = match &f.key {
        None => (0, [0; 4], [0.0; 2]),
        Some(Key::Color {
            cb,
            cr,
            near,
            per,
            channel,
            spill,
        }) => (1, [*cb, *cr, *channel, *spill], [*near, *per]),
        Some(Key::Mask(_)) => (2, [0; 4], [0.0; 2]),
    };
    let (back_kind, color) = match &f.behind {
        Behind::Nothing => (0, [0; 3]),
        Behind::Color(c) => (1, c.map(i32::from)),
        Behind::Picture { .. } | Behind::Frame(_) => (2, [0; 3]),
    };
    let [kx, ky, hw, hh, r] = f.round.unwrap_or_default();
    let vignette = f.grade.as_ref().map_or(0, |g| g.vignette);
    let mut u = i32s(&[f.p[0], f.p[1], vignette, i32::from(f.round.is_some())]);
    u.extend(i32s(&[
        i32::from(f.turn.is_some()),
        key_kind,
        back_kind,
        i32::from(f.grade.is_some()),
    ]));
    u.extend(map(&f.turn.unwrap_or_default()));
    u.extend(map(&f.mask_map));
    u.extend(map(&f.behind_map));
    u.extend(f32s(&[kx, ky, hw, hh]));
    u.extend(f32s(&f.vignette_at));
    u.extend(i32s(&key));
    u.extend(f32s(&[near[0], near[1], r, 0.0]));
    u.extend(i32s(&[color[0], color[1], color[2], 0]));
    match &f.grade {
        Some(g) => {
            g.matrix.iter().for_each(|row| u.extend(i32s(row)));
            u.extend(i32s(&g.curve));
        }
        None => u.resize(FINISH_BYTES, 0),
    }
    u
}

/// The part of `view` that `src` reads, on even pixels so chroma stays aligned, and `src`
/// relative to it.
fn crop_to_source<'v>(view: &Nv12View<'v>, src: RectPx) -> (Nv12View<'v>, RectPx) {
    let (fw, fh) = (view.size.w as i64, view.size.h as i64);
    let x0 = (i64::from(src.x).clamp(0, fw) & !1) as usize;
    let y0 = (i64::from(src.y).clamp(0, fh) & !1) as usize;
    let x1 = ((i64::from(src.x) + i64::from(src.w) + 1) & !1).clamp(x0 as i64, fw) as usize;
    let y1 = ((i64::from(src.y) + i64::from(src.h) + 1) & !1).clamp(y0 as i64, fh) as usize;
    if x1 <= x0 || y1 <= y0 {
        return (*view, src);
    }
    let sub = Nv12View {
        size: SizePx {
            w: (x1 - x0) as u32,
            h: (y1 - y0) as u32,
        },
        y: &view.y[y0 * view.y_stride + x0..],
        y_stride: view.y_stride,
        uv: &view.uv[(y0 / 2) * view.uv_stride + x0..],
        uv_stride: view.uv_stride,
        full_range: view.full_range,
    };
    let local = RectPx {
        x: src.x - x0 as i32,
        y: src.y - y0 as i32,
        ..src
    };
    (sub, local)
}
