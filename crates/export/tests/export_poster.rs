mod common;

use std::sync::Arc;

use common::*;
use sc_core::project::{Background, Cover};
use sc_export::ExportJob;
use sc_export::cover;
use sc_export::plan::ExportRequest;
use sc_export::poster::{poster, poster_path, save_frame};
use sc_export::settings::{ExportSettings, Format, Quality};
use sc_export::validate::{Expect, ffprobe_check};
use sc_geometry::SizePx;
use sc_platform::synthetic::{Scenario, SctrkDecoder, SyntheticPlatform};

fn png_size(b: &[u8]) -> (u32, u32) {
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n", "a PNG");
    assert_eq!(&b[12..16], b"IHDR");
    let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    (be(16), be(20))
}

#[test]
fn the_poster_is_a_480_px_png_and_is_cached() {
    let tmp = TempDir::new("poster");
    let mut proj = new_project(tmp.path(), "poster", 3_000);
    proj.segment(Seg::new(0, 3_000, 1280, 720));
    let dir = proj.save();
    let file = poster(&dir, Arc::new(SctrkDecoder), ()).expect("poster");
    assert_eq!(file, dir.join("thumbs/poster-v1.png"));
    assert_eq!(file, poster_path(&dir));
    assert_eq!(png_size(&std::fs::read(&file).expect("read")), (480, 270));

    std::fs::write(&file, b"cached").expect("stand-in");
    assert_eq!(
        poster(&dir, Arc::new(SctrkDecoder), ()).expect("cached"),
        file
    );
    assert_eq!(
        std::fs::read(&file).expect("read"),
        b"cached",
        "not redrawn"
    );
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let changed = std::fs::File::options()
        .write(true)
        .open(dir.join("project.json"));
    changed
        .and_then(|f| f.set_modified(later))
        .expect("touched");
    poster(&dir, Arc::new(SctrkDecoder), ()).expect("drawn again");
    assert_eq!(png_size(&std::fs::read(&file).expect("read")), (480, 270));
}

#[test]
fn a_cover_is_the_poster_and_goes_into_the_video_and_beside_it() {
    let tmp = TempDir::new("cover");
    let mut proj = new_project(tmp.path(), "Covered", 3_000);
    proj.segment(Seg::new(0, 3_000, 1280, 720));
    let red = image_background(&proj.dir, SizePx { w: 40, h: 40 }, |_, _| [200, 10, 10]);
    let Background::Image { asset, .. } = red else {
        panic!("a picture");
    };
    let drawn = |project: &sc_core::project::ProjectV1, dir: &std::path::Path| {
        let size = SizePx { w: 480, h: 270 };
        cover::picture(project, dir, Arc::new(SctrkDecoder), size).expect("cover")
    };
    assert!(drawn(&proj.project, &proj.save()).is_none());
    let mut at = |ms: i64| {
        proj.project.output.cover = Some(Cover {
            at_tl_ns: Some(ms * MS),
            ..Default::default()
        });
        proj.project.fades.in_ns = 1_000 * MS;
        drawn(&proj.project, &proj.save()).expect("a picture").data
    };
    let first = at(0);
    assert!(first.iter().any(|v| *v > 60 && *v < 255), "not faded out");
    assert!(first != at(2_500));
    proj.project.output.cover = Some(Cover {
        file: Some(asset),
        ..Default::default()
    });
    let dir = proj.save();
    let c = drawn(&proj.project, &dir).expect("a picture");
    assert_eq!(
        (c.size, &c.data[..4]),
        (SizePx { w: 480, h: 270 }, &[200, 10, 10, 255][..])
    );

    if !helpers_available() {
        return;
    }
    let settings = ExportSettings {
        cover_file: true,
        ..ExportSettings::for_format(Format::Mp4)
    };
    let req = ExportRequest {
        project_dir: dir,
        settings,
        canvas: None,
        out_path: None,
        range: None,
    };
    let job = ExportJob::start_with(
        SyntheticPlatform::new(Scenario::new()),
        req,
        Arc::new(Obs::default()),
    )
    .expect("start");
    let video = job.wait().expect("export");
    assert_eq!(
        tmp.names(),
        ["Covered cover.jpg", "Covered.mp4", "Covered.sc"]
    );
    let jpeg = std::fs::read(tmp.path().join("Covered cover.jpg")).expect("read");
    let picture = sc_text::decode_image(&jpeg).expect("a picture");
    assert_eq!(picture.size, SizePx { w: 1280, h: 720 });
    let bytes = std::fs::read(&video).expect("read");
    let inside = bytes.windows(jpeg.len()).filter(|w| *w == jpeg).count();
    assert_eq!(inside, 1);
    let whole = Expect {
        size: picture.size,
        fps: 30,
        duration_ns: 3_000 * MS,
        audio: false,
        vcodec: "h264".into(),
    };
    let r = ffprobe_check(&video, &whole).expect("still plays");
    assert_eq!(r.frames, Some(90));
}

#[test]
fn a_size_limit_counts_the_cover() {
    let tmp = TempDir::new("cover-limit");
    let mut proj = new_project(tmp.path(), "Small", 1_000);
    proj.segment(Seg::new(0, 1_000, 640, 360));
    let noise = image_background(&proj.dir, SizePx { w: 640, h: 360 }, |x, y| {
        let v = (y * 640 + x).wrapping_mul(2_654_435_761);
        let [_, r, g, b] = (v ^ v >> 15).wrapping_mul(2_246_822_519).to_le_bytes();
        [r, g, b]
    });
    let Background::Image { asset, .. } = noise else {
        panic!("a picture");
    };
    proj.project.output.cover = Some(Cover {
        file: Some(asset),
        ..Default::default()
    });
    let project_dir = proj.save();
    if !helpers_available() {
        return;
    }
    let made = |mb: f64| {
        let settings = ExportSettings {
            quality: Quality::TargetSize { mb },
            ..ExportSettings::for_format(Format::Mp4)
        };
        let req = ExportRequest {
            project_dir: project_dir.clone(),
            settings,
            canvas: None,
            out_path: None,
            range: None,
        };
        let platform = SyntheticPlatform::new(Scenario::new());
        let job = ExportJob::start_with(platform, req, Arc::new(Obs::default())).expect("start");
        let video = std::fs::read(job.wait().expect("export")).expect("read");
        let covered = video.windows(4).any(|w| w == b"covr");
        (video.len(), covered)
    };
    assert!(made(5.0).1);
    let (len, covered) = made(0.1);
    assert!(!covered && len <= 100_000, "{len} bytes");
}

#[test]
fn the_gpu_is_free_before_the_picture_is_written() {
    struct Gpu(std::path::PathBuf, Arc<std::sync::Mutex<Vec<bool>>>);
    impl Drop for Gpu {
        fn drop(&mut self) {
            self.1.lock().expect("log").push(self.0.exists());
        }
    }
    let tmp = TempDir::new("poster-gpu");
    let mut proj = new_project(tmp.path(), "Frame", 1_000);
    proj.segment(Seg::new(0, 1_000, 640, 360));
    let dir = proj.save();
    let written = Arc::new(std::sync::Mutex::new(Vec::new()));
    let gpu = |file| Gpu(file, written.clone());
    poster(&dir, Arc::new(SctrkDecoder), gpu(poster_path(&dir))).expect("poster");
    let file = tmp.path().join("Frame at 0.00.0.png");
    let saved = save_frame(&dir, Arc::new(SctrkDecoder), 0, None, gpu(file.clone()));
    assert_eq!(saved.expect("frame"), file);
    assert_eq!(*written.lock().expect("log"), [false, false]);
}

#[test]
fn a_folder_without_a_project_has_no_poster() {
    let tmp = TempDir::new("poster-missing");
    let dir = tmp.path().join("Missing.sc");
    std::fs::create_dir_all(&dir).expect("dir");
    assert!(poster(&dir, Arc::new(SctrkDecoder), ()).is_err());
    assert!(!poster_path(&dir).exists());
}

#[test]
fn a_saved_frame_is_full_size_and_shows_that_moment() {
    let tmp = TempDir::new("save-frame");
    let mut proj = new_project(tmp.path(), "Frame", 3_000);
    proj.segment(Seg::new(0, 3_000, 1280, 720));
    let dir = proj.save();
    let save = |ms: i64, out| {
        save_frame(&dir, Arc::new(SctrkDecoder), ms * MS, out, ()).expect("save the frame")
    };
    let a = save(0, None);
    assert_eq!(a, tmp.path().join("Frame at 0.00.0.png"));
    let again = save(0, None);
    assert_eq!(again, tmp.path().join("Frame at 0.00.0 2.png"));
    let elsewhere = tmp.path().join("Pictures");
    let late = save(99_000, Some(&elsewhere));
    assert_eq!(late, elsewhere.join("Frame at 0.02.9.png"));
    let read = |f| std::fs::read(f).expect("read");
    assert_eq!(png_size(&read(&a)), (1280, 720));
    assert!(read(&a) == read(&again));
    assert!(read(&a) != read(&late));
}
