//! The xdg-desktop-portal ScreenCast picker. A pick keeps its portal session open.
//!
//! Picks persist (`persist_mode` 2): the portal returns a single-use restore token with every
//! pick, kept in the app's data folder, so the last screen or window can be opened again later
//! without the dialog. Each pick asks the portal for one PipeWire remote, right after the pick,
//! and keeps that connection: every stream of the pick (the size probe, each segment) runs on it,
//! so starting a recording never waits on the portal.

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, Session};
use sc_core::project::{Resolution, SourceDescriptor};
use sc_geometry::SizePx;
use sc_platform::{Error, PickedSource, PickerRequest, Result, SourcePicker, SourceSpec};

use super::pw::Connection;

/// The Linux app ID the portals know the app by; the installed desktop file must be named after
/// it. It differs from the bundle ID elsewhere because Flathub rejects IDs ending in `.desktop`.
pub const APP_ID: &str = "io.github.thtmnisamnstr.simple-capture";
const REMOTE_TIMEOUT: Duration = Duration::from_secs(5);
const ASK_AGAIN: Duration = Duration::from_secs(10);
const NATIVE_WAIT: Duration = Duration::from_millis(1500);
const TOKEN_FILE: &str = "portal-screencast.txt";

pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("portal")
            .enable_all()
            .build()
            .expect("portal runtime")
    })
}

/// Registers the app ID with the portal before its first call, as an unsandboxed app must for
/// the portals to keep its restore tokens and shortcuts under its own name. Inside Flatpak or
/// Snap (or with an older portal) the call fails and the sandbox's ID applies.
pub async fn ready() {
    static REGISTERED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    REGISTERED
        .get_or_init(|| async {
            let id = match APP_ID.parse() {
                Ok(id) => id,
                Err(e) => return tracing::warn!("portal app id: {e}"),
            };
            match ashpd::register_host_app(id).await {
                Ok(()) => tracing::info!(app_id = APP_ID, "portal: registered"),
                Err(e) => tracing::info!("portal: not registered ({e})"),
            }
        })
        .await;
}

static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the restore token lives: the app's data folder.
pub fn set_state_dir(dir: PathBuf) {
    let _ = STATE_DIR.set(dir);
}

fn token_path() -> Option<PathBuf> {
    STATE_DIR.get().map(|d| d.join(TOKEN_FILE))
}

fn read_token() -> Option<String> {
    let text = std::fs::read_to_string(token_path()?).ok()?;
    let token = text.lines().next()?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn write_token(token: &str) {
    let Some(path) = token_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = sc_core::fsio::atomic_write(&path, format!("{token}\n").as_bytes()) {
        tracing::warn!("save the screen cast restore token: {e}");
    }
}

fn forget_last() {
    if let Some(p) = token_path() {
        let _ = std::fs::remove_file(p);
    }
}

/// The portal can reopen the last pick without its dialog.
pub fn has_last_pick() -> bool {
    read_token().is_some()
}

fn portal_err(e: ashpd::Error) -> Error {
    Error::Other(format!("screen cast portal: {e}"))
}

pub struct Cast {
    proxy: Screencast,
    session: Option<Session<Screencast>>,
    conn: Mutex<Option<Arc<Connection>>>,
    native: OnceLock<SizePx>,
    pub node: u32,
    /// The logical size the portal reports.
    size: SizePx,
    window: bool,
    /// The stream carries the pointer beside the picture, which leaves it out.
    pub apart: bool,
}

impl Cast {
    async fn open_remote(&self) -> Result<OwnedFd> {
        let Some(session) = &self.session else {
            return Err(Error::Other("screen cast session closed".into()));
        };
        tokio::time::timeout(
            REMOTE_TIMEOUT,
            self.proxy
                .open_pipe_wire_remote(session, Default::default()),
        )
        .await
        .map_err(|_| Error::Timeout("the screen sharing service did not answer".into()))?
        .map_err(portal_err)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Arc<Connection>>> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The pick's PipeWire connection if one is open; never asks the portal for a remote.
    pub fn open_connection(&self) -> Option<Arc<Connection>> {
        self.held().as_ref().filter(|c| c.alive()).cloned()
    }

    /// The pick's PipeWire connection, opened once after the pick; a new remote is asked for
    /// only when that connection has gone.
    pub fn connection(self: &Arc<Self>) -> Result<Arc<Connection>> {
        if let Some(c) = self.held().as_ref().filter(|c| c.alive()) {
            return Ok(c.clone());
        }
        tracing::info!("screen cast: opening a PipeWire remote now");
        // Waits from this thread, not on the runtime: while xdg-desktop-portal is stalled the
        // call can block before its own timeout is polled (a start once waited 74 s).
        let (tx, rx) = std::sync::mpsc::channel();
        let me = self.clone();
        runtime().spawn(async move {
            let _ = tx.send(me.open_remote().await);
        });
        let fd = rx
            .recv_timeout(REMOTE_TIMEOUT + Duration::from_secs(1))
            .map_err(|_| Error::Timeout("the screen sharing service did not answer".into()))??;
        let c = Connection::open(Some(fd))?;
        *self.held() = Some(c.clone());
        Ok(c)
    }

    /// The recording size: the source's real pixels for native resolution (found by a probe
    /// right after the pick), the portal's logical size for 1x or when the probe failed.
    pub fn size_for(&self, resolution: Resolution) -> SizePx {
        if resolution == Resolution::OneX {
            return self.size;
        }
        let deadline = std::time::Instant::now() + NATIVE_WAIT;
        loop {
            if let Some(s) = self.native.get() {
                return *s;
            }
            if std::time::Instant::now() >= deadline {
                tracing::warn!(
                    "screen cast: the native size is not known yet; using the logical size"
                );
                return self.size;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Opens the connection and finds the native size in the background, right after the pick.
    fn prepare(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        runtime().spawn(async move {
            let Some(c) = me.upgrade() else { return };
            let t = std::time::Instant::now();
            let fd = match c.open_remote().await {
                Ok(fd) => fd,
                Err(e) => {
                    tracing::warn!("screen cast: open a PipeWire remote: {e}");
                    let _ = c.native.set(c.size);
                    return;
                }
            };
            let node = c.node;
            let opened = tokio::task::spawn_blocking(move || {
                let conn = Connection::open(Some(fd))?;
                let native = conn.probe(node);
                Ok::<_, Error>((conn, native))
            })
            .await;
            match opened {
                Ok(Ok((conn, native))) => {
                    let native = native.unwrap_or(c.size);
                    tracing::info!(
                        ms = t.elapsed().as_millis(),
                        w = native.w,
                        h = native.h,
                        logical_w = c.size.w,
                        logical_h = c.size.h,
                        "screen cast: connection ready"
                    );
                    *c.held() = Some(conn);
                    let _ = c.native.set(native);
                }
                Ok(Err(e)) => {
                    tracing::warn!("screen cast: PipeWire connection: {e}");
                    let _ = c.native.set(c.size);
                }
                Err(e) => tracing::warn!("screen cast: {e}"),
            }
        });
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        // Never waits: while the portal is stalled a close can take over a minute, and a pick
        // is often dropped on the thread that answers the UI.
        runtime().spawn(async move {
            let _ = session.close().await;
        });
    }
}

pub fn cast_of(spec: &SourceSpec) -> Result<Arc<Cast>> {
    match spec {
        SourceSpec::Picked(p) => p
            .handle
            .clone()
            .downcast::<Cast>()
            .map_err(|_| Error::Other("picked source: foreign handle".into())),
        _ => Err(Error::Unsupported(
            "screens and windows are chosen with the system picker on Linux",
        )),
    }
}

pub fn descriptor(c: &Cast) -> SourceDescriptor {
    if c.window {
        SourceDescriptor::Window {
            window_id: c.node,
            app_bundle_id: None,
            app_name: None,
            window_title: None,
            scale: 1.0,
        }
    } else {
        SourceDescriptor::Display {
            display_id: format!("portal:{}", c.node),
            display_name: Some("Screen".into()),
            scale: 1.0,
            frame_pt: None,
        }
    }
}

/// `None` when the portal didn't say.
async fn offers_metadata(proxy: &Screencast) -> Option<bool> {
    let modes = proxy.available_cursor_modes().await.ok()?;
    Some(modes.contains(CursorMode::Metadata))
}

/// The portal can send the pointer beside the picture. Asked until it answers, now and then: one
/// that is still starting may take longer than this waits.
pub fn sends_pointer() -> bool {
    static SENDS: OnceLock<bool> = OnceLock::new();
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    if let Some(sends) = SENDS.get() {
        return *sends;
    }
    let mut last = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < ASK_AGAIN) {
        return SENDS.get().copied().unwrap_or(false);
    }
    let asked = async {
        ready().await;
        let proxy = Screencast::new().await.ok()?;
        offers_metadata(&proxy).await
    };
    let answer = runtime()
        .block_on(async { tokio::time::timeout(Duration::from_secs(2), asked).await })
        .ok()
        .flatten();
    *last = Some(Instant::now());
    answer.is_some_and(|a| *SENDS.get_or_init(|| a))
}

/// Shows the dialog, or with a restore token reopens that pick without it (the portal falls
/// back to the dialog when the token no longer applies). `apart` asks for the pointer beside the
/// picture, where the portal offers it.
async fn pick(
    restore: Option<String>,
    apart: bool,
) -> std::result::Result<Option<Cast>, ashpd::Error> {
    ready().await;
    let proxy = Screencast::new().await?;
    let apart = apart && offers_metadata(&proxy).await == Some(true);
    let session = proxy.create_session(Default::default()).await?;
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_cursor_mode(if apart {
                    CursorMode::Metadata
                } else {
                    CursorMode::Embedded
                })
                .set_sources(SourceType::Monitor | SourceType::Window)
                .set_multiple(false)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(restore.as_deref()),
        )
        .await?;
    let parent = super::parent::focused_async().await;
    tracing::info!(parent = parent.is_some(), "screen cast: asking the portal");
    let response = match proxy
        .start(&session, parent.as_ref(), Default::default())
        .await?
        .response()
    {
        Ok(r) => r,
        Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => {
            let _ = session.close().await;
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    let Some(stream) = response.streams().first() else {
        let _ = session.close().await;
        return Ok(None);
    };
    let (w, h) = stream.size().unwrap_or((1920, 1080));
    let size = SizePx {
        w: (w.max(2) as u32) & !1,
        h: (h.max(2) as u32) & !1,
    };
    let window = stream
        .source_type()
        .is_some_and(|t| t == SourceType::Window);
    match response.restore_token() {
        Some(token) => write_token(token),
        None => forget_last(),
    }
    Ok(Some(Cast {
        node: stream.pipe_wire_node_id(),
        size,
        window,
        apart,
        proxy,
        session: Some(session),
        conn: Mutex::new(None),
        native: OnceLock::new(),
    }))
}

fn picked(c: Cast) -> PickedSource {
    let descriptor = descriptor(&c);
    let c = Arc::new(c);
    c.prepare();
    PickedSource {
        descriptor,
        handle: c,
        region_pt: None,
    }
}

/// Reopens the last pick without the dialog; None when there is none to reopen.
pub fn restore_last(apart: bool) -> Result<Option<PickedSource>> {
    let Some(token) = read_token() else {
        return Ok(None);
    };
    let started = std::time::Instant::now();
    let c = runtime()
        .block_on(pick(Some(token), apart))
        .map_err(portal_err)?;
    tracing::info!(
        ms = started.elapsed().as_millis(),
        "screen cast: restored the last pick"
    );
    Ok(c.map(picked))
}

pub struct PortalPicker;

impl SourcePicker for PortalPicker {
    fn present(
        &self,
        req: PickerRequest,
        done: Box<dyn FnOnce(Result<Option<PickedSource>>) + Send>,
    ) {
        runtime().spawn(async move {
            let r = match pick(None, req.pointer_apart).await {
                Ok(c) => Ok(c.map(picked)),
                Err(e) => Err(portal_err(e)),
            };
            done(r);
        });
    }

    fn set_observer(&self, _on_pick: Option<Box<dyn Fn(PickedSource) + Send + Sync>>) {}

    fn set_active(&self, _active: bool) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_restore_token_round_trips() {
        let dir = std::env::temp_dir().join(format!("sc-portal-{}", sc_core::ids::new_id()));
        set_state_dir(dir.clone());
        write_token("tok-1");
        assert_eq!(read_token().as_deref(), Some("tok-1"));
        assert!(has_last_pick());
        forget_last();
        assert_eq!(read_token(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
