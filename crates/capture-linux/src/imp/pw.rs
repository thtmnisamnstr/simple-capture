//! A PipeWire video stream on a portal remote: shared-memory BGRx/RGBx frames converted to NV12
//! at the size the stream started with (letterboxed when a window is resized).

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use pipewire as pw;
use pw::spa;
use pw::spa::pod::Pod;
use sc_core::image::RgbaImage;
use sc_geometry::SizePx;
use sc_platform::{
    Error, FrameBuffer, FrameSink, Result, ScreenStream, SourceEvent, StreamTag, VideoFrame,
    WindowId,
};
use sc_tracks::nv12::{PackedOrder, fit_packed, packed_to_nv12_par};

use super::sys::host_now;

/// The rate probe and snapshot streams ask for; they keep one frame at a time.
const SNAP_FPS: u32 = 30;

struct Format {
    size: SizePx,
    order: Option<PackedOrder>,
}

/// A read-only mapping of `size` bytes at `offset` in a shared-memory fd.
struct ReadMap {
    base: *mut libc::c_void,
    len: usize,
    start: usize,
    size: usize,
}

impl ReadMap {
    fn new(fd: i64, offset: u32, size: u32) -> Option<Self> {
        let fd = i32::try_from(fd).ok().filter(|fd| *fd >= 0)?;
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let offset = offset as usize;
        let size = size as usize;
        if size == 0 {
            return None;
        }
        let aligned = offset - offset % page.max(1);
        let start = offset - aligned;
        let len = start.checked_add(size)?;
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                libc::off_t::try_from(aligned).ok()?,
            )
        };
        (base != libc::MAP_FAILED).then_some(Self {
            base,
            len,
            start,
            size,
        })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `base..base + len` stays mapped readable until Drop, and start + size == len.
        unsafe { std::slice::from_raw_parts(self.base.cast::<u8>().add(self.start), self.size) }
    }
}

impl Drop for ReadMap {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base, self.len) };
    }
}

fn order_of(f: spa::param::video::VideoFormat) -> Option<PackedOrder> {
    use spa::param::video::VideoFormat as F;
    match f {
        F::BGRx | F::BGRA => Some(PackedOrder::Bgra),
        F::RGBx | F::RGBA => Some(PackedOrder::Rgba),
        _ => None,
    }
}

/// The size and pixel format a stream negotiated, from its `param_changed` callback.
fn negotiated(id: u32, param: Option<&Pod>) -> Option<spa::param::video::VideoInfoRaw> {
    if id != spa::param::ParamType::Format.as_raw() {
        return None;
    }
    let mut info = spa::param::video::VideoInfoRaw::default();
    info.parse(param?).ok()?;
    Some(info)
}

fn size_of(info: &spa::param::video::VideoInfoRaw) -> SizePx {
    SizePx {
        w: info.size().width,
        h: info.size().height,
    }
}

fn new_stream(
    core: &pw::core::CoreRc,
    name: &str,
) -> std::result::Result<pw::stream::StreamRc, String> {
    pw::stream::StreamRc::new(core.clone(), name, video_props())
        .map_err(|e| format!("PipeWire stream: {e}"))
}

/// Raw video the way the compositors send it. `fps` caps the producer's rate (`maxFramerate`, as
/// Chromium asks for it): GNOME and KDE otherwise send every refresh, and copying frames the
/// stream would drop costs the compositor a readback each.
fn meta_param(kind: spa::sys::spa_meta_type, size: spa::pod::Value) -> Option<Vec<u8>> {
    use spa::pod::{Object, Property, PropertyFlags, Value};
    let property = |key, value| Property {
        key,
        flags: PropertyFlags::empty(),
        value,
    };
    let obj = Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamMeta,
        id: spa::sys::SPA_PARAM_Meta,
        properties: vec![
            property(
                spa::sys::SPA_PARAM_META_type,
                Value::Id(spa::utils::Id(kind)),
            ),
            property(spa::sys::SPA_PARAM_META_size, size),
        ],
    };
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &Value::Object(obj),
    )
    .map(|(c, _)| c.into_inner())
    .ok()
}

/// Room for a pointer `side` pixels big beside the picture.
fn pointer_room(side: usize) -> i32 {
    let headers = std::mem::size_of::<spa::sys::spa_meta_cursor>()
        + std::mem::size_of::<spa::sys::spa_meta_bitmap>();
    (headers + side * side * 4) as i32
}

/// Asks the producer to say where the picture is in each buffer (`SPA_META_VideoCrop`). GNOME
/// sends a window inside a buffer as big as the window may grow, the window in its top-left
/// corner and the rest empty; only the crop region says which part is the window. With `pointer`,
/// asks for the pointer beside it too.
fn request_metas(stream: &pw::stream::Stream, pointer: bool) {
    use spa::pod::{ChoiceValue, Value};
    use spa::utils::{Choice, ChoiceEnum, ChoiceFlags};
    let crop = std::mem::size_of::<spa::sys::spa_meta_region>() as i32;
    let mut params = vec![meta_param(spa::sys::SPA_META_VideoCrop, Value::Int(crop))];
    if pointer {
        let size = Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: pointer_room(64),
                min: pointer_room(1),
                max: pointer_room(1024),
            },
        );
        let size = Value::Choice(ChoiceValue::Int(size));
        params.push(meta_param(spa::sys::SPA_META_Cursor, size));
    }
    let bytes: Vec<Vec<u8>> = params.into_iter().flatten().collect();
    let mut pods: Vec<&Pod> = bytes.iter().filter_map(|b| Pod::from_bytes(b)).collect();
    if let Err(e) = stream.update_params(&mut pods) {
        tracing::warn!("PipeWire buffer metadata: {e}");
    }
}

/// The part of a `size` buffer that holds the picture: its crop region when the producer sent
/// a valid one, else all of it.
fn content_of(buffer: &pw::buffer::Buffer<'_>, size: SizePx) -> (u32, u32, SizePx) {
    let whole = (0, 0, size);
    let Some(crop) = buffer.find_meta::<spa::buffer::meta::MetaVideoCrop>() else {
        return whole;
    };
    let r = crop.meta_region();
    let (pos, dim) = (r.position(), r.size());
    let (Ok(x), Ok(y)) = (u32::try_from(pos.x), u32::try_from(pos.y)) else {
        return whole;
    };
    if dim.width < 2
        || dim.height < 2
        || x.saturating_add(dim.width) > size.w
        || y.saturating_add(dim.height) > size.h
    {
        return whole;
    }
    (
        x,
        y,
        SizePx {
            w: dim.width,
            h: dim.height,
        },
    )
}

fn format_params(fps: u32) -> std::result::Result<Vec<u8>, String> {
    use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
    use spa::param::video::VideoFormat;
    let obj = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        spa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        spa::pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA
        ),
        spa::pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: 1920,
                height: 1080
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: 8192,
                height: 8192
            }
        ),
        spa::pod::property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 30, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction { num: 240, denom: 1 }
        ),
        spa::pod::property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: fps, denom: 1 },
            spa::utils::Fraction { num: 1, denom: 1 },
            spa::utils::Fraction { num: fps, denom: 1 }
        ),
    );
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(obj),
    )
    .map(|(c, _)| c.into_inner())
    .map_err(|e| format!("{e:?}"))
}

pub struct PwStream {
    tag: StreamTag,
    id: u64,
    conn: Arc<Connection>,
}

impl ScreenStream for PwStream {
    fn tag(&self) -> StreamTag {
        self.tag
    }

    fn update_exclusions(&self, _exclude: &[WindowId]) -> Result<()> {
        Ok(())
    }

    fn stop(self: Box<Self>) -> Result<()> {
        drop(self);
        Ok(())
    }
}

impl Drop for PwStream {
    fn drop(&mut self) {
        self.conn.stop(self.id);
        super::cursor::end(self.tag);
    }
}

type Reply = mpsc::Sender<std::result::Result<(), String>>;

/// A screen stream to start.
struct Ask {
    node: u32,
    tag: StreamTag,
    out: SizePx,
    fps: u32,
    /// The pointer comes beside the picture.
    pointer: bool,
    sink: Arc<dyn FrameSink>,
}

enum Cmd {
    Probe {
        node: u32,
        reply: mpsc::Sender<SizePx>,
    },
    Start {
        id: u64,
        ask: Ask,
        reply: Reply,
    },
    Stop {
        id: u64,
        reply: mpsc::Sender<()>,
    },
    Snap(SnapReq),
    Quit,
}

struct SnapReq {
    node: u32,
    max: SizePx,
    reply: mpsc::Sender<RgbaImage>,
}

type Snaps = Rc<RefCell<Vec<SnapReq>>>;

/// One PipeWire connection, on its own thread, that screen streams start and stop on. A portal
/// pick keeps one for as long as it lives: opening a portal remote can stall
/// xdg-desktop-portal for 25 s at a time (its new PipeWire context asks the portal's own
/// Realtime interface while the portal waits for it), so a pick asks for one remote only.
pub struct Connection {
    cmds: pw::channel::Sender<Cmd>,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Connection {
    /// Connects through a portal remote, or to the user's own daemon with None.
    pub fn open(fd: Option<OwnedFd>) -> Result<Arc<Connection>> {
        let (cmds, rx) = pw::channel::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let alive = Arc::new(AtomicBool::new(true));
        let thread = std::thread::Builder::new()
            .name("pipewire-remote".into())
            .spawn({
                let alive = alive.clone();
                move || serve(fd, rx, ready_tx, alive)
            })?;
        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Arc::new(Connection {
                cmds,
                next: AtomicU64::new(1),
                alive,
                thread: Mutex::new(Some(thread)),
            })),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(Error::Other(e))
            }
            Err(_) => {
                let _ = cmds.send(Cmd::Quit);
                Err(Error::Timeout("PipeWire did not answer".into()))
            }
        }
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// The size the node's stream negotiates: the source's real pixels (the portal reports the
    /// logical size, which on a scaled screen is smaller than what the compositor sends).
    pub fn probe(&self, node: u32) -> Option<SizePx> {
        let (reply, rx) = mpsc::channel();
        self.cmds.send(Cmd::Probe { node, reply }).ok()?;
        let size = rx.recv_timeout(Duration::from_secs(2)).ok()?;
        (size.w >= 2 && size.h >= 2).then_some(SizePx {
            w: size.w & !1,
            h: size.h & !1,
        })
    }

    pub fn start(
        self: &Arc<Self>,
        node: u32,
        tag: StreamTag,
        out: SizePx,
        fps: u32,
        pointer: bool,
        sink: Arc<dyn FrameSink>,
    ) -> Result<PwStream> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (reply, rx) = mpsc::channel();
        if pointer {
            super::cursor::begin(tag, node, out);
        }
        self.cmds
            .send(Cmd::Start {
                id,
                ask: Ask {
                    node,
                    tag,
                    out,
                    fps,
                    pointer,
                    sink,
                },
                reply,
            })
            .map_err(|_| Error::Other("the PipeWire connection is closed".into()))?;
        let started = match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(PwStream {
                tag,
                id,
                conn: self.clone(),
            }),
            Ok(Err(e)) => Err(Error::Other(e)),
            Err(_) => Err(Error::Timeout("the PipeWire stream did not start".into())),
        };
        if started.is_err() {
            super::cursor::end(tag);
        }
        started
    }

    /// One frame of `node`, fitted inside `max`. A recording stream on the node answers with its
    /// own next frame; otherwise a snapshot stream wakes for one frame and pauses again.
    pub fn snapshot(&self, node: u32, max: SizePx) -> Result<RgbaImage> {
        let (reply, rx) = mpsc::channel();
        self.cmds
            .send(Cmd::Snap(SnapReq { node, max, reply }))
            .map_err(|_| Error::Other("the PipeWire connection is closed".into()))?;
        rx.recv_timeout(Duration::from_secs(3))
            .map_err(|_| Error::Timeout("no frame for the snapshot".into()))
    }

    fn stop(&self, id: u64) {
        let (reply, rx) = mpsc::channel();
        if self.cmds.send(Cmd::Stop { id, reply }).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.cmds.send(Cmd::Quit);
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(t) = thread
            && t.thread().id() != std::thread::current().id()
        {
            let _ = t.join();
        }
    }
}

type Live = (pw::stream::StreamRc, pw::stream::StreamListener<Format>);
type Probe = (pw::stream::StreamRc, pw::stream::StreamListener<SizePx>);

fn serve(
    fd: Option<OwnedFd>,
    rx: pw::channel::Receiver<Cmd>,
    ready: Reply,
    alive: Arc<AtomicBool>,
) {
    let fail = |e: String| {
        let _ = ready.send(Err(e));
    };
    pw::init();
    let Ok(mainloop) = pw::main_loop::MainLoopRc::new(None) else {
        return fail("PipeWire main loop".into());
    };
    let Ok(context) = pw::context::ContextRc::new(&mainloop, None) else {
        return fail("PipeWire context".into());
    };
    let connected = match fd {
        Some(fd) => context.connect_fd_rc(fd, None),
        None => context.connect_rc(None),
    };
    let core = match connected {
        Ok(c) => c,
        Err(e) => return fail(format!("PipeWire remote: {e}")),
    };
    let _core_listener = core
        .add_listener_local()
        .error({
            let alive = alive.clone();
            move |id, _seq, res, message| {
                if id == pw::core::PW_ID_CORE {
                    tracing::warn!(res, "PipeWire connection: {message}");
                    alive.store(false, Ordering::SeqCst);
                }
            }
        })
        .register();
    let streams: Rc<RefCell<HashMap<u64, (u32, Live)>>> = Rc::default();
    let probes: Rc<RefCell<Vec<Probe>>> = Rc::default();
    let snaps: Snaps = Rc::default();
    let snap_streams: Rc<RefCell<HashMap<u32, Live>>> = Rc::default();
    let _attached = rx.attach(mainloop.loop_(), {
        let (mainloop, core) = (mainloop.clone(), core.clone());
        move |cmd| match cmd {
            Cmd::Start { id, ask, reply } => {
                let node = ask.node;
                probes.borrow_mut().clear();
                disconnect_all(&mut snap_streams.borrow_mut());
                match screen_stream(&core, ask, snaps.clone()) {
                    Ok(live) => {
                        streams.borrow_mut().insert(id, (node, live));
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Cmd::Stop { id, reply } => {
                if let Some((_, (stream, listener))) = streams.borrow_mut().remove(&id) {
                    let _ = stream.disconnect();
                    drop(listener);
                }
                let _ = reply.send(());
            }
            Cmd::Probe { node, reply } => {
                probes.borrow_mut().clear();
                match probe_stream(&core, node, reply) {
                    Ok(p) => probes.borrow_mut().push(p),
                    Err(e) => tracing::warn!("PipeWire probe: {e}"),
                }
            }
            Cmd::Snap(req) => {
                let node = req.node;
                snaps.borrow_mut().push(req);
                if streams.borrow().values().any(|(n, _)| *n == node) {
                    return;
                }
                if let Some((stream, _)) = snap_streams.borrow().get(&node) {
                    let _ = stream.set_active(true);
                    return;
                }
                match snap_stream(&core, node, snaps.clone()) {
                    Ok(s) => {
                        snap_streams.borrow_mut().insert(node, s);
                    }
                    Err(e) => {
                        tracing::warn!("PipeWire snapshot: {e}");
                        snaps.borrow_mut().retain(|r| r.node != node);
                    }
                }
            }
            Cmd::Quit => {
                probes.borrow_mut().clear();
                disconnect_all(&mut snap_streams.borrow_mut());
                for (_, (_, (stream, _))) in streams.borrow_mut().drain() {
                    let _ = stream.disconnect();
                }
                mainloop.quit();
            }
        }
    });
    let _ = ready.send(Ok(()));
    mainloop.run();
    alive.store(false, Ordering::SeqCst);
}

fn disconnect_all(snap_streams: &mut HashMap<u32, Live>) {
    for (_, (stream, _)) in snap_streams.drain() {
        let _ = stream.disconnect();
    }
}

fn video_props() -> pw::properties::PropertiesBox {
    pw::properties::properties! {
        *pw::keys::MEDIA_TYPE => "Video",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Screen",
    }
}

fn connect(
    stream: &pw::stream::StreamRc,
    node: u32,
    fps: u32,
    flags: pw::stream::StreamFlags,
) -> std::result::Result<(), String> {
    let values = format_params(fps.clamp(1, 240)).map_err(|e| format!("PipeWire format: {e}"))?;
    let pod = Pod::from_bytes(&values).ok_or("PipeWire format pod")?;
    let mut params = [pod];
    stream
        .connect(spa::utils::Direction::Input, Some(node), flags, &mut params)
        .map_err(|e| format!("PipeWire connect: {e}"))
}

fn probe_stream(
    core: &pw::core::CoreRc,
    node: u32,
    reply: mpsc::Sender<SizePx>,
) -> std::result::Result<Probe, String> {
    let stream = new_stream(core, "simple-capture-probe")?;
    let listener = stream
        .add_local_listener_with_user_data(SizePx { w: 0, h: 0 })
        .param_changed(|stream, size, id, param| {
            if let Some(info) = negotiated(id, param) {
                *size = size_of(&info);
                request_metas(stream, false);
            }
        })
        .process(move |stream, size| {
            let Some(buffer) = stream.dequeue_buffer() else {
                return;
            };
            if size.w == 0 {
                return;
            }
            let (_, _, content) = content_of(&buffer, *size);
            drop(buffer);
            let _ = reply.send(content);
            let _ = stream.set_active(false);
        })
        .register()
        .map_err(|e| format!("PipeWire listener: {e}"))?;
    connect(
        &stream,
        node,
        SNAP_FPS,
        pw::stream::StreamFlags::AUTOCONNECT,
    )?;
    Ok((stream, listener))
}

fn screen_stream(
    core: &pw::core::CoreRc,
    ask: Ask,
    snaps: Snaps,
) -> std::result::Result<Live, String> {
    let Ask {
        node,
        tag,
        out,
        fps,
        pointer,
        sink,
    } = ask;
    let stream = new_stream(core, "simple-capture-screen")?;
    let min_interval = 1_000_000_000 / i64::from(fps.max(1)) * 3 / 4;
    let lost = sink.clone();
    let mut last_ns: Option<i64> = None;
    let listener = stream
        .add_local_listener_with_user_data(Format {
            size: out,
            order: None,
        })
        .state_changed(move |_, _, _, new| {
            if let pw::stream::StreamState::Error(e) = new {
                lost.on_event(SourceEvent::SourceLost {
                    stream: tag,
                    reason: format!("PipeWire: {e}"),
                });
            }
        })
        .param_changed(move |stream, f, id, param| {
            if let Some(info) = negotiated(id, param) {
                f.size = size_of(&info);
                f.order = order_of(info.format());
                request_metas(stream, pointer);
                tracing::info!(
                    w = f.size.w,
                    h = f.size.h,
                    format = ?info.format(),
                    max_fps = info.max_framerate().num,
                    out_w = out.w,
                    out_h = out.h,
                    "screen stream format"
                );
            }
        })
        .process(move |stream, f| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(order) = f.order else { return };
            let size = f.size;
            if pointer {
                let (x, y, picture) = content_of(&buffer, size);
                super::cursor::note(tag, (x, y), picture, out, buffer.find_meta());
            }
            if has_snap(&snaps, node) {
                with_packed(&mut buffer, size, |src, stride, content| {
                    answer_snaps(&snaps, node, src, stride, content, order);
                });
            }
            let now = host_now().0;
            if last_ns.is_some_and(|l| now - l < min_interval) {
                return;
            }
            let Some(nv12) = with_packed(&mut buffer, size, |src, stride, content| {
                if content == out {
                    packed_to_nv12_par(src, stride, out, order)
                } else {
                    let (fit, _) = fit_packed(src, stride, content, out);
                    packed_to_nv12_par(&fit, out.w as usize * 4, out, order)
                }
            }) else {
                return;
            };
            last_ns = Some(now);
            sink.on_screen(VideoFrame {
                stream: tag,
                pts: sc_platform::HostTime(now),
                size: out,
                content_rect_pt: None,
                content_scale: Some(1.0),
                buffer: FrameBuffer(Arc::new(nv12)),
            });
        })
        .register()
        .map_err(|e| format!("PipeWire listener: {e}"))?;
    connect(
        &stream,
        node,
        fps,
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
    )?;
    Ok((stream, listener))
}

/// Calls `f` with the picture's packed pixels (rows of `stride` bytes) and its size: the
/// buffer's crop region when there is one, else the whole `size` buffer. None when the buffer
/// holds no whole frame.
fn with_packed<R>(
    buffer: &mut pw::buffer::Buffer<'_>,
    size: SizePx,
    f: impl FnOnce(&[u8], usize, SizePx) -> R,
) -> Option<R> {
    let (cx, cy, content) = content_of(buffer, size);
    let datas = buffer.datas_mut();
    let d = datas.first_mut()?;
    // What a compositor sends when only the pointer moved has no picture in it.
    if d.chunk().size() == 0
        || d.chunk()
            .flags()
            .contains(spa::buffer::ChunkFlags::CORRUPTED)
    {
        return None;
    }
    let stride = d.chunk().stride().max(0) as usize;
    let offset = d.chunk().offset() as usize;
    // PipeWire maps a memfd with only the access its flags grant, and some producers
    // (xdg-desktop-portal-wlr) don't flag theirs readable: that mapping is PROT_NONE.
    let raw = d.as_raw();
    let own_map;
    let bytes: &[u8] = if d.type_() == spa::buffer::DataType::MemFd
        && raw.flags & spa::sys::SPA_DATA_FLAG_READABLE == 0
    {
        own_map = ReadMap::new(raw.fd, raw.mapoffset, raw.maxsize)?;
        own_map.bytes()
    } else {
        d.data()?
    };
    let stride = if stride == 0 {
        size.w as usize * 4
    } else {
        stride
    };
    if size.w == 0 || size.h == 0 || bytes.len() < offset + stride * size.h as usize {
        return None;
    }
    let start = offset + cy as usize * stride + cx as usize * 4;
    let end = start + stride * (content.h as usize - 1) + content.w as usize * 4;
    Some(f(&bytes[start..end], stride, content))
}

fn has_snap(snaps: &Snaps, node: u32) -> bool {
    snaps.borrow().iter().any(|r| r.node == node)
}

fn answer_snaps(
    snaps: &Snaps,
    node: u32,
    src: &[u8],
    stride: usize,
    size: SizePx,
    order: PackedOrder,
) {
    let mine: Vec<SnapReq> = {
        let mut all = snaps.borrow_mut();
        let (mine, rest) = all.drain(..).partition(|r| r.node == node);
        *all = rest;
        mine
    };
    for r in mine {
        let _ = r
            .reply
            .send(snapshot_image(src, stride, size, order, r.max));
    }
}

/// `src` fitted inside `max` (never enlarged), as opaque RGBA.
fn snapshot_image(
    src: &[u8],
    stride: usize,
    size: SizePx,
    order: PackedOrder,
    max: SizePx,
) -> RgbaImage {
    let k = (f64::from(max.w) / f64::from(size.w.max(1)))
        .min(f64::from(max.h) / f64::from(size.h.max(1)))
        .min(1.0);
    let out = SizePx {
        w: ((f64::from(size.w) * k).round() as u32).max(1),
        h: ((f64::from(size.h) * k).round() as u32).max(1),
    };
    let (mut data, _) = fit_packed(src, stride, size, out);
    for px in data.as_chunks_mut::<4>().0 {
        if matches!(order, PackedOrder::Bgra) {
            px.swap(0, 2);
        }
        px[3] = 255;
    }
    RgbaImage {
        size: out,
        stride: out.w as usize * 4,
        data,
    }
}

/// A stream that answers snapshot requests for `node` and pauses once none are left; a request
/// wakes it again.
fn snap_stream(
    core: &pw::core::CoreRc,
    node: u32,
    snaps: Snaps,
) -> std::result::Result<Live, String> {
    let stream = new_stream(core, "simple-capture-snapshot")?;
    let listener = stream
        .add_local_listener_with_user_data(Format {
            size: SizePx { w: 0, h: 0 },
            order: None,
        })
        .param_changed(|stream, f, id, param| {
            if let Some(info) = negotiated(id, param) {
                f.size = size_of(&info);
                f.order = order_of(info.format());
                request_metas(stream, false);
            }
        })
        .process(move |stream, f| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            if let Some(order) = f.order {
                let size = f.size;
                with_packed(&mut buffer, size, |src, stride, content| {
                    answer_snaps(&snaps, node, src, stride, content, order);
                });
            }
            drop(buffer);
            if !has_snap(&snaps, node) {
                let _ = stream.set_active(false);
            }
        })
        .register()
        .map_err(|e| format!("PipeWire listener: {e}"))?;
    connect(
        &stream,
        node,
        SNAP_FPS,
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
    )?;
    Ok((stream, listener))
}

/// A stream on a connection of its own (tests, diagnostics): `fd` is a portal remote, or None for
/// the user's daemon.
pub fn start(
    fd: Option<OwnedFd>,
    node: u32,
    tag: StreamTag,
    out: SizePx,
    fps: u32,
    sink: Arc<dyn FrameSink>,
) -> Result<PwStream> {
    Connection::open(fd)?.start(node, tag, out, fps, false, sink)
}

#[cfg(test)]
mod tests {
    use super::ReadMap;
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};

    fn memfd(bytes: &[u8]) -> std::fs::File {
        let fd = unsafe { libc::memfd_create(c"sc-readmap".as_ptr(), 0) };
        assert!(fd >= 0, "memfd_create");
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        f.write_all(bytes).expect("write");
        f
    }

    #[test]
    fn read_map_reads_any_offset_whatever_the_page_size() {
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).expect("page");
        let data: Vec<u8> = (0..page * 3).map(|i| (i % 251) as u8).collect();
        let f = memfd(&data);
        let fd = i64::from(f.as_raw_fd());
        for (offset, size) in [(0, page * 3), (page + 100, 1000), (7, page)] {
            let m = ReadMap::new(fd, offset as u32, size as u32).expect("map");
            assert_eq!(m.bytes(), &data[offset..offset + size], "offset {offset}");
        }
        assert!(ReadMap::new(fd, 0, 0).is_none());
        assert!(ReadMap::new(-1, 0, 16).is_none());
    }
}
