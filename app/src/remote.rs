//! A paired phone as a remote for the recorder (ADR-085). The helper turns the phone's
//! `remote_action` into a `remote` event; [`answer`] runs it through [`shortcuts::dispatch`], the
//! same path the global shortcuts take, and the reply becomes the helper's `remote_done`.
//! [`Core::remote_snapshot`] is the state the phone shows, pushed whenever the recorder's own
//! window would change.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::{Core, lock};
use crate::dto::SourceSpecDto;
use crate::shortcuts::{Action, Controls, Refused, dispatch};

/// How long the helper's question waits for the action before answering `pending`: starting
/// waits out the countdown and stopping saves the recording, both longer than a tap should.
pub(crate) const ANSWER_WITHIN: Duration = Duration::from_millis(1500);

/// What a remote needs beyond the shortcuts' calls.
pub(crate) trait RemoteHost: Controls {
    /// Record can start without the panel: a source is saved that needs no picker.
    fn ready_to_record(&self) -> bool;
    /// `{sources: [{kind, id, name, current}], pick_on_mac}`.
    fn sources(&self) -> Result<Value, String>;
}

/// The phases an action makes sense in; any other is `changed` (the phone's view is stale).
fn phases(action: &str) -> &'static [&'static str] {
    match action {
        "record" => &["idle"],
        "stop" => &["countdown", "recording", "paused"],
        "pause" => &["recording"],
        "resume" => &["paused"],
        _ => &["recording", "paused"],
    }
}

fn refused(code: &str, message: impl Into<String>) -> Value {
    json!({ "ok": false, "code": code, "message": message.into() })
}

/// The `remote` event's action, or the refusal to send back.
fn action_of(v: &Value) -> Result<Action, Value> {
    let label = v["label"].as_str().map(str::to_owned);
    let device = v["device"].as_str().map(str::to_owned);
    Ok(match v["action"].as_str().unwrap_or("") {
        "record" | "stop" => Action::Record,
        "pause" | "resume" => Action::Pause,
        "camera" => Action::Camera,
        "mark" => Action::Mark {
            label,
            source: device,
        },
        "switch" => Action::Switch(v["source"].as_str().map(|id| SourceSpecDto::Display {
            display_id: id.to_owned(),
        })),
        other => return Err(refused("bad_request", format!("unknown action {other:?}"))),
    })
}

/// Answers a `remote` event (without `cmd` and `id`): `{ok: true, pending}`, `{ok: true,
/// sources, pick_on_mac}` for `sources`, or `{ok: false, code, message}`. An action still running
/// after `wait` answers `pending: true` and finishes on its own thread.
pub(crate) fn answer<C: RemoteHost + Clone + Send + 'static>(
    c: &C,
    v: &Value,
    wait: Duration,
) -> Value {
    let name = v["action"].as_str().unwrap_or("");
    if name == "sources" {
        return match c.sources() {
            Ok(mut s) => {
                s["ok"] = json!(true);
                s
            }
            Err(e) => refused("internal", e),
        };
    }
    let action = match action_of(v) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let now = c.phase_name();
    let expect = v["expect"].as_str().unwrap_or(now).to_owned();
    if expect != now || !phases(name).contains(&now) {
        return refused("changed", Refused::Changed { now }.to_string());
    }
    if name == "record" && !c.ready_to_record() {
        return refused("not_ready", "Choose what to record on the Mac first");
    }
    let (tx, rx) = mpsc::channel();
    let runner = c.clone();
    let run = std::thread::Builder::new()
        .name("remote".into())
        .spawn(move || {
            let r = dispatch(&runner, &action, Some(&expect));
            if let Err(e) = &r {
                tracing::warn!("remote: {e}");
            }
            let _ = tx.send(r);
        });
    if let Err(e) = run {
        return refused("internal", e.to_string());
    }
    match rx.recv_timeout(wait) {
        Ok(Ok(_)) => json!({ "ok": true, "pending": false }),
        Ok(Err(Refused::Changed { now })) => {
            refused("changed", Refused::Changed { now }.to_string())
        }
        Ok(Err(Refused::Failed(e))) => refused("internal", e),
        Err(_) => json!({ "ok": true, "pending": true }),
    }
}

impl RemoteHost for Arc<Core> {
    fn ready_to_record(&self) -> bool {
        self.current_settings()
            .source
            .is_some_and(|s| !matches!(s, SourceSpecDto::Picked { .. }))
    }

    fn sources(&self) -> Result<Value, String> {
        let displays = self
            .platform
            .screen()
            .displays()
            .map_err(|e| e.to_string())?;
        let current = match self.recorded_source() {
            Some(SourceSpecDto::Display { display_id }) => Some(display_id),
            _ => None,
        };
        let sources: Vec<Value> = displays
            .iter()
            .map(|d| {
                json!({ "kind": "display", "id": d.id.0, "name": d.name,
                    "current": current.as_deref() == Some(d.id.0.as_str()) })
            })
            .collect();
        Ok(json!({ "sources": sources, "pick_on_mac": true }))
    }
}

/// Events after which the recorder's window changes, so the phone's state does too.
pub(crate) const PUSHED_ON: [&str; 5] = [
    "recording-state",
    "recording-paused",
    "countdown",
    "settings-changed",
    "recording-marked",
];

impl Core {
    /// What the recorder records now: the switched-to source while recording, else the started
    /// one, else the saved one.
    fn recorded_source(&self) -> Option<SourceSpecDto> {
        if self.phase().is_recording() {
            if let Some(s) = lock(&self.preview).switched_to.clone() {
                return Some(s);
            }
            if let Some(r) = self.last_request_source() {
                return Some(r);
            }
        }
        self.current_settings().source
    }

    fn source_name(&self, s: &SourceSpecDto) -> Option<String> {
        let display = |id: &str| {
            self.platform
                .screen()
                .displays()
                .ok()
                .and_then(|ds| ds.into_iter().find(|d| d.id.0 == id).map(|d| d.name))
        };
        match s {
            SourceSpecDto::Display { display_id } => display(display_id),
            SourceSpecDto::Region { display_id, .. } => {
                Some(format!("Part of {}", display(display_id)?))
            }
            SourceSpecDto::Window { .. } => Some("A window".into()),
            SourceSpecDto::Application { .. } => Some("An app".into()),
            SourceSpecDto::Picked { .. } => Some("The picked source".into()),
            SourceSpecDto::Camera { .. } => Some("Camera".into()),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// The state a paired phone shows (ADR-085 `remote_state_ok.state`).
    pub fn remote_snapshot(self: &Arc<Self>) -> Value {
        let phase = self.recorder_phase();
        let settings = self.current_settings();
        let recording = matches!(phase, "recording" | "paused");
        let camera_device = if self.phase().is_recording() {
            self.last_request_camera()
        } else {
            settings.camera.clone()
        };
        let source = self.recorded_source();
        let camera_only = matches!(source, Some(SourceSpecDto::Camera { .. }));
        let present = camera_device.is_some() && !camera_only;
        let mut state = json!({
            "phase": phase,
            "elapsed_ns": if phase == "idle" || phase == "countdown" { 0 } else { self.elapsed_ns() },
            "camera": { "present": present, "visible": settings.camera_key.visible },
            "can": {
                "record": match phase {
                    "idle" => self.ready_to_record(),
                    "countdown" | "recording" | "paused" => true,
                    _ => false,
                },
                "pause": recording,
                "switch": recording,
                "camera": recording && present,
                "mark": recording,
            },
            "markers": if phase == "idle" { 0 } else { self.remote.markers.load(Ordering::SeqCst) },
        });
        if phase == "countdown" {
            let left = self.remote.countdown.load(Ordering::SeqCst);
            if left > 0 {
                state["countdown_left"] = json!(left);
            }
        }
        if let Some(name) = source.as_ref().and_then(|s| self.source_name(s)) {
            state["source_name"] = json!(name);
        }
        if phase == "idle"
            && let Some(e) = lock(&self.remote.error).clone()
        {
            state["phase"] = json!("failed");
            state["error"] = json!(e);
        }
        state
    }

    /// Notes what the phone's state needs from an event the recorder's windows get, and asks
    /// for a push after one that changes it.
    pub(crate) fn remote_note(&self, event: &str, payload: &Value) {
        match event {
            "countdown" => {
                let left = payload["left"].as_i64().unwrap_or(0);
                self.remote.countdown.store(left, Ordering::SeqCst);
                if left > 0 {
                    *lock(&self.remote.error) = None;
                }
            }
            "recording-state" => match payload["state"].as_str() {
                Some("preparing") => {
                    *lock(&self.remote.error) = None;
                    self.remote.markers.store(0, Ordering::SeqCst);
                }
                Some("failed") => {
                    *lock(&self.remote.error) =
                        Some(payload["error"].as_str().unwrap_or("").to_owned());
                }
                _ => {}
            },
            "recording-marked" => {
                let n = payload["markers"].as_u64().unwrap_or(0);
                self.remote
                    .markers
                    .store(usize::try_from(n).unwrap_or(0), Ordering::SeqCst);
            }
            _ => {}
        }
        if PUSHED_ON.contains(&event) {
            self.remote_poke();
        }
    }

    #[cfg(target_os = "macos")]
    fn remote_poke(&self) {
        if let Some(link) = self.link.get() {
            link.remote_poke();
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn remote_poke(&self) {}
}

/// What [`Core::remote_snapshot`] keeps between events.
#[derive(Default)]
pub struct RemoteNotes {
    pub countdown: std::sync::atomic::AtomicI64,
    pub markers: std::sync::atomic::AtomicUsize,
    /// Why the last start failed, until the next start.
    pub error: std::sync::Mutex<Option<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Reply;
    use std::sync::Mutex;

    /// Logs the recorder calls; `slow` makes each take that long.
    #[derive(Clone)]
    struct Fake {
        phase: Arc<Mutex<&'static str>>,
        ready: bool,
        slow: Duration,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn new(phase: &'static str) -> Fake {
            Fake {
                phase: Arc::new(Mutex::new(phase)),
                ready: true,
                slow: Duration::ZERO,
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }
        fn log(&self, call: String) -> Reply {
            std::thread::sleep(self.slow);
            self.calls.lock().expect("calls").push(call);
            Ok(Value::Null)
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl Controls for Fake {
        fn phase_name(&self) -> &'static str {
            *self.phase.lock().expect("phase")
        }
        fn start_stop(&self) -> Reply {
            self.log("start_stop".into())
        }
        fn toggle_pause(&self) -> Reply {
            self.log("toggle_pause".into())
        }
        fn pick_source(&self) -> Reply {
            self.log("pick_source".into())
        }
        fn switch_to(&self, source: SourceSpecDto) -> Reply {
            self.log(format!("switch_to {source:?}"))
        }
        fn toggle_camera(&self) -> Reply {
            self.log("toggle_camera".into())
        }
        fn mark(&self, label: Option<String>, source: Option<String>) -> Reply {
            self.log(format!("mark {label:?} {source:?}"))
        }
        fn open_recorder(&self) -> Reply {
            self.log("open_recorder".into())
        }
    }

    impl RemoteHost for Fake {
        fn ready_to_record(&self) -> bool {
            self.ready
        }
        fn sources(&self) -> Result<Value, String> {
            Ok(
                json!({ "sources": [{"kind": "display", "id": "1", "name": "Built-in", "current": true}],
                "pick_on_mac": true }),
            )
        }
    }

    fn ask(c: &Fake, v: Value) -> Value {
        answer(c, &v, Duration::from_secs(5))
    }

    #[test]
    fn the_remote_and_the_hotkeys_make_the_same_recorder_calls() {
        let remote = Fake::new("recording");
        let hotkeys = Fake::new("recording");
        for (action, shortcut) in [
            ("stop", "record"),
            ("pause", "pause"),
            ("camera", "camera"),
            ("switch", "switch"),
            ("mark", "mark"),
        ] {
            assert_eq!(
                ask(&remote, json!({ "action": action })),
                json!({ "ok": true, "pending": false }),
                "{action}"
            );
            let a = Action::of_shortcut(shortcut).expect("shortcut");
            dispatch(&hotkeys, &a, None).expect("hotkey");
        }
        assert_eq!(remote.calls(), hotkeys.calls());
        assert_eq!(
            remote.calls(),
            [
                "start_stop",
                "toggle_pause",
                "toggle_camera",
                "pick_source",
                "mark None None"
            ]
        );
    }

    #[test]
    fn a_phone_tap_runs_with_its_label_device_and_source() {
        let c = Fake::new("paused");
        ask(
            &c,
            json!({ "action": "mark", "label": "Intro done", "device": "phone-1",
                "expect": "paused" }),
        );
        ask(&c, json!({ "action": "switch", "source": "69733382" }));
        ask(&c, json!({ "action": "resume", "expect": "paused" }));
        assert_eq!(
            c.calls(),
            [
                "mark Some(\"Intro done\") Some(\"phone-1\")",
                "switch_to Display { display_id: \"69733382\" }",
                "toggle_pause"
            ]
        );
    }

    #[test]
    fn a_stale_or_wrong_phase_is_changed_and_calls_nothing() {
        let c = Fake::new("recording");
        let changed = |v: Value| {
            assert_eq!(v["ok"], false, "{v}");
            assert_eq!(v["code"], "changed", "{v}");
            assert_eq!(v["message"], "the recorder is recording now");
        };
        changed(ask(&c, json!({ "action": "record", "expect": "idle" })));
        changed(ask(&c, json!({ "action": "record" })));
        changed(ask(&c, json!({ "action": "resume" })));
        changed(ask(&c, json!({ "action": "pause", "expect": "paused" })));
        *c.phase.lock().expect("phase") = "idle";
        assert_eq!(
            ask(&c, json!({ "action": "stop" }))["message"],
            "the recorder is idle now",
            "a second Stop after the recording ended does not start one"
        );
        assert_eq!(ask(&c, json!({ "action": "mark" }))["code"], "changed");
        assert!(c.calls().is_empty(), "{:?}", c.calls());
        assert_eq!(
            ask(&c, json!({ "action": "teleport" })),
            json!({ "ok": false, "code": "bad_request", "message": "unknown action \"teleport\"" })
        );
    }

    #[test]
    fn record_without_a_saved_source_is_not_ready() {
        let mut c = Fake::new("idle");
        c.ready = false;
        assert_eq!(
            ask(&c, json!({ "action": "record", "expect": "idle" })),
            json!({ "ok": false, "code": "not_ready",
                "message": "Choose what to record on the Mac first" })
        );
        c.ready = true;
        assert_eq!(
            ask(&c, json!({ "action": "record", "expect": "idle" }))["ok"],
            true
        );
        assert_eq!(c.calls(), ["start_stop"]);
        *c.phase.lock().expect("phase") = "countdown";
        assert_eq!(
            ask(&c, json!({ "action": "stop", "expect": "countdown" }))["ok"],
            true,
            "Stop during the countdown cancels it"
        );
    }

    #[test]
    fn a_slow_action_answers_pending_and_still_runs() {
        let mut c = Fake::new("recording");
        c.slow = Duration::from_millis(300);
        let v = answer(&c, &json!({ "action": "stop" }), Duration::from_millis(50));
        assert_eq!(v, json!({ "ok": true, "pending": true }));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while c.calls().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(c.calls(), ["start_stop"]);
    }

    #[test]
    fn sources_come_with_pick_on_mac() {
        let c = Fake::new("idle");
        let v = ask(&c, json!({ "action": "sources" }));
        assert_eq!(v["ok"], true);
        assert_eq!(v["pick_on_mac"], true);
        assert_eq!(v["sources"][0]["name"], "Built-in");
    }
}
