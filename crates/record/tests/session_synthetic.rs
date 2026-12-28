use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sc_core::journal::{GapKind, JournalEvent, StopReason, SwitchNext, read_journal};
use sc_core::project::{
    EndReason, ProjectState, ProjectV1, SourceDescriptor, StartReason, TrackHealth, TrackKind, Via,
};
use sc_geometry::{Aspect, PointF, Ratio, RectPt, SizePx};
use sc_platform::synthetic::{
    AudioScript, DiskScript, Scenario, ScreenScript, ScriptedEvent, SctrkDecoder,
    SctrkWriterFactory, StartFailure, SyntheticPlatform, VideoScript, display_spec, read_code,
    source_hash,
};
use sc_platform::{
    AppRef, AudioTrackKind, AudioWriterSpec, DeviceKind, DisplayId, Error as PError,
    PermissionKind, PermissionStatus, Platform, Resolution, Result as PResult, SourceSpec,
    SystemAudioMode, TrackWriter, VideoCodec, VideoWriterSpec, WindowId, WriterFactory,
};
use sc_record::recovery::{Outcome, recover_project};
use sc_record::{
    Error, HealthSnapshot, Notice, RecordRequest, Session, SessionObserver, SessionState, Tuning,
};

const MS: i64 = 1_000_000;

#[derive(Default)]
struct Obs {
    states: Mutex<Vec<SessionState>>,
    notices: Mutex<Vec<Notice>>,
    health: Mutex<Vec<HealthSnapshot>>,
    notices_at_end: Mutex<Option<Vec<Notice>>>,
    levels: Mutex<Vec<(AudioTrackKind, f32)>>,
}

impl SessionObserver for Obs {
    fn on_state(&self, s: &SessionState) {
        if matches!(
            s,
            SessionState::Finalized { .. } | SessionState::Failed { .. }
        ) {
            self.notices_at_end
                .lock()
                .expect("lock")
                .get_or_insert_with(|| self.notices());
        }
        self.states.lock().expect("lock").push(s.clone());
    }
    fn on_health(&self, h: &HealthSnapshot) {
        self.health.lock().expect("lock").push(h.clone());
    }
    fn on_notice(&self, n: &Notice) {
        self.notices.lock().expect("lock").push(n.clone());
    }
    fn on_level(&self, track: AudioTrackKind, peak: f32) {
        self.levels.lock().expect("lock").push((track, peak));
    }
}

impl Obs {
    fn notices(&self) -> Vec<Notice> {
        self.notices.lock().expect("lock").clone()
    }

    fn notices_at_end(&self) -> Vec<Notice> {
        let get = || self.notices_at_end.lock().expect("lock").clone();
        assert!(wait_for(|| get().is_some()));
        get().expect("terminal state")
    }
}

/// Waits for something that has to happen. Hosted Windows machines stand still for up to six seconds.
fn wait_for(f: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    f()
}

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("session_synthetic")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create temp dir");
    d
}

fn request(dir: &Path, source: SourceSpec) -> RecordRequest {
    let canvas = ProjectV1::new_recording(
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        sc_core::ClockKind::ClockMonotonic,
    )
    .output
    .canvas;
    RecordRequest {
        projects_dir: dir.to_path_buf(),
        title: "Test".into(),
        source,
        via: Via::OwnChooser,
        fps: 30,
        resolution: Resolution::Native,
        show_cursor: true,
        click_highlight: false,
        log_pointer: false,
        pointer_apart: false,
        log_shortcuts: false,
        camera: None,
        mic: None,
        system_audio: SystemAudioMode::Off,
        canvas,
        background_image: None,
        exclude: Vec::new(),
        duration_ns: None,
        camera_key: None,
        keys_without_camera: false,
        remote: Vec::new(),
        // A hosted machine that stands still for seconds hands over everything it missed at once.
        tuning: Tuning {
            camera_queue: 512,
            audio_queue: 4096,
            ..Tuning::default()
        },
    }
}

fn size(w: u32, h: u32) -> SizePx {
    SizePx { w, h }
}

fn mic() -> AudioScript {
    AudioScript {
        rate: 48_000,
        channels: 1,
        buffer_frames: 480,
        beeps_ns: vec![],
        gaps: vec![],
        overlaps: vec![],
        clock_ppm: 0.0,
    }
}

fn sleep_host(p: &dyn Platform, ns: i64) {
    std::thread::sleep(p.host_duration(ns));
}

/// Until the pointer log has noted where the pointer is now. It takes no readings while paused.
fn noted(p: &SyntheticPlatform) {
    let from = p.pointer_reads();
    assert!(
        wait_for(|| p.pointer_reads() >= from + 2),
        "nobody reads the pointer"
    );
}

fn switch_and_settle(s: &Session, pdir: &Path, spec: SourceSpec, sections: usize) {
    s.switch_source(spec, Via::OwnChooser).expect("switch");
    assert!(
        wait_for(|| s.state() == SessionState::Recording
            && ProjectV1::load(pdir).is_ok_and(|p| p.recording.screen.segments.len() == sections)),
        "the switch to section {sections} never cut over"
    );
}

fn journal(dir: &Path) -> Vec<JournalEvent> {
    read_journal(dir).expect("journal").events
}

fn source_key(d: &SourceDescriptor) -> String {
    match d {
        SourceDescriptor::Display { display_name, .. } => display_name.clone().unwrap_or_default(),
        SourceDescriptor::Window { window_title, .. } => window_title.clone().unwrap_or_default(),
        SourceDescriptor::Application { app_name, .. } => app_name.clone().unwrap_or_default(),
        SourceDescriptor::Region { display_id, .. } => {
            let name = display_id.trim_start_matches("synthetic:");
            format!("{}/region", name.split(':').next().unwrap_or(name))
        }
        SourceDescriptor::Camera { device_id, .. } => format!("camera {device_id}"),
    }
}

/// Segments are sorted, non-overlapping and tile; every decoded frame lies inside its segment and
/// carries its source's code; frames whose code is not older than their position are on time.
fn check_segments(p: &ProjectV1, dir: &Path, decoder: &dyn sc_platform::Decoder) -> usize {
    let segs = &p.recording.screen.segments;
    let start = p.recording.start_host_ns;
    let mut total = 0;
    for (i, s) in segs.iter().enumerate() {
        let end = s.end_rec_ns.expect("segment end");
        assert!(end > s.start_rec_ns, "{} is empty", s.id);
        if let Some(n) = segs.get(i + 1) {
            assert!(n.start_rec_ns >= end, "{} overlaps {}", s.id, n.id);
        }
        let t = p
            .recording
            .tracks
            .iter()
            .find(|t| t.segment_id.as_ref() == Some(&s.id))
            .expect("segment track");
        assert_eq!(t.first_sample_offset_ns, s.start_rec_ns);
        assert_eq!(t.duration_ns, Some(end - s.start_rec_ns));
        let probe = decoder.probe(&dir.join(&t.file)).expect("probe");
        assert!(probe.readable, "{}: {:?}", t.file, probe.error);
        let want = source_hash(&source_key(&s.source));
        let mut r = decoder.open_video(&dir.join(&t.file)).expect("open");
        assert_eq!(r.size(), s.frame_px);
        let (mut frames, mut last) = (0, -1);
        while let Some(f) = r.next_frame().expect("frame") {
            let rec = s.start_rec_ns + f.file_ns;
            assert!(
                rec >= s.start_rec_ns && rec < end,
                "{}: frame at {rec} outside [{}, {end})",
                s.id,
                s.start_rec_ns
            );
            assert!(f.file_ns > last);
            last = f.file_ns;
            let mut code = None;
            f.frame
                .0
                .with_nv12(&mut |v| code = read_code(&v))
                .expect("nv12");
            let code = code.expect("frame code");
            assert_eq!(
                code.source_hash, want,
                "{}: frame from another source",
                s.id
            );
            let code_rec = i64::from(code.pts_ms) * MS - start;
            assert!(code_rec <= rec + MS, "{}: frame from the future", s.id);
            frames += 1;
        }
        assert!(frames >= 1, "{} has no frames", s.id);
        assert!(
            last >= end - s.start_rec_ns - 40 * MS,
            "{}: last frame does not reach the end",
            s.id
        );
        total += frames;
    }
    total
}

fn platform(s: Scenario) -> Arc<SyntheticPlatform> {
    SyntheticPlatform::new(s)
}

fn as_dyn(p: &Arc<SyntheticPlatform>) -> Arc<dyn Platform> {
    p.clone()
}

#[test]
fn records_every_track_and_finalizes() {
    let dir = tmp("all_tracks");
    let p = platform(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .camera(Some(VideoScript {
                size: size(320, 240),
                fps: 30,
            }))
            .mic(Some(mic()))
            .system_audio(Some(AudioScript {
                channels: 2,
                ..mic()
            })),
    );
    let mut req = request(&dir, display_spec("main", None));
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    req.system_audio = SystemAudioMode::All;
    let obs = Arc::new(Obs::default());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    assert_eq!(s.state(), SessionState::Recording);
    assert!(pdir.join(".lock").exists());
    sleep_host(&*p, 1500 * MS);
    let live = recover_project(&pdir, &*p.decoder()).expect("recover");
    assert_eq!(
        live.outcome,
        Outcome::Locked,
        "the lock is held while recording"
    );
    let sum = s.stop(StopReason::User).expect("stop");
    assert!(!pdir.join(".lock").exists());
    assert_eq!(sum.segments, 1);
    assert!(sum.duration_ns >= 1500 * MS);
    assert_eq!(p.active_screen_streams(), 0);

    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.state, ProjectState::Finalized);
    let dur = proj.duration_ns().expect("duration");
    assert_eq!(dur, sum.duration_ns);
    assert_eq!(proj.edl.clips.len(), 1);
    assert_eq!(proj.edl.clips[0].src_out_rec_ns, dur);
    let s0 = &proj.recording.screen.segments[0];
    assert_eq!((s0.start_rec_ns, s0.end_rec_ns), (0, Some(dur)));
    assert_eq!(s0.end_reason, Some(EndReason::RecordStop));
    assert_eq!(s0.start_reason, StartReason::RecordStart);
    let frames = check_segments(&proj, &pdir, &*p.decoder());
    let health = screen_health(&proj);
    // A stalled CI runner overfills the frame queue: those frames must be reported, not lost.
    let reported = if std::env::var_os("CI").is_some() {
        health.dropped + health.writer_not_ready
    } else {
        0
    };
    assert!(
        frames as i64 + reported as i64 >= (dur - ci_slack_ns()) / (34 * MS),
        "{frames} screen frames in {dur} ns, health {health:?}"
    );

    let kinds: Vec<_> = proj.recording.tracks.iter().map(|t| t.kind).collect();
    for k in [
        TrackKind::Screen,
        TrackKind::Camera,
        TrackKind::Mic,
        TrackKind::SystemAudio,
    ] {
        assert!(kinds.contains(&k), "{k:?} missing");
    }
    for t in proj
        .recording
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Screen)
    {
        assert!(
            t.first_sample_offset_ns >= 0 && t.first_sample_offset_ns < 60 * MS,
            "{} offset {}",
            t.id,
            t.first_sample_offset_ns
        );
        let d = t.duration_ns.expect("track duration");
        assert!(
            (d + t.first_sample_offset_ns - dur).abs() < 80 * MS,
            "{} ends at {} of {dur}",
            t.id,
            d + t.first_sample_offset_ns
        );
    }
    for id in ["mic", "system_audio"] {
        let t = proj.recording.tracks.iter().find(|t| t.id == id).expect(id);
        let a = t.audio.as_ref().expect("audio info");
        let mut r = p
            .decoder()
            .open_audio(&pdir.join(&t.file), a.sample_rate, a.channels)
            .expect("open audio");
        let mut buf = vec![0f32; 4800 * usize::from(a.channels)];
        let mut n = 0usize;
        loop {
            let got = r.read(&mut buf).expect("read");
            if got == 0 {
                break;
            }
            n += got / usize::from(a.channels);
        }
        let expect = (t.duration_ns.expect("d") as f64 * 48e-6) as usize;
        assert!(
            n.abs_diff(expect) <= 1,
            "{id}: {n} samples, {expect} expected"
        );
        assert!(t.health.gaps.is_empty());
        assert!(proj.audio_mix.contains_key(id));
    }
    let cam = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera")
        .expect("camera");
    assert_eq!(
        cam.device.as_ref().map(|d| d.name.as_str()),
        Some("Synthetic Camera")
    );
    let ev = journal(&pdir);
    assert!(matches!(ev.first(), Some(JournalEvent::Start { .. })));
    assert!(matches!(
        ev.last(),
        Some(JournalEvent::Stop {
            reason: StopReason::User,
            ..
        })
    ));
    assert!(ev.iter().any(|e| matches!(e, JournalEvent::Health { .. })));
    assert!(!obs.health.lock().expect("lock").is_empty());
    let log = std::fs::read_to_string(pdir.join("session.log")).expect("log");
    assert!(log.contains("segment_open") && log.contains("finalized"));
    let again = recover_project(&pdir, &*p.decoder()).expect("recover");
    assert_eq!(again.outcome, Outcome::AlreadyFinal);
}

#[test]
fn switch_every_500ms_across_three_sizes() {
    let dir = tmp("switch_500");
    let p = platform(
        Scenario::new()
            .time_scale(2.0)
            .camera(Some(VideoScript {
                size: size(160, 120),
                fps: 30,
            }))
            .mic(Some(mic())),
    );
    let specs = [
        display_spec("a", Some(size(320, 180))),
        display_spec("b", Some(size(256, 144))),
        display_spec("c", Some(size(400, 224))),
    ];
    let mut req = request(&dir, specs[0].clone());
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let obs = Arc::new(Obs::default());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    let recordings = || {
        obs.states
            .lock()
            .expect("lock")
            .iter()
            .filter(|st| matches!(st, SessionState::Recording))
            .count()
    };
    for i in 1..12 {
        sleep_host(&*p, 500 * MS);
        s.switch_source(specs[i % 3].clone(), Via::OwnChooser)
            .expect("switch");
        assert!(
            wait_for(|| recordings() > i),
            "switch {i} never cut over; states: {:?}",
            obs.states.lock().expect("lock")
        );
    }
    sleep_host(&*p, 500 * MS);
    let sum = s.stop(StopReason::User).expect("stop");
    assert_eq!(p.active_screen_streams(), 0);
    assert_eq!(sum.segments, 12, "notices: {:?}", obs.notices());
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    for (i, sg) in segs.iter().enumerate() {
        let want = [size(320, 180), size(256, 144), size(400, 224)][i % 3];
        assert_eq!(sg.frame_px, want);
        if let Some(n) = segs.get(i + 1) {
            assert_eq!(sg.end_rec_ns, Some(n.start_rec_ns), "segments tile");
            assert_eq!(sg.end_reason, Some(EndReason::UserSwitch));
            assert_eq!(n.start_reason, StartReason::UserSwitch);
        }
    }
    check_segments(&proj, &pdir, &*p.decoder());

    let ev = journal(&pdir);
    let pos = |f: &dyn Fn(&JournalEvent) -> bool| ev.iter().position(f);
    for sg in segs {
        let prep = pos(&|e| matches!(e, JournalEvent::SegmentPrepare { seg, .. } if *seg == sg.id))
            .expect("prepare");
        let open = pos(&|e| matches!(e, JournalEvent::SegmentOpen { seg, .. } if *seg == sg.id))
            .expect("open");
        let close = pos(&|e| matches!(e, JournalEvent::SegmentClose { seg, .. } if *seg == sg.id))
            .expect("close");
        assert!(
            prep < open && open < close,
            "{}: prepare {prep}, open {open}, close {close}",
            sg.id
        );
    }
    for (a, b) in segs.iter().zip(segs.iter().skip(1)) {
        let begin = pos(&|e| matches!(e, JournalEvent::SwitchBegin { .. })).expect("begin");
        assert!(begin < ev.len());
        let close_a = ev.iter().find_map(|e| match e {
            JournalEvent::SegmentClose {
                seg, end_rec_ns, ..
            } if *seg == a.id => Some(*end_rec_ns),
            _ => None,
        });
        assert_eq!(close_a, Some(b.start_rec_ns), "segment_close is at the cut");
    }
    assert!(
        !ev.iter()
            .any(|e| matches!(e, JournalEvent::AudioGap { .. })),
        "switches never touch audio"
    );

    let cam = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera")
        .expect("camera");
    let mut r = p
        .decoder()
        .open_video(&pdir.join(&cam.file))
        .expect("camera");
    // Switches must not interrupt the camera. A loaded CI runner can starve the camera writer,
    // and frames it drops are counted; every hole must be such a counted drop.
    let counted = cam.health.dropped + cam.health.writer_not_ready;
    let frame_ns = 1e9 / 30.0;
    let mut prev: Option<i64> = None;
    let mut n = 0u64;
    let mut missing = 0u64;
    while let Some(f) = r.next_frame().expect("frame") {
        if let Some(pv) = prev {
            missing += ((f.file_ns - pv) as f64 / frame_ns).round().max(1.0) as u64 - 1;
        }
        prev = Some(f.file_ns);
        n += 1;
    }
    assert!(
        missing <= counted,
        "camera holes of {missing} frames, {counted} counted as dropped"
    );
    assert!(counted <= n / 5, "camera dropped {counted} of {n}");
    let d = proj.duration_ns().expect("duration");
    assert!(
        (n + counted) as i64 >= d / (34 * MS) - 2,
        "camera {n} frames (+{counted} dropped) over {d} ns"
    );
}

#[test]
fn trailing_old_frames_are_dropped_and_counted() {
    let dir = tmp("trailing");
    let p = platform(Scenario::new().screen(
        "old",
        ScreenScript {
            trailing_after_new_stream: 2,
            ..Default::default()
        },
    ));
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("old", Some(size(320, 180)))),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 400 * MS);
    s.switch_source(display_spec("new", Some(size(320, 180))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| s.state() == SessionState::Recording
        && ProjectV1::load(&pdir).is_ok_and(|p| p
            .recording
            .screen
            .segments
            .len()
            == 2)));
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let trailing = journal(&pdir).iter().find_map(|e| match e {
        JournalEvent::SegmentClose {
            seg,
            trailing_dropped,
            ..
        } if seg == "s0" => Some(*trailing_dropped),
        _ => None,
    });
    assert!(
        matches!(trailing, Some(1..=2)),
        "trailing_dropped {trailing:?}: the old stream runs until its first frame past the cut"
    );
    assert_eq!(p.active_screen_streams(), 0);
    let proj = ProjectV1::load(&pdir).expect("load");
    check_segments(&proj, &pdir, &*p.decoder());
}

#[test]
fn old_stream_without_trailing_frames_stops_after_the_drain() {
    let dir = tmp("no_trailing");
    let p = platform(Scenario::new().screen(
        "old",
        ScreenScript {
            trailing_after_new_stream: 0,
            ..Default::default()
        },
    ));
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("old", Some(size(320, 180)))),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.switch_source(display_spec("new", Some(size(320, 180))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| s.state() == SessionState::Recording
        && ProjectV1::load(&pdir).is_ok_and(|p| p
            .recording
            .screen
            .segments
            .len()
            == 2)));
    assert_eq!(p.active_screen_streams(), 1);
    s.stop(StopReason::User).expect("stop");
    let trailing = journal(&pdir).iter().find_map(|e| match e {
        JournalEvent::SegmentClose {
            seg,
            trailing_dropped,
            ..
        } if seg == "s0" => Some(*trailing_dropped),
        _ => None,
    });
    assert_eq!(trailing, Some(0));
}

fn switch_failures(next: &[JournalEvent]) -> Vec<SwitchNext> {
    next.iter()
        .filter_map(|e| match e {
            JournalEvent::SwitchFailed { next, .. } => Some(*next),
            _ => None,
        })
        .collect()
}

#[test]
fn start_failing_while_old_runs_retries_stop_then_start() {
    let dir = tmp("retry");
    let p = platform(Scenario::new().screen(
        "shy",
        ScreenScript {
            start_fails: StartFailure::WhileOtherStreamRuns,
            ..Default::default()
        },
    ));
    let obs = Arc::new(Obs::default());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", Some(size(320, 180)))),
        obs.clone(),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 400 * MS);
    s.switch_source(display_spec("shy", Some(size(320, 180))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| ProjectV1::load(&pdir).is_ok_and(|p| p
        .recording
        .screen
        .segments
        .len()
        == 2)));
    assert_eq!(p.active_screen_streams(), 1);
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let ev = journal(&pdir);
    assert_eq!(switch_failures(&ev), vec![SwitchNext::RetryStopThenStart]);
    let proj = ProjectV1::load(&pdir).expect("load");
    check_segments(&proj, &pdir, &*p.decoder());
    let segs = &proj.recording.screen.segments;
    assert_eq!(
        segs[0].end_rec_ns,
        Some(segs[1].start_rec_ns),
        "the hold covers the stop-then-start gap"
    );
    let t0 = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "screen-0")
        .expect("t0");
    let mut r = p.decoder().open_video(&pdir.join(&t0.file)).expect("open");
    let mut last_real = 0;
    let start = proj.recording.start_host_ns;
    while let Some(f) = r.next_frame().expect("frame") {
        let mut code = None;
        f.frame
            .0
            .with_nv12(&mut |v| code = read_code(&v))
            .expect("nv12");
        last_real = last_real.max(i64::from(code.expect("code").pts_ms) * MS - start);
    }
    let gap = segs[1].start_rec_ns - last_real;
    println!("stop-then-start gap: {} ms", gap / MS);
    assert!(
        gap <= 30 * MS + 34 * MS + 20 * MS + ci_slack_ns(),
        "gap {} ms exceeds stop + start latency",
        gap / MS
    );
    assert!(
        !obs.notices()
            .iter()
            .any(|n| matches!(n, Notice::SwitchFailed { .. }))
    );
}

#[test]
fn retry_failing_restores_the_old_source() {
    let dir = tmp("restore");
    let p = platform(Scenario::new().screen(
        "broken",
        ScreenScript {
            start_fails: StartFailure::Always,
            ..Default::default()
        },
    ));
    let obs = Arc::new(Obs::default());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", Some(size(320, 180)))),
        obs.clone(),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 400 * MS);
    s.switch_source(display_spec("broken", None), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| obs.notices().iter().any(|n| matches!(
        n,
        Notice::SwitchFailed { restored: true, .. }
    ))));
    assert_eq!(p.active_screen_streams(), 1);
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let ev = journal(&pdir);
    assert_eq!(
        switch_failures(&ev),
        vec![SwitchNext::RetryStopThenStart, SwitchNext::RestoreOld]
    );
    let proj = ProjectV1::load(&pdir).expect("load");
    let ids: Vec<_> = proj
        .recording
        .screen
        .segments
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, ["s0", "s2"]);
    assert!(
        !pdir.join("tracks/screen-001.sctrk").exists(),
        "prepared file of the failed switch removed"
    );
    assert!(
        proj.recording
            .screen
            .segments
            .iter()
            .all(|s| source_key(&s.source) == "a")
    );
    check_segments(&proj, &pdir, &*p.decoder());
}

/// Regression (ADR-039 review): a restored application segment recorded the crop from when the old
/// segment started, not the one `describe()` returned for the restored stream.
#[test]
fn restored_application_segment_records_the_current_crop() {
    let dir = tmp("restore_crop");
    let crop = |x: f64| RectPt {
        x,
        y: 10.0,
        w: 320.0,
        h: 180.0,
    };
    let p = platform(
        Scenario::new()
            .screen(
                "app:42",
                ScreenScript {
                    size: size(320, 180),
                    describe_crops: vec![crop(10.0), crop(200.0)],
                    ..Default::default()
                },
            )
            .screen(
                "broken",
                ScreenScript {
                    start_fails: StartFailure::Always,
                    ..Default::default()
                },
            ),
    );
    let obs = Arc::new(Obs::default());
    let spec = SourceSpec::Application {
        display: DisplayId("synthetic:main".into()),
        app: AppRef {
            pid: 42,
            bundle_id: None,
        },
    };
    let s = Session::start(as_dyn(&p), request(&dir, spec), obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.switch_source(display_spec("broken", None), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| obs.notices().iter().any(|n| matches!(
        n,
        Notice::SwitchFailed { restored: true, .. }
    ))));
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let crops = |segs: Vec<&SourceDescriptor>| -> Vec<Option<RectPt>> {
        segs.into_iter()
            .map(|d| match d {
                SourceDescriptor::Application { crop_pt, .. } => *crop_pt,
                other => panic!("not an application: {other:?}"),
            })
            .collect()
    };
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(
        segs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["s0", "s2"]
    );
    assert_eq!(
        crops(segs.iter().map(|s| &s.source).collect()),
        vec![Some(crop(10.0)), Some(crop(200.0))]
    );
    let ev = journal(&pdir);
    let opened = ev
        .iter()
        .filter_map(|e| match e {
            JournalEvent::SegmentOpen { source, .. } => Some(source),
            _ => None,
        })
        .collect();
    assert_eq!(crops(opened), vec![Some(crop(10.0)), Some(crop(200.0))]);
    check_segments(&proj, &pdir, &*p.decoder());
}

#[test]
fn idle_new_source_keeps_old_after_first_frame_timeout() {
    let dir = tmp("keep_old");
    let p = platform(Scenario::new().screen(
        "frozen",
        ScreenScript {
            idle_from_start: true,
            ..Default::default()
        },
    ));
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.tuning.switch_first_frame_timeout_ms = 300;
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.switch_source(display_spec("frozen", None), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| obs.notices().iter().any(|n| matches!(
        n,
        Notice::SwitchFailed { restored: true, .. }
    ))));
    assert_eq!(
        p.active_screen_streams(),
        1,
        "never two streams after a switch settles"
    );
    assert_eq!(s.state(), SessionState::Recording);
    sleep_host(&*p, 200 * MS);
    s.stop(StopReason::User).expect("stop");
    assert_eq!(switch_failures(&journal(&pdir)), vec![SwitchNext::KeepOld]);
    assert!(!pdir.join("tracks/screen-001.sctrk").exists());
    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.recording.screen.segments.len(), 1);
    check_segments(&proj, &pdir, &*p.decoder());
}

#[test]
fn source_lost_then_switch() {
    let dir = tmp("lost");
    let p = platform(Scenario::new().screen(
        "lost",
        ScreenScript {
            lost_after_ns: Some(600 * MS),
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let obs = Arc::new(Obs::default());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("lost", None)),
        obs.clone(),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    assert!(wait_for(|| obs
        .notices()
        .iter()
        .any(|n| matches!(n, Notice::SourceLost { .. }))));
    assert_eq!(p.active_screen_streams(), 0);
    assert_eq!(
        s.state(),
        SessionState::Recording,
        "audio and camera continue"
    );
    sleep_host(&*p, 300 * MS);
    s.switch_source(display_spec("b", Some(size(256, 144))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| ProjectV1::load(&pdir).is_ok_and(|p| p
        .recording
        .screen
        .segments
        .len()
        == 2)));
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs[0].end_reason, Some(EndReason::SourceLost));
    assert!(
        segs[1].start_rec_ns >= segs[0].end_rec_ns.expect("end") + 200 * MS,
        "a held gap between the segments"
    );
    assert_eq!(segs[1].end_reason, Some(EndReason::RecordStop));
    check_segments(&proj, &pdir, &*p.decoder());
    assert!(
        journal(&pdir)
            .iter()
            .any(|e| matches!(e, JournalEvent::SourceLost { seg, .. } if seg == "s0"))
    );
}

#[test]
fn lost_system_audio_is_told_and_the_recording_goes_on() {
    let dir = tmp("system_audio_lost");
    let p = platform(
        Scenario::new()
            .system_audio(Some(mic()))
            .at(300 * MS, ScriptedEvent::SystemAudioLost),
    );
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.system_audio = SystemAudioMode::All;
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let lost = |n: &Notice| matches!(n, Notice::SystemAudioLost { .. });
    assert!(wait_for(|| obs.notices().iter().any(lost)));
    assert_eq!(s.state(), SessionState::Recording);
    s.stop(StopReason::User).expect("stop");
}

#[test]
fn device_lost_finishes_that_track_and_continues() {
    let dir = tmp("device_lost");
    let p = platform(
        Scenario::new()
            .mic(Some(mic()))
            .camera(Some(VideoScript {
                size: size(160, 120),
                fps: 30,
            }))
            .at(500 * MS, ScriptedEvent::DeviceLost(DeviceKind::Mic)),
    );
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    assert!(wait_for(|| obs.notices().iter().any(|n| matches!(
        n,
        Notice::DeviceLost {
            kind: DeviceKind::Mic,
            ..
        }
    ))));
    assert_eq!(s.state(), SessionState::Recording);
    sleep_host(&*p, 600 * MS);
    s.stop(StopReason::User).expect("stop");
    let ev = journal(&pdir);
    let lost = ev
        .iter()
        .position(|e| {
            matches!(
                e,
                JournalEvent::Device {
                    change: sc_core::journal::DeviceChange::Lost,
                    ..
                }
            )
        })
        .expect("device lost");
    let fin = ev
        .iter()
        .position(
            |e| matches!(e, JournalEvent::TrackFinished { track_id, .. } if track_id == "mic"),
        )
        .expect("mic finished");
    let stop = ev
        .iter()
        .position(|e| matches!(e, JournalEvent::Stop { .. }))
        .expect("stop");
    assert!(lost < fin && fin < stop);
    let proj = ProjectV1::load(&pdir).expect("load");
    let d = proj.duration_ns().expect("d");
    let mic_t = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic")
        .expect("mic");
    let cam_t = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "camera")
        .expect("camera");
    assert!(mic_t.duration_ns.expect("mic d") < d - 400 * MS);
    assert!(cam_t.duration_ns.expect("cam d") > d - 100 * MS);
}

#[test]
fn another_microphone_and_camera_carry_on_in_the_same_files() {
    let dir = tmp("switch_devices");
    let p = platform(
        Scenario::new()
            .mic(Some(mic()))
            .camera(Some(VideoScript {
                size: size(160, 90),
                fps: 30,
            }))
            .other_mic(AudioScript {
                rate: 44_100,
                channels: 2,
                ..mic()
            })
            .other_camera(VideoScript {
                size: size(160, 120),
                fps: 30,
            })
            .at(600 * MS, ScriptedEvent::DeviceLost(DeviceKind::Mic)),
    );
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    let change = |kind, id: &str| {
        s.switch_device(kind, id)
            .expect("live")
            .recv()
            .expect("reply")
    };

    assert!(change(DeviceKind::Camera, "no-such-camera").is_err());
    let name = change(DeviceKind::Camera, sc_platform::synthetic::OTHER_CAMERA_ID);
    assert_eq!(name.expect("camera"), "Synthetic Camera 2");
    assert!(wait_for(|| obs
        .notices()
        .iter()
        .any(|n| matches!(n, Notice::DeviceLost { .. }))));
    sleep_host(&*p, 300 * MS);
    let name = change(DeviceKind::Mic, sc_platform::synthetic::OTHER_MIC_ID);
    assert_eq!(name.expect("mic"), "Synthetic Mic 2");
    sleep_host(&*p, 600 * MS);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    let d = proj.duration_ns().expect("d");
    let tracks = &proj.recording.tracks;
    let (cams, mics): (Vec<_>, Vec<_>) = tracks
        .iter()
        .filter(|t| t.id.starts_with("camera") || t.id.starts_with("mic"))
        .partition(|t| t.id == "camera");
    assert_eq!((cams.len(), mics.len()), (1, 1), "one file each");
    for t in [cams[0], mics[0]] {
        assert!(
            t.duration_ns.expect("duration") > d - 150 * MS,
            "{} goes on to the end: {:?} of {d}",
            t.id,
            t.duration_ns
        );
    }
    let a = mics[0].audio.as_ref().expect("audio");
    assert_eq!((a.sample_rate, a.channels), (mic().rate, mic().channels));
    let mut r = p
        .decoder()
        .open_video(&pdir.join(&cams[0].file))
        .expect("open");
    let mut frames = 0;
    while let Some(f) = r.next_frame().expect("frame") {
        assert_eq!(f.frame.0.size(), size(160, 90));
        frames += 1;
    }
    assert!(frames > 30, "{frames}");
    let connected = journal(&pdir)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                JournalEvent::Device {
                    change: sc_core::journal::DeviceChange::Connected,
                    ..
                }
            )
        })
        .count();
    assert_eq!(connected, 2);
}

#[test]
fn a_recording_without_a_camera_has_none_to_change() {
    let dir = tmp("switch_none");
    let p = platform(Scenario::new().other_camera(VideoScript {
        size: size(160, 120),
        fps: 30,
    }));
    let req = request(&dir, display_spec("a", Some(size(320, 180))));
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let r = s
        .switch_device(DeviceKind::Camera, sc_platform::synthetic::OTHER_CAMERA_ID)
        .expect("live")
        .recv()
        .expect("reply");
    assert!(r.expect_err("no camera").to_string().contains("no camera"));
    s.stop(StopReason::User).expect("stop");
}

#[test]
fn sleep_stops_and_finalizes() {
    let dir = tmp("sleep");
    let p = platform(Scenario::new().at(600 * MS, ScriptedEvent::WillSleep));
    let obs = Arc::new(Obs::default());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", Some(size(320, 180)))),
        obs.clone(),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    assert!(wait_for(|| matches!(
        s.state(),
        SessionState::Finalized { .. }
    )));
    assert!(obs.notices_at_end().contains(&Notice::StoppedForSleep));
    assert!(
        s.switch_source(display_spec("b", None), Via::OwnChooser)
            .is_err()
    );
    let sum = s
        .stop(StopReason::User)
        .expect("summary of the self-stopped recording");
    assert_eq!(sum.project_dir, pdir);
    assert!(matches!(
        journal(&pdir).last(),
        Some(JournalEvent::Stop {
            reason: StopReason::Sleep,
            ..
        })
    ));
    assert_eq!(
        ProjectV1::load(&pdir).expect("load").state,
        ProjectState::Finalized
    );
    assert!(!pdir.join(".lock").exists());
}

#[test]
fn low_disk_warns_then_stops() {
    let dir = tmp("disk");
    let gb = 1_000_000_000u64;
    let p = platform(Scenario::new().disk(DiskScript::Linear {
        start: 25 * gb / 10,
        bytes_per_s: -(gb as i64),
    }));
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.tuning.disk_warn_bytes = 2 * gb;
    req.tuning.disk_stop_bytes = gb;
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    assert!(wait_for(|| matches!(
        s.state(),
        SessionState::Finalized { .. }
    )));
    let n = obs.notices_at_end();
    let low = n
        .iter()
        .position(|x| matches!(x, Notice::DiskLow { .. }))
        .expect("disk low");
    let stopped = n
        .iter()
        .position(|x| *x == Notice::StoppedForDisk)
        .expect("stopped");
    assert!(low < stopped);
    assert!(matches!(
        journal(&pdir).last(),
        Some(JournalEvent::Stop {
            reason: StopReason::Disk,
            ..
        })
    ));
    s.stop(StopReason::User).expect("summary");
}

#[test]
fn not_enough_disk_to_start() {
    let dir = tmp("disk_start");
    let p = platform(Scenario::new().disk(DiskScript::Constant(600_000_000)));
    let r = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", None)),
        Arc::new(Obs::default()),
    );
    assert!(matches!(r, Err(Error::State(_))), "{r:?}");
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
}

#[test]
fn denied_screen_permission_fails_fast_without_a_folder() {
    let dir = tmp("denied");
    let p = platform(Scenario::new().permissions(
        PermissionStatus::Denied,
        PermissionStatus::Granted,
        PermissionStatus::Granted,
    ));
    let r = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", None)),
        Arc::new(Obs::default()),
    );
    assert!(
        matches!(
            r,
            Err(Error::Platform(PError::PermissionDenied(
                PermissionKind::Screen
            )))
        ),
        "{r:?}"
    );
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
    let p = platform(Scenario::new().mic(Some(mic())).permissions(
        PermissionStatus::Granted,
        PermissionStatus::Granted,
        PermissionStatus::Denied,
    ));
    let mut req = request(&dir, display_spec("a", None));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let r = Session::start(as_dyn(&p), req, Arc::new(Obs::default()));
    assert!(
        matches!(
            r,
            Err(Error::Platform(PError::PermissionDenied(
                PermissionKind::Microphone
            )))
        ),
        "{r:?}"
    );
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
}

#[test]
fn start_timeout_removes_the_folder() {
    let dir = tmp("start_timeout");
    let p = platform(Scenario::new().screen(
        "frozen",
        ScreenScript {
            idle_from_start: true,
            ..Default::default()
        },
    ));
    let mut req = request(&dir, display_spec("frozen", None));
    req.tuning.start_timeout_ms = 300;
    let r = Session::start(as_dyn(&p), req, Arc::new(Obs::default()));
    assert!(
        matches!(r, Err(Error::Platform(PError::Timeout(_)))),
        "{r:?}"
    );
    assert_eq!(std::fs::read_dir(&dir).expect("dir").count(), 0);
    assert_eq!(p.active_screen_streams(), 0);
}

#[test]
fn original_ratio_comes_from_the_first_frame() {
    let dir = tmp("ratio");
    let p = platform(
        Scenario::new()
            .screen(
                "retina",
                ScreenScript {
                    first_frame_size: Some(size(640, 400)),
                    ..Default::default()
                },
            )
            .screen(
                "odd",
                ScreenScript {
                    first_frame_size: Some(size(288, 160)),
                    ..Default::default()
                },
            ),
    );
    let mut req = request(&dir, display_spec("retina", Some(size(320, 180))));
    req.canvas.aspect = Aspect::Original;
    req.canvas.ratio = Ratio::new(16, 9);
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.switch_source(display_spec("odd", Some(size(320, 180))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| ProjectV1::load(&pdir).is_ok_and(|p| p
        .recording
        .screen
        .segments
        .len()
        == 2)));
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.output.canvas.ratio, Ratio::new(8, 5));
    assert_eq!(proj.recording.screen.segments[0].frame_px, size(640, 400));
    assert_eq!(proj.recording.screen.segments[1].frame_px, size(288, 160));
    check_segments(&proj, &pdir, &*p.decoder());
    let log = std::fs::read_to_string(pdir.join("session.log")).expect("log");
    assert!(log.contains("writer recreated"));
}

#[test]
fn audio_gaps_are_filled_and_overlaps_trimmed() {
    let dir = tmp("audio_gaps");
    let script = AudioScript {
        gaps: vec![(500 * MS, 40 * MS)],
        overlaps: vec![(900 * MS, 5 * MS)],
        ..mic()
    };
    let p = platform(Scenario::new().mic(Some(script)));
    let obs = Arc::new(Obs::default());
    let mut req = request(&dir, display_spec("a", Some(size(320, 180))));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 1500 * MS);
    s.stop(StopReason::User).expect("stop");
    let ev = journal(&pdir);
    let kinds: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            JournalEvent::AudioGap {
                track,
                kind,
                dur_ns,
                ..
            } if track == "mic" => Some((*kind, *dur_ns)),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        vec![(GapKind::Gap, 40 * MS), (GapKind::Overlap, 5 * MS)]
    );
    assert!(obs.notices().iter().any(|n| matches!(n, Notice::AudioGap { track: AudioTrackKind::Mic, dur_ns } if *dur_ns == 40 * MS)));
    let proj = ProjectV1::load(&pdir).expect("load");
    let t = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic")
        .expect("mic");
    assert_eq!(t.health.gaps.len(), 1);
    assert_eq!(t.health.gaps[0].dur_ns, 40 * MS);
    let end = t.first_sample_offset_ns + t.duration_ns.expect("d");
    assert!(
        (end - proj.duration_ns().expect("d")).abs() < 30 * MS + ci_slack_ns(),
        "mic ends at {end}"
    );
}

#[test]
fn exclusions_and_app_audio_follow_the_session() {
    let dir = tmp("exclusions");
    let p = platform(
        Scenario::new()
            .system_audio(Some(AudioScript {
                channels: 2,
                ..mic()
            }))
            .at(300 * MS, ScriptedEvent::OwnWindowsChanged),
    );
    let app = AppRef {
        pid: 42,
        bundle_id: None,
    };
    let mut req = request(
        &dir,
        SourceSpec::Application {
            display: DisplayId("synthetic:main".into()),
            app: app.clone(),
        },
    );
    req.system_audio = SystemAudioMode::App;
    req.exclude = vec![WindowId(7)];
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    assert!(wait_for(|| !p.exclusion_updates().is_empty()));
    s.set_exclusions(vec![WindowId(7), WindowId(9)])
        .expect("set exclusions");
    let ups = p.exclusion_updates();
    assert_eq!(ups[0].1, vec![WindowId(7)]);
    assert_eq!(ups.last().expect("last").1, vec![WindowId(7), WindowId(9)]);
    s.switch_source(display_spec("b", Some(size(320, 180))), Via::OwnChooser)
        .expect("switch");
    assert!(wait_for(|| p.followed_apps().len() >= 2));
    s.stop(StopReason::User).expect("stop");
    assert_eq!(p.followed_apps(), vec![Some(app), None]);
}

#[test]
fn discard_removes_the_project() {
    let dir = tmp("discard");
    let p = platform(Scenario::new());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", Some(size(320, 180)))),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 200 * MS);
    s.discard().expect("discard");
    assert!(!pdir.exists());
    assert_eq!(p.active_screen_streams(), 0);
}

#[test]
fn dropping_a_session_finalizes_it() {
    let dir = tmp("drop");
    let p = platform(Scenario::new());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", Some(size(320, 180)))),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 200 * MS);
    drop(s);
    assert!(matches!(
        journal(&pdir).last(),
        Some(JournalEvent::Stop {
            reason: StopReason::Quit,
            ..
        })
    ));
    assert_eq!(p.active_screen_streams(), 0);
}

/// Regression (wp-e2e-cli): the session log had no record of the requested settings, so a run
/// with `--no-cursor` could not be checked from its project folder.
#[test]
fn session_log_records_the_config() {
    let dir = tmp("config_log");
    let p = platform(Scenario::new().screen(
        "main",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let mut req = request(&dir, display_spec("main", None));
    req.show_cursor = false;
    req.resolution = Resolution::OneX;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let log = std::fs::read_to_string(pdir.join("session.log")).expect("log");
    let line = log
        .lines()
        .find(|l| l.contains(" INFO config {"))
        .unwrap_or_else(|| panic!("no config line in {log}"));
    assert!(line.contains(r#""cursor":false"#), "{line}");
    assert!(line.contains(r#""resolution":"1x""#), "{line}");
    assert!(line.contains(r#""system_audio":"off""#), "{line}");
}

/// Regression (wp-e2e-cli): continuous audio ended where its last buffer ended (system audio
/// 40–60 ms before the stop on the M3 Pro); it now reaches the stop, padded with silence.
#[test]
fn audio_tracks_reach_the_stop() {
    let dir = tmp("audio_tail");
    let p = platform(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .mic(Some(AudioScript {
                buffer_frames: 4800,
                ..mic()
            })),
    );
    let mut req = request(&dir, display_spec("main", None));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 1250 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let dur = proj.duration_ns().expect("duration");
    let mic = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic")
        .expect("mic track");
    let end = mic.first_sample_offset_ns + mic.duration_ns.expect("mic duration");
    assert!(
        (end - dur).abs() <= MS,
        "mic ends at {end} ns, recording at {dur} ns"
    );
}

/// `(file time, frames)` of every silence written to a `.sctrk` track.
fn silences(file: &Path) -> Vec<(i64, u32)> {
    let bytes = std::fs::read(file).expect("track");
    let mut rest = &bytes[bytes.iter().position(|b| *b == b'\n').expect("header") + 1..];
    let mut out = Vec::new();
    while let Some((len, body)) = rest.split_first_chunk::<4>() {
        let (body, next) = body.split_at(u32::from_le_bytes(*len) as usize);
        if body[0] == 3 {
            let at = i64::from_le_bytes(body[1..9].try_into().expect("time"));
            let frames = u32::from_le_bytes(body[9..13].try_into().expect("frames"));
            out.push((at, frames));
        }
        rest = next;
    }
    out
}

#[test]
fn stopping_after_a_long_pause_fills_the_sound_in_pieces() {
    let dir = tmp("pause_then_stop");
    let p = platform(
        Scenario::new()
            .time_scale(10.0)
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .mic(Some(AudioScript {
                channels: 4,
                buffer_frames: 4_800,
                ..mic()
            })),
    );
    let mut req = request(&dir, display_spec("main", None));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 1_000 * MS);
    s.pause().expect("pause");
    sleep_host(&*p, 14_000 * MS);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    let track = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.id == "mic")
        .expect("mic track");
    assert_eq!(
        track.audio.as_ref().map(|a| a.channels),
        Some(1),
        "an interface's inputs are mixed"
    );
    let silent = silences(&pdir.join(&track.file));
    let whole: u64 = silent.iter().map(|(_, n)| u64::from(*n)).sum();
    assert!(whole > 13 * 48_000, "{silent:?}");
    assert!(silent.iter().all(|(_, n)| *n <= 4 * 48_000), "{silent:?}");
    let end = track.first_sample_offset_ns + track.duration_ns.expect("mic duration");
    let stop = proj.duration_ns().expect("duration");
    assert!((end - stop).abs() <= MS, "mic ends at {end}, want {stop}");
}

/// Invariant behind two live bugs (wp-e2e-cli, `just e2e` steps 4 and 14): s0 started at the
/// first frame's offset instead of 0, and frames arriving after the stop time pushed the last
/// segment past the recording's end. The synthetic platform cannot produce either race, so this
/// only guards the invariant; the e2e run is the reproducer.
#[test]
fn segments_span_exactly_zero_to_the_stop() {
    for i in 0..5 {
        let dir = tmp(&format!("span_{i}"));
        let p = platform(Scenario::new().screen(
            "main",
            ScreenScript {
                size: size(320, 180),
                ..Default::default()
            },
        ));
        let s = Session::start(
            as_dyn(&p),
            request(&dir, display_spec("main", None)),
            Arc::new(Obs::default()),
        )
        .expect("start");
        let pdir = s.project_dir().to_path_buf();
        sleep_host(&*p, (400 + 37 * i) * MS);
        s.stop(StopReason::User).expect("stop");
        let proj = ProjectV1::load(&pdir).expect("load");
        let segs = &proj.recording.screen.segments;
        assert_eq!(segs[0].start_rec_ns, 0, "{segs:?}");
        assert_eq!(
            segs.last().and_then(|s| s.end_rec_ns),
            proj.duration_ns(),
            "{segs:?}"
        );
    }
}

/// Regression (CI cli `synthetic_record_with_switch`): `record --duration 3` exported 3.066 s,
/// because the stop was taken when the late caller got to it, not at the requested length. With
/// `duration_ns` the length is exact however late the stop comes, and the segments still tile it.
#[test]
fn duration_is_exact_when_the_stop_comes_late() {
    let runs: Vec<_> = (0..4i64)
        .map(|i| {
            std::thread::spawn(move || {
                let dir = tmp(&format!("late_stop_{i}"));
                let p = platform(
                    Scenario::new()
                        .screen(
                            "a",
                            ScreenScript {
                                size: size(320, 180),
                                ..Default::default()
                            },
                        )
                        .screen(
                            "b",
                            ScreenScript {
                                size: size(256, 144),
                                ..Default::default()
                            },
                        )
                        .mic(Some(mic())),
                );
                let want = (900 + 37 * i) * MS;
                let mut req = request(&dir, display_spec("a", None));
                req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
                req.duration_ns = Some(want);
                let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
                let pdir = s.project_dir().to_path_buf();
                sleep_host(&*p, 400 * MS);
                s.switch_source(display_spec("b", None), Via::OwnChooser)
                    .expect("switch");
                sleep_host(&*p, want - 400 * MS + (100 + 150 * i) * MS);
                let sum = s.stop(StopReason::Duration).expect("stop");
                assert_eq!(sum.duration_ns, want);
                let proj = ProjectV1::load(&pdir).expect("load");
                assert_eq!(proj.duration_ns(), Some(want));
                assert_eq!(
                    proj.recording.stop_host_ns,
                    Some(proj.recording.start_host_ns + want)
                );
                let segs = &proj.recording.screen.segments;
                assert_eq!(segs[0].start_rec_ns, 0, "{segs:?}");
                for w in segs.windows(2) {
                    assert_eq!(w[0].end_rec_ns, Some(w[1].start_rec_ns), "{segs:?}");
                }
                assert_eq!(
                    segs.last().and_then(|s| s.end_rec_ns),
                    Some(want),
                    "{segs:?}"
                );
                check_segments(&proj, &pdir, &*p.decoder());
                let mic = proj
                    .recording
                    .tracks
                    .iter()
                    .find(|t| t.id == "mic")
                    .expect("mic track");
                let end = mic.first_sample_offset_ns + mic.duration_ns.expect("mic duration");
                assert!((end - want).abs() <= MS, "mic ends at {end}, want {want}");
            })
        })
        .collect();
    for r in runs {
        r.join().expect("run");
    }
}

fn screen_health(p: &ProjectV1) -> TrackHealth {
    p.recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Screen)
        .expect("a screen track")
        .health
        .clone()
}

/// Track files whose encoder takes `delay` to start, as a cold hardware encoder can.
struct SlowVideo {
    delay: Duration,
    /// Video files asked for so far.
    asked: AtomicUsize,
}

impl SlowVideo {
    fn platform(delay: Duration, s: Scenario) -> (Arc<SlowVideo>, Arc<SyntheticPlatform>) {
        let w = Arc::new(SlowVideo {
            delay,
            asked: AtomicUsize::new(0),
        });
        let p = SyntheticPlatform::with_writers(s, w.clone(), Arc::new(SctrkDecoder));
        (w, p)
    }

    fn wait_asked(&self, n: usize) {
        assert!(
            wait_for(|| self.asked.load(Ordering::SeqCst) == n),
            "{n} video files were never asked for"
        );
    }
}

impl WriterFactory for SlowVideo {
    fn extension(&self) -> &'static str {
        SctrkWriterFactory.extension()
    }
    fn video(&self, path: &Path, spec: &VideoWriterSpec) -> PResult<Box<dyn TrackWriter>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        SctrkWriterFactory.video(path, spec)
    }
    fn audio(&self, path: &Path, spec: &AudioWriterSpec) -> PResult<Box<dyn TrackWriter>> {
        SctrkWriterFactory.audio(path, spec)
    }
    fn encode_benchmark(
        &self,
        size: SizePx,
        fps: u32,
        frames: u32,
        codec: VideoCodec,
    ) -> PResult<f64> {
        SctrkWriterFactory.encode_benchmark(size, fps, frames, codec)
    }
}

#[test]
fn a_stop_while_the_first_encoder_starts_keeps_the_section() {
    let dir = tmp("stop_before_section");
    let (slow, p) = SlowVideo::platform(
        Duration::from_millis(500),
        Scenario::new().screen(
            "main",
            ScreenScript {
                size: size(320, 180),
                ..Default::default()
            },
        ),
    );
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("main", None)),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    slow.wait_asked(1);
    sleep_host(&*p, 100 * MS);
    let sum = s.stop(StopReason::User).expect("stop");
    assert_eq!(sum.segments, 1);
    let proj = ProjectV1::load(&pdir).expect("load");
    let seg = &proj.recording.screen.segments[0];
    assert_eq!(
        (seg.start_rec_ns, seg.end_rec_ns, seg.end_reason),
        (0, proj.duration_ns(), Some(EndReason::RecordStop))
    );
    check_segments(&proj, &pdir, &*p.decoder());
}

#[test]
fn a_source_lost_while_the_first_encoder_starts_is_told() {
    let dir = tmp("lost_before_section");
    let (slow, p) = SlowVideo::platform(
        Duration::from_millis(900),
        Scenario::new().screen(
            "lost",
            ScreenScript {
                lost_after_ns: Some(200 * MS),
                size: size(320, 180),
                ..Default::default()
            },
        ),
    );
    let obs = Arc::new(Obs::default());
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("lost", None)),
        obs.clone(),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    slow.wait_asked(1);
    assert!(wait_for(|| obs
        .notices()
        .iter()
        .any(|n| matches!(n, Notice::SourceLost { .. }))));
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].end_reason, Some(EndReason::SourceLost));
}

#[test]
fn a_stop_while_a_switched_source_opens_keeps_both_sections() {
    let dir = tmp("stop_before_second_section");
    let (slow, p) = SlowVideo::platform(
        Duration::from_millis(400),
        Scenario::new()
            .screen(
                "a",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .screen(
                "b",
                ScreenScript {
                    size: size(256, 144),
                    first_frame_size: Some(size(320, 240)),
                    ..Default::default()
                },
            ),
    );
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("a", None)),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 700 * MS);
    s.switch_source(display_spec("b", None), Via::OwnChooser)
        .expect("switch");
    // The third file is the second source's again, at the size its frames really have.
    slow.wait_asked(3);
    sleep_host(&*p, 100 * MS);
    let sum = s.stop(StopReason::User).expect("stop");
    assert_eq!(sum.segments, 2);
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs[0].end_rec_ns, Some(segs[1].start_rec_ns));
    assert_eq!(segs[0].end_reason, Some(EndReason::UserSwitch));
    assert_eq!(segs[1].end_rec_ns, proj.duration_ns());
    check_segments(&proj, &pdir, &*p.decoder());
}

#[test]
fn frames_that_arrive_while_the_first_encoder_starts_are_counted() {
    let dir = tmp("slow_first_encoder");
    let (_, p) = SlowVideo::platform(
        Duration::from_millis(500),
        Scenario::new().screen(
            "main",
            ScreenScript {
                size: size(320, 180),
                ..Default::default()
            },
        ),
    );
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("main", None)),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 1000 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let frames = check_segments(&proj, &pdir, &*p.decoder()) as i64;
    let health = screen_health(&proj);
    let dur = proj.duration_ns().expect("duration");
    assert!(
        health.dropped >= 5 && frames + health.dropped as i64 >= (dur - ci_slack_ns()) / (34 * MS),
        "{frames} screen frames in {dur} ns, health {health:?}"
    );
}

/// A stop before the requested length ends the recording at the stop.
#[test]
fn stop_before_the_duration_ends_there() {
    let dir = tmp("early_stop");
    let p = platform(Scenario::new().screen(
        "main",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let mut req = request(&dir, display_spec("main", None));
    req.duration_ns = Some(10_000 * MS);
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 500 * MS);
    let sum = s.stop(StopReason::User).expect("stop");
    assert!(
        sum.duration_ns >= 500 * MS && sum.duration_ns < 5_000 * MS,
        "{}",
        sum.duration_ns
    );
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs.last().and_then(|s| s.end_rec_ns), proj.duration_ns());
    check_segments(&proj, &pdir, &*p.decoder());
}

/// Hosted CI runners are slow and shared: real-time limits get 100 ms more there.
fn ci_slack_ns() -> i64 {
    if std::env::var_os("CI").is_some() {
        150 * MS
    } else {
        0
    }
}

fn phone(camera: bool) -> sc_core::remote_capture::RemoteCapture {
    sc_core::remote_capture::RemoteCapture {
        device_id: "phone-1".into(),
        device_name: "iPhone".into(),
        model: "iPhone16,1".into(),
        session: "s1".into(),
        mic: false,
        camera,
        lens: None,
        state: sc_core::remote_capture::RemoteCaptureState::Pending,
        tracks: Vec::new(),
        ended: None,
        sync: None,
        extra: sc_core::project::Extra::new(),
    }
}

/// ADR-086: a phone camera merged after the recording keeps the placements made while recording.
#[test]
fn keys_without_a_camera_place_the_phone_camera_and_are_recovered() {
    let dir = tmp("keys_without_camera");
    let p = platform(Scenario::new().time_scale(2.0));
    let mut req = request(&dir, display_spec("main", None));
    let first = sc_core::project::CameraKey::default_placement();
    req.camera_key = Some(first.clone());
    req.keys_without_camera = true;
    req.remote = vec![phone(true)];
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    let live = ProjectV1::load(&pdir).expect("project.json while recording");
    assert_eq!(live.recording.remote_captures, vec![phone(true)]);
    assert_eq!(s.start_host_ns(), Some(live.recording.start_host_ns));
    sleep_host(&*p, 300 * MS);
    let mut moved = first.clone();
    moved.center_norm.x = 0.2;
    s.camera_key(moved).expect("key");
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    assert!(
        !proj
            .recording
            .tracks
            .iter()
            .any(|t| t.kind == sc_core::project::TrackKind::Camera)
    );
    let o = &proj.camera_layout.overlays;
    assert_eq!(o.len(), 1, "{o:?}");
    assert_eq!(
        (o[0].id.as_str(), o[0].track_id.as_str()),
        ("cam0", "camera")
    );
    let keys = o[0].keyframes.clone();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0].t_rec_ns, 0);
    assert_eq!(keys[1].center_norm.x, 0.2);

    let mut crashed = proj.clone();
    crashed.state = ProjectState::Recording;
    crashed.camera_layout.overlays.clear();
    crashed.save(&pdir).expect("save");
    let r = recover_project(&pdir, &*p.decoder()).expect("recover");
    assert_eq!(r.outcome, Outcome::Recovered, "{r:?}");
    let back = ProjectV1::load(&pdir).expect("load");
    assert_eq!(back.camera_layout.overlays[0].track_id, "camera");
    assert_eq!(back.camera_layout.overlays[0].keyframes, keys);
    assert_eq!(back.recording.remote_captures, vec![phone(true)]);
}

/// Without a phone camera, placements are ignored as before, even when asked for.
#[test]
fn keys_without_a_camera_need_a_phone_camera() {
    let dir = tmp("keys_no_phone_camera");
    let p = platform(Scenario::new().time_scale(2.0));
    let mut req = request(&dir, display_spec("main", None));
    req.camera_key = Some(sc_core::project::CameraKey::default_placement());
    req.remote = vec![phone(false)];
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    assert!(proj.camera_layout.overlays.is_empty());
    assert_eq!(proj.recording.remote_captures, vec![phone(false)]);
}

#[test]
fn camera_keys_are_recorded_journaled_and_recovered() {
    let dir = tmp("camera_keys");
    let p = platform(Scenario::new().time_scale(2.0).camera(Some(VideoScript {
        size: size(320, 240),
        fps: 30,
    })));
    let mut req = request(&dir, display_spec("main", None));
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    let first = sc_core::project::CameraKey::default_placement();
    req.camera_key = Some(first.clone());
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    let mut moved = first.clone();
    moved.center_norm.x = 0.2;
    s.camera_key(moved.clone()).expect("key");
    let mut dragged = moved.clone();
    dragged.center_norm.x = 0.25;
    s.camera_key(dragged.clone()).expect("key");
    sleep_host(&*p, 300 * MS);
    let mut hidden = dragged.clone();
    hidden.visible = false;
    hidden.easing = sc_core::project::Easing::Step;
    s.camera_key(hidden).expect("key");
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    let o = &proj.camera_layout.overlays;
    assert_eq!(o.len(), 1, "{o:?}");
    assert_eq!(o[0].track_id, "camera");
    let keys = &o[0].keyframes;
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0].t_rec_ns, 0);
    assert!(
        keys[1].t_rec_ns > 0
            && keys[2].t_rec_ns >= keys[1].t_rec_ns
            && keys[3].t_rec_ns > keys[2].t_rec_ns,
        "{keys:?}"
    );
    assert_eq!(keys[1].center_norm.x, 0.2);
    assert_eq!(
        keys[1].easing,
        sc_core::project::Easing::Step,
        "a key after a pause is a jump"
    );
    assert_eq!(keys[2].center_norm.x, 0.25);
    assert_eq!(
        keys[2].easing,
        sc_core::project::Easing::Linear,
        "a key right after another is motion"
    );
    assert!(!keys[3].visible);
    let at = |t| sc_core::camera::camera_at(keys, t);
    let before_move = at(keys[1].t_rec_ns / 2).expect("shown");
    assert_eq!(
        before_move.pose.center.x, first.center_norm.x,
        "the camera holds still until the move"
    );
    assert!(at(keys[1].t_rec_ns).is_some());
    assert!(
        at(keys[3].t_rec_ns).is_none(),
        "hidden from the last key on"
    );

    let journaled: usize = journal(&pdir)
        .iter()
        .map(|e| match e {
            JournalEvent::CameraKeys { keys } => keys.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(journaled, 4, "every key reaches the journal");

    let mut crashed = proj.clone();
    crashed.state = ProjectState::Recording;
    crashed.camera_layout.overlays.clear();
    crashed.save(&pdir).expect("save");
    let r = recover_project(&pdir, &*p.decoder()).expect("recover");
    assert_eq!(r.outcome, Outcome::Recovered, "{r:?}");
    let back = ProjectV1::load(&pdir).expect("load");
    assert_eq!(
        back.camera_layout.overlays[0].keyframes, *keys,
        "rebuilt from the journal"
    );
}

#[test]
fn markers_survive_finalize_and_crash_recovery() {
    let dir = tmp("markers");
    let p = platform(Scenario::new().screen(
        "main",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("main", None)),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    let m1 = s.mark(None, None).expect("mark");
    assert_eq!(m1.id, "m1");
    assert!(m1.t_rec_ns >= 300 * MS, "{m1:?}");
    sleep_host(&*p, 200 * MS);
    s.pause().expect("pause");
    sleep_host(&*p, 300 * MS);
    let m2 = s
        .mark(Some("Intro done".into()), Some("phone-1".into()))
        .expect("mark while paused");
    s.resume().expect("resume");
    sleep_host(&*p, 200 * MS);
    let m3 = s.mark(Some("  ".into()), None).expect("mark");
    assert_eq!(s.markers(), 3);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    let pause = &proj.recording.pauses[0];
    let start = proj.recording.start_host_ns;
    assert_eq!(
        m2.t_rec_ns,
        pause.start_host_ns - start,
        "a marker placed while paused sits at the pause's start"
    );
    assert_eq!(m2.label.as_deref(), Some("Intro done"));
    assert_eq!(m2.source_device_id.as_deref(), Some("phone-1"));
    assert_eq!(m3.label, None, "a blank label is no label");
    assert!(m3.t_rec_ns > pause.end_host_ns - start, "{m3:?}");
    assert_eq!(proj.recording.markers, vec![m1, m2, m3]);
    let journaled = journal(&pdir)
        .iter()
        .filter(|e| matches!(e, JournalEvent::Mark { .. }))
        .count();
    assert_eq!(journaled, 3, "every marker reaches the journal");

    let mut crashed = proj.clone();
    crashed.state = ProjectState::Recording;
    crashed.recording.markers.clear();
    crashed.save(&pdir).expect("save");
    let r = recover_project(&pdir, &*p.decoder()).expect("recover");
    assert_eq!(r.outcome, Outcome::Recovered, "{r:?}");
    let back = ProjectV1::load(&pdir).expect("load");
    assert_eq!(
        back.recording.markers, proj.recording.markers,
        "rebuilt from the journal"
    );
}

#[test]
fn pause_cuts_the_paused_time_out_of_the_timeline() {
    let dir = tmp("pause");
    let p = platform(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .mic(Some(mic())),
    );
    let mut req = request(&dir, display_spec("main", None));
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let obs = Arc::new(Obs::default());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 800 * MS);
    let before_pause = p.host_now().0;
    let paused_at = s.pause().expect("pause");
    assert!(s.paused());
    assert_eq!(
        s.pause().expect("pausing twice is a no-op"),
        paused_at,
        "a second pause reports the first"
    );
    sleep_host(&*p, 1000 * MS);
    let resumed_at = s.resume().expect("resume");
    let after_resume = p.host_now().0;
    assert!(!s.paused());
    assert_eq!(s.resume().expect("resuming twice is a no-op"), resumed_at);
    sleep_host(&*p, 800 * MS);
    let sum = s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.recording.pauses.len(), 1);
    let pause = &proj.recording.pauses[0];
    assert_eq!(
        (pause.start_host_ns, pause.end_host_ns),
        (paused_at, resumed_at),
        "pause and resume return the saved times"
    );
    let paused = pause.end_host_ns - pause.start_host_ns;
    assert!(
        paused >= 1000 * MS - 5 * MS && paused <= after_resume - before_pause,
        "paused {paused} ns, calls spanned {} ns",
        after_resume - before_pause
    );
    assert_eq!(proj.edl.clips.len(), 2, "{:?}", proj.edl.clips);
    let start = proj.recording.start_host_ns;
    assert_eq!(proj.edl.clips[0].src_in_rec_ns, 0);
    assert_eq!(
        proj.edl.clips[0].src_out_rec_ns,
        pause.start_host_ns - start
    );
    assert_eq!(proj.edl.clips[1].src_in_rec_ns, pause.end_host_ns - start);
    assert_eq!(proj.edl.clips[1].src_out_rec_ns, sum.duration_ns);
    let edited = sc_core::edit::duration(&proj.edl);
    assert_eq!(edited, sum.duration_ns - paused);

    let n = obs.notices_at_end();
    assert!(
        n.iter()
            .any(|x| matches!(x, Notice::Paused { paused: true }))
            && n.iter()
                .any(|x| matches!(x, Notice::Paused { paused: false })),
        "{n:?}"
    );
    assert!(
        !n.iter().any(|x| matches!(x, Notice::AudioGap { .. })),
        "a pause is not an audio gap: {n:?}"
    );
    let j = read_journal(&pdir).expect("journal");
    assert!(
        j.events
            .iter()
            .any(|e| matches!(e, JournalEvent::Pause { .. }))
    );
    assert!(
        j.events
            .iter()
            .any(|e| matches!(e, JournalEvent::Resume { .. }))
    );
    let screen = check_segments(&proj, &pdir, &*p.decoder());
    assert!(screen > 0);
}

#[test]
fn camera_only_recording_uses_the_camera_as_the_main_picture() {
    let dir = tmp("camera_only");
    let p = platform(
        Scenario::new()
            .camera(Some(VideoScript {
                size: size(320, 240),
                fps: 30,
            }))
            .mic(Some(mic())),
    );
    let mut req = request(
        &dir,
        SourceSpec::Camera {
            device: sc_platform::synthetic::CAMERA_DEVICE_ID.into(),
        },
    );
    req.mic = Some(sc_platform::synthetic::MIC_DEVICE_ID.into());
    let obs = Arc::new(Obs::default());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 1200 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.state, ProjectState::Finalized);
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs.len(), 1);
    assert!(
        matches!(&segs[0].source, SourceDescriptor::Camera { device_id, .. } if device_id == sc_platform::synthetic::CAMERA_DEVICE_ID),
        "{:?}",
        segs[0].source
    );
    assert_eq!(segs[0].frame_px, size(320, 240), "the camera's own size");
    assert!(
        !proj
            .recording
            .tracks
            .iter()
            .any(|t| t.kind == TrackKind::Camera),
        "no separate camera track"
    );
    assert!(
        proj.recording
            .tracks
            .iter()
            .any(|t| t.kind == TrackKind::Mic)
    );
    let t = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Screen)
        .expect("main picture track");
    let probe = p.decoder().probe(&pdir.join(&t.file)).expect("probe");
    assert!(probe.samples >= 20, "{} frames", probe.samples);
}

#[test]
fn switching_between_the_screen_and_the_camera_keeps_one_recording() {
    let dir = tmp("screen_camera_switch");
    let p = platform(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .camera(Some(VideoScript {
                size: size(160, 120),
                fps: 30,
            })),
    );
    let req = request(&dir, display_spec("main", None));
    let obs = Arc::new(Obs::default());
    let s = Session::start(as_dyn(&p), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 700 * MS);
    switch_and_settle(
        &s,
        &pdir,
        SourceSpec::Camera {
            device: sc_platform::synthetic::CAMERA_DEVICE_ID.into(),
        },
        2,
    );
    sleep_host(&*p, 900 * MS);
    switch_and_settle(&s, &pdir, display_spec("main", None), 3);
    sleep_host(&*p, 700 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let kinds: Vec<&str> = proj
        .recording
        .screen
        .segments
        .iter()
        .map(|g| match g.source {
            SourceDescriptor::Camera { .. } => "camera",
            _ => "screen",
        })
        .collect();
    assert_eq!(kinds, ["screen", "camera", "screen"]);
    assert_eq!(proj.recording.screen.segments[1].frame_px, size(160, 120));
}

#[test]
fn the_corner_camera_can_also_become_the_main_picture() {
    let dir = tmp("corner_to_main");
    let p = platform(
        Scenario::new()
            .screen(
                "main",
                ScreenScript {
                    size: size(320, 180),
                    ..Default::default()
                },
            )
            .camera(Some(VideoScript {
                size: size(160, 120),
                fps: 30,
            })),
    );
    let (shared, _cam) = sc_platform::WithSharedCamera::new(as_dyn(&p));
    let mut req = request(&dir, display_spec("main", None));
    req.camera = Some(sc_platform::synthetic::CAMERA_DEVICE_ID.into());
    let obs = Arc::new(Obs::default());
    let s = Session::start(shared.clone(), req, obs.clone()).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 700 * MS);
    switch_and_settle(
        &s,
        &pdir,
        SourceSpec::Camera {
            device: sc_platform::synthetic::CAMERA_DEVICE_ID.into(),
        },
        2,
    );
    sleep_host(&*p, 900 * MS);
    s.stop(StopReason::User).expect("stop");
    let failed: Vec<_> = obs
        .notices()
        .into_iter()
        .filter(|n| matches!(n, Notice::SwitchFailed { .. }))
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    let proj = ProjectV1::load(&pdir).expect("load");
    let kinds: Vec<bool> = proj
        .recording
        .screen
        .segments
        .iter()
        .map(|g| matches!(g.source, SourceDescriptor::Camera { .. }))
        .collect();
    assert_eq!(kinds, [false, true]);
    let camera = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == sc_core::project::TrackKind::Camera)
        .expect("the corner camera track keeps recording");
    assert!(camera.health.frames > 30, "{}", camera.health.frames);
}

#[test]
fn a_resized_source_gets_a_new_section_once_it_settles() {
    let dir = tmp("resized");
    let p = platform(Scenario::new().screen("win", ScreenScript::default()));
    let s = Session::start(
        as_dyn(&p),
        request(&dir, display_spec("win", Some(size(320, 180)))),
        Arc::new(Obs::default()),
    )
    .expect("start");
    let pdir = s.project_dir().to_path_buf();
    let sections = || ProjectV1::load(&pdir).map_or(0, |p| p.recording.screen.segments.len());
    assert!(wait_for(|| sections() == 1), "the first section is open");
    let resized_host = p.host_now().0;
    assert!(p.emit(ScriptedEvent::Resize(size(200, 300))), "a watcher");
    assert!(
        wait_for(|| sections() == 2),
        "a second section after the resize settles"
    );
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let segs = &proj.recording.screen.segments;
    assert_eq!(segs[0].end_reason, Some(EndReason::SourceResized));
    assert_eq!(segs[1].start_reason, StartReason::SourceResized);
    let resized_rec = resized_host - proj.recording.start_host_ns;
    assert!(
        segs[1].start_rec_ns >= resized_rec + 600 * MS,
        "not before the 0.6 s settle: resized at {resized_rec}, new section at {}",
        segs[1].start_rec_ns
    );
    check_segments(&proj, &pdir, &*p.decoder());
}

fn device_session(name: &str, sound: bool) -> ProjectV1 {
    let dir = tmp(name);
    let scenario = Scenario::new()
        .camera(Some(VideoScript {
            size: size(180, 320),
            fps: 30,
        }))
        .device_audio(sound.then(|| AudioScript {
            channels: 2,
            ..mic()
        }));
    let p = platform(scenario);
    let req = request(
        &dir,
        SourceSpec::Device {
            device: sc_platform::synthetic::CAMERA_DEVICE_ID.into(),
        },
    );
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 800 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    for t in &proj.recording.tracks {
        assert!(pdir.join(&t.file).exists(), "{} is on disk", t.file);
    }
    proj
}

#[test]
fn a_device_screen_records_the_device_sound_as_its_own_track() {
    let proj = device_session("device_sound", true);
    let t = proj
        .recording
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::DeviceAudio)
        .expect("a device audio track");
    assert_eq!(t.id, "device_audio");
    assert_eq!(t.audio.as_ref().map(|a| a.channels), Some(2));
    assert!(t.duration_ns.is_some_and(|d| d >= 600 * MS), "{t:?}");
    assert!(proj.audio_mix.contains_key("device_audio"));
}

#[test]
fn a_device_that_sends_no_sound_leaves_no_audio_track() {
    let proj = device_session("device_quiet", false);
    assert!(
        proj.recording
            .tracks
            .iter()
            .all(|t| t.kind != TrackKind::DeviceAudio)
    );
    assert!(!proj.audio_mix.contains_key("device_audio"));
}

/// A kill loses up to one unwritten fragment; the owner accepted about 1.08 s with 1 s fragments
/// and nothing longer (Q-a).
#[test]
fn fragments_stay_at_most_one_second() {
    assert!(sc_record::Tuning::default().fragment_interval_s <= 1.0);
}

#[test]
fn shortcuts_pressed_while_recording_become_text() {
    use sc_core::keys::{Held, Shortcut};
    let dir = tmp("shortcuts");
    let p = platform(Scenario::new().screen("main", ScreenScript::default()));
    let press = |code: &str| {
        let command = Held {
            meta: true,
            ..Held::default()
        };
        p.press_shortcut(Shortcut::new(command, code, None, true).expect("a shortcut"));
    };
    let mut req = request(&dir, display_spec("main", None));
    req.log_shortcuts = true;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 500 * MS);
    let before = as_dyn(&p).host_now().0;
    press("KeyC");
    let after = as_dyn(&p).host_now().0;
    sleep_host(&*p, 500 * MS);
    s.pause().expect("pause");
    press("KeyX");
    s.resume().expect("resume");
    sleep_host(&*p, 500 * MS);
    press("KeyR");
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    press("KeyV");

    let own = ["Super+KeyR".to_string()];
    assert_eq!(sc_core::keys::show_new(&pdir, &own).expect("shown"), 1);
    let proj = ProjectV1::load(&pdir).expect("load");
    assert_eq!(proj.text[0].content, "⌘C");
    let at = proj.recording.start_host_ns + proj.text[0].start_tl_ns;
    assert!(
        (before..=after).contains(&at),
        "pressed from {before} to {after}, shown at {at}"
    );
}

#[test]
fn clicks_while_recording_make_zooms_but_not_the_ones_that_pause_or_stop() {
    let dir = tmp("clicks");
    let p = platform(Scenario::new().screen(
        "main",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let on = as_dyn(&p).screen().displays().expect("displays")[0].frame_pt;
    let click = |x: f64, y: f64, seen: &dyn Fn()| {
        let at = PointF {
            x: on.x + x * on.w,
            y: on.y + y * on.h,
        };
        p.set_pointer(at, 1);
        seen();
        p.set_pointer(at, 0);
        seen();
    };
    let logged = || noted(&p);
    p.set_pointer(PointF { x: on.x, y: on.y }, 0);
    let mut req = request(&dir, display_spec("main", None));
    req.log_pointer = true;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 300 * MS);
    click(0.25, 0.75, &logged);
    sleep_host(&*p, 1_300 * MS);
    click(0.9, 0.1, &logged);
    s.pause().expect("pause");
    click(0.5, 0.5, &|| sleep_host(&*p, 100 * MS));
    s.resume().expect("resume");
    sleep_host(&*p, 300 * MS);
    click(0.9, 0.1, &logged);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    assert!(sc_core::pointer::has_log(&proj, &pdir));
    assert_eq!(
        proj.recording.screen.extra.get("own_clicks"),
        None,
        "no rings were asked for"
    );
    let shown = sc_core::pointer::in_picture(&proj, &pdir);
    assert_eq!(shown.len(), 3, "nothing is noted while paused: {shown:?}");
    assert_eq!(sc_core::zoom::zoom_new(&pdir).expect("zooms"), 1);
    let z = &ProjectV1::load(&pdir).expect("load").zooms[0];
    assert!((z.focus_norm.x - 0.25).abs() < 0.01 && (z.focus_norm.y - 0.75).abs() < 0.01);
    assert!(
        z.auto
            && z.end_rec_ns
                <= proj.recording.pauses[0].start_host_ns - proj.recording.start_host_ns
    );
    assert_eq!(
        sc_core::zoom::zoom_new(&pdir).expect("zooms"),
        0,
        "only once"
    );
}

#[test]
fn a_pointer_kept_apart_is_left_out_of_the_picture_and_logged_with_its_looks() {
    let dir = tmp("pointer-apart");
    let p = platform(Scenario::new().screen(
        "main",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let on = as_dyn(&p).screen().displays().expect("displays")[0].frame_pt;
    let to = |x: f64| {
        let at = PointF {
            x: on.x + x * on.w,
            y: on.y + 0.5 * on.h,
        };
        p.set_pointer(at, 0);
        noted(&p);
        sleep_host(&*p, 100 * MS);
    };
    p.set_pointer(PointF { x: on.x, y: on.y }, 0);
    p.set_pointer_look(Some(([255, 0, 0], 24)));
    let mut req = request(&dir, display_spec("main", None));
    req.pointer_apart = true;
    req.click_highlight = true;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    sleep_host(&*p, 200 * MS);
    to(0.25);
    p.set_pointer_look(Some(([0, 0, 255], 16)));
    to(0.5);
    p.set_pointer_look(Some(([255, 0, 0], 24)));
    to(0.75);
    p.set_pointer_look(None);
    to(0.8);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    assert!(sc_core::pointer::is_apart(&proj));
    assert_eq!(proj.recording.screen.extra.get("own_clicks"), None);
    assert!(proj.pointer.shown && proj.pointer.click == "ring");
    assert_eq!(proj.extra["uses"][0]["id"], "pointer");
    let log = sc_core::pointer::Log::read(&pdir);
    let text = std::fs::read_to_string(pdir.join("cursor.jsonl")).expect("log");
    let looks: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("json"))
        .filter(|v| v.get("c").is_some())
        .map(|v| v["c"].clone())
        .collect();
    let number = |i: usize| looks[i]["n"].as_u64();
    assert_eq!(
        (0..looks.len()).map(number).collect::<Vec<_>>(),
        vec![Some(0), Some(1), Some(0), None],
        "a look seen before keeps its picture: {text}"
    );
    let end = proj.duration_ns().expect("length");
    assert_eq!(log.look(end), None);
    let last = log.at(end, 0, on, None).expect("a place");
    assert!((last.x - 0.8).abs() < 0.01 && (last.y - 0.5).abs() < 0.01);
    let mut files: Vec<_> = std::fs::read_dir(pdir.join("pointers"))
        .expect("looks")
        .map(|f| f.expect("file").file_name().into_string().expect("name"))
        .collect();
    files.sort();
    assert_eq!(files, ["0.png", "1.png"]);
}

/// A Linux screen picked with its pointer beside it, while the pointer is on another monitor.
#[test]
fn a_pointer_that_comes_later_is_logged_when_it_is_not_in_the_picture() {
    let dir = tmp("pointer-later");
    let screen = ScreenScript {
        size: size(320, 180),
        ..Default::default()
    };
    let p = platform(Scenario::new().screen("main", screen).pointer_apart());
    let mut req = request(&dir, display_spec("main", None));
    req.log_pointer = true;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    p.set_pointer(PointF { x: 10.0, y: 20.0 }, 0);
    p.set_pointer_look(Some(([255, 0, 0], 24)));
    noted(&p);
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");

    let proj = ProjectV1::load(&pdir).expect("load");
    assert!(sc_core::pointer::is_apart(&proj));
    let log = sc_core::pointer::Log::read(&pdir);
    assert!(!log.is_empty() && log.look(i64::MAX).is_some());
}

#[test]
fn the_pointer_stays_in_the_picture_unless_it_can_be_kept_apart_and_is_wanted() {
    let recorded = |name: &str, apart: bool, seen: bool, cursor: bool| {
        let dir = tmp(name);
        let p = platform(Scenario::new().screen(
            "main",
            ScreenScript {
                size: size(320, 180),
                ..Default::default()
            },
        ));
        p.set_pointer(PointF { x: 1.0, y: 1.0 }, 0);
        p.set_pointer_look(seen.then_some(([1, 2, 3], 8)));
        let mut req = request(&dir, display_spec("main", None));
        req.pointer_apart = apart;
        req.log_pointer = true;
        req.show_cursor = cursor;
        let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
        let pdir = s.project_dir().to_path_buf();
        sleep_host(&*p, 200 * MS);
        s.stop(StopReason::User).expect("stop");
        let proj = ProjectV1::load(&pdir).expect("load");
        (
            sc_core::pointer::is_apart(&proj),
            proj.extra.contains_key("uses"),
            pdir.join("pointers").exists(),
        )
    };
    let none = (false, false, false);
    assert_eq!(recorded("apart-off", false, true, true), none);
    assert_eq!(recorded("apart-unseen", true, false, true), none);
    assert_eq!(recorded("apart-no-cursor", true, true, false), none);
    assert_eq!(recorded("apart-on", true, true, true), (true, true, true));
}

#[test]
fn the_log_follows_a_window_that_moves() {
    let dir = tmp("window-moves");
    let p = platform(Scenario::new().screen(
        "window:7",
        ScreenScript {
            size: size(320, 180),
            ..Default::default()
        },
    ));
    let window = as_dyn(&p).screen().list(&[]).expect("list").windows[0].clone();
    let on = window.frame_pt;
    p.move_windows(on);
    p.set_pointer(
        PointF {
            x: on.x + on.w / 2.0,
            y: on.y + on.h / 2.0,
        },
        0,
    );
    let mut req = request(&dir, SourceSpec::Window { window: window.id });
    req.log_pointer = true;
    let s = Session::start(as_dyn(&p), req, Arc::new(Obs::default())).expect("start");
    let pdir = s.project_dir().to_path_buf();
    noted(&p);
    sleep_host(&*p, 300 * MS);
    p.move_windows(sc_geometry::RectPt {
        x: on.x + on.w / 4.0,
        ..on
    });
    noted(&p);
    sleep_host(&*p, 300 * MS);
    s.stop(StopReason::User).expect("stop");
    let proj = ProjectV1::load(&pdir).expect("load");
    let since = proj.recording.screen.segments[0].start_rec_ns;
    let log = sc_core::pointer::Log::read(&pdir);
    let at = |t| log.at(t, since, on, None).expect("a place").x;
    assert!((at(since + 100 * MS) - 0.5).abs() < 0.01);
    let end = proj.duration_ns().expect("length");
    assert!((at(end) - 0.25).abs() < 0.01, "{}", at(end));
}
