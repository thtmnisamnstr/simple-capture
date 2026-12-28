//! docs/IOS_PLAN.md D4.3: drives `sc-companion link` against `sc-link-fixture` over loopback
//! (SC_LINK_ENDPOINT and SC_LINK_KEY, so no Bonjour and no Local Network prompt) and pulls a
//! project byte for byte; and (ADR-074) lists and pulls an export and pushes an export and a
//! project to the fixture. Skipped, with the reason printed, when the Swift helpers are not built.
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sc_helpers::{HelperKind, JsonLines};
use serde_json::{Value, json};

const KEY_HEX: &str = "4f1c2a7e9b3d5c6f0e8a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6a";
const WAIT: Duration = Duration::from_secs(30);

struct Fixture(Child);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("sc-companion-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch");
    d
}

fn bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn write(path: &Path, data: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, data).expect("write");
}

fn files_under(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("read_dir") {
            let p = e.expect("entry").path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).expect("under root");
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

fn wait_for(helper: &JsonLines, ev: &str, seen: &mut Vec<Value>) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let v = helper
            .recv_timeout(left)
            .unwrap_or_else(|e| panic!("no {ev} event ({e:?}); saw {seen:?}"));
        seen.push(v.clone());
        if v["ev"] == "pull_failed" && ev != "pull_failed" {
            panic!("pull failed: {v}");
        }
        if v["ev"] == "push_failed" && ev != "push_failed" {
            panic!("push failed: {v}");
        }
        if v["ev"] == ev {
            return v;
        }
    }
}

#[test]
fn companion_pulls_a_project_from_the_fixture_byte_for_byte() {
    let companion = match sc_helpers::locate(HelperKind::Companion) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "skipped: sc-companion is not built ({e}); run swift build -c release --arch arm64 \
                 --package-path apple/SimpleCaptureKit"
            );
            return;
        }
    };
    let fixture_bin = companion.with_file_name("sc-link-fixture");
    if !fixture_bin.is_file() {
        eprintln!(
            "skipped: {} is not built; run swift build -c release --arch arm64 --package-path \
             apple/SimpleCaptureKit",
            fixture_bin.display()
        );
        return;
    }

    let dir = scratch();
    let phone = dir.join("phone");
    let project = phone.join("take.sc");
    let id = "0f6a2c1e-5b7d-4e3f-9a8b-1c2d3e4f5a6b";
    write(&project.join("tracks/screen.mp4"), &bytes(1_300_000, 1));
    write(&project.join("tracks/mic.m4a"), &bytes(70_001, 2));
    write(&project.join("thumbs/poster.jpg"), &bytes(4_000, 3));
    write(&project.join("thumbs/strip-0.jpg"), &bytes(900, 4));
    write(
        &project.join("project.json"),
        format!(
            r#"{{"schema_version":1,"id":"{id}","created_at":"2026-12-02T10:00:00Z","app_version":"0.1.0","state":"finalized","title":"Loopback take","recording":{{"start_host_ns":1000,"stop_host_ns":2000001000}}}}"#
        )
        .as_bytes(),
    );

    let mut fx = Command::new(&fixture_bin)
        .args(["--serve"])
        .arg(&phone)
        .args(["--port", "0", "--key", KEY_HEX, "--max-chunk", "65536"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start sc-link-fixture");
    let mut line = String::new();
    BufReader::new(fx.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("port line");
    let _fixture = Fixture(fx);
    let port: u16 = line
        .trim()
        .strip_prefix("port=")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("fixture printed {line:?}"));

    let mut cmd = Command::new(&companion);
    cmd.arg("link")
        .arg("--state-dir")
        .arg(dir.join("state"))
        .arg("--cache-dir")
        .arg(dir.join("cache"))
        .env("SC_LINK_ENDPOINT", format!("127.0.0.1:{port}"))
        .env("SC_LINK_KEY", KEY_HEX);
    let mut helper = JsonLines::spawn_command(cmd).expect("start sc-companion link");
    let mut seen = Vec::new();

    assert_eq!(
        helper.recv_timeout(WAIT).expect("ready"),
        json!({"ev": "ready", "v": 1})
    );

    helper.send(&json!({"cmd": "browse_start"})).expect("send");
    let devices = wait_for(&helper, "devices", &mut seen);
    let device = devices["devices"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no device: {devices}"))
        .to_owned();
    assert_eq!(devices["devices"][0]["online"], true);

    helper
        .send(&json!({"cmd": "list", "device": device}))
        .expect("send");
    let projects = wait_for(&helper, "projects", &mut seen);
    assert!(projects.get("error").is_none(), "{projects}");
    assert_eq!(projects["projects"][0]["id"], id);
    assert_eq!(projects["projects"][0]["state"], "ready");
    let poster_dir = PathBuf::from(projects["poster_dir"].as_str().expect("poster_dir"));
    assert_eq!(
        std::fs::read(poster_dir.join(format!("{id}.jpg"))).expect("poster"),
        bytes(4_000, 3)
    );

    let part = dir.join(format!("library/.sc-incoming/{id}.part"));
    helper
        .send(&json!({"cmd": "pull", "device": device, "project": id, "dest": part}))
        .expect("send");
    let done = wait_for(&helper, "pull_done", &mut seen);
    assert_eq!(done["project"], id);
    assert_eq!(done["dest"].as_str(), Some(&*part.to_string_lossy()));
    assert_eq!(done["rev"].as_str().map(str::len), Some(64));

    let sent: Vec<String> = files_under(&project)
        .into_iter()
        .filter(|p| !p.starts_with("thumbs/"))
        .collect();
    assert_eq!(
        sent,
        ["project.json", "tracks/mic.m4a", "tracks/screen.mp4"]
    );
    let mut landed = files_under(&part);
    landed.retain(|p| p != ".manifest.json");
    assert_eq!(landed, sent);
    for rel in &sent {
        assert!(
            std::fs::read(project.join(rel)).expect("phone file")
                == std::fs::read(part.join(rel)).expect("pulled file"),
            "{rel} differs"
        );
    }

    let progress: Vec<&Value> = seen.iter().filter(|v| v["ev"] == "progress").collect();
    assert!(!progress.is_empty(), "no progress events: {seen:?}");
    let all = serde_json::to_string(&seen).expect("json");
    assert!(!all.contains(KEY_HEX), "the link key appeared in an event");

    let closed = Instant::now();
    let status = helper.close(Duration::from_secs(1));
    assert!(
        status.is_some_and(|s| s.success()),
        "sc-companion did not exit within 1 s of stdin closing ({:?})",
        closed.elapsed()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The built helper and fixture, or None (with the reason printed) when the Swift build is absent.
fn built() -> Option<(PathBuf, PathBuf)> {
    let companion = match sc_helpers::locate(HelperKind::Companion) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "skipped: sc-companion is not built ({e}); run swift build -c release --arch arm64 \
                 --package-path apple/SimpleCaptureKit"
            );
            return None;
        }
    };
    let fixture = companion.with_file_name("sc-link-fixture");
    if !fixture.is_file() {
        eprintln!(
            "skipped: {} is not built; run swift build -c release --arch arm64 --package-path \
             apple/SimpleCaptureKit",
            fixture.display()
        );
        return None;
    }
    Some((companion, fixture))
}

#[test]
fn companion_pulls_an_export_and_pushes_both_kinds_to_the_fixture() {
    let Some((companion, fixture_bin)) = built() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("sc-companion-push-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    let phone = dir.join("phone");
    let phone_exports = dir.join("phone-exports");
    std::fs::create_dir_all(&phone).expect("phone");
    write(&phone_exports.join("Demo.mp4"), &bytes(900_000, 5));
    write(&phone_exports.join("notes.txt"), b"not an export");

    let mut fx = Command::new(&fixture_bin)
        .arg("--serve")
        .arg(&phone)
        .arg("--exports")
        .arg(&phone_exports)
        .args(["--port", "0", "--key", KEY_HEX, "--max-chunk", "65536"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start sc-link-fixture");
    let mut line = String::new();
    BufReader::new(fx.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("port line");
    let _fixture = Fixture(fx);
    let port: u16 = line
        .trim()
        .strip_prefix("port=")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("fixture printed {line:?}"));

    let mut cmd = Command::new(&companion);
    cmd.arg("link")
        .arg("--state-dir")
        .arg(dir.join("state"))
        .arg("--cache-dir")
        .arg(dir.join("cache"))
        .env("SC_LINK_ENDPOINT", format!("127.0.0.1:{port}"))
        .env("SC_LINK_KEY", KEY_HEX);
    let mut helper = JsonLines::spawn_command(cmd).expect("start sc-companion link");
    let mut seen = Vec::new();
    assert_eq!(
        helper.recv_timeout(WAIT).expect("ready"),
        json!({"ev": "ready", "v": 1})
    );
    helper.send(&json!({"cmd": "browse_start"})).expect("send");
    let devices = wait_for(&helper, "devices", &mut seen);
    let device = devices["devices"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no device: {devices}"))
        .to_owned();

    // Phone to Mac: list and pull an export.
    helper
        .send(&json!({"cmd": "exports", "device": device}))
        .expect("send");
    let exports = wait_for(&helper, "exports", &mut seen);
    assert!(exports.get("error").is_none(), "{exports}");
    assert_eq!(exports["exports"].as_array().map(Vec::len), Some(1));
    assert_eq!(exports["exports"][0]["id"], "Demo.mp4");
    assert_eq!(exports["exports"][0]["kind"], "video");
    assert_eq!(exports["exports"][0]["bytes"], 900_000);

    let mac_exports = dir.join("mac/Exports");
    helper
        .send(&json!({"cmd": "pull_export", "device": device, "export": "Demo.mp4", "dest": mac_exports}))
        .expect("send");
    let pulled = wait_for(&helper, "pull_done", &mut seen);
    assert_eq!(pulled["export"], "Demo.mp4");
    let file = PathBuf::from(pulled["path"].as_str().expect("path"));
    assert_eq!(file, mac_exports.join("Demo.mp4"));
    assert!(std::fs::read(&file).expect("pulled export") == bytes(900_000, 5));
    assert_eq!(files_under(&mac_exports), ["Demo.mp4"]);

    // Mac to phone: an export, then a project.
    let clip = dir.join("mac/Clip.mov");
    write(&clip, &bytes(400_000, 6));
    helper
        .send(&json!({"cmd": "push", "device": device, "path": clip, "kind": "export"}))
        .expect("send");
    let pushed = wait_for(&helper, "push_done", &mut seen);
    assert_eq!(pushed["name"], "Clip.mov");
    assert_eq!(pushed["already"], false);
    assert!(
        std::fs::read(phone_exports.join("Clip.mov")).expect("pushed export") == bytes(400_000, 6)
    );

    let take = dir.join("mac/Take.sc");
    let id = "4d2c1b0a-5b7d-4e3f-9a8b-1c2d3e4f5a6b";
    write(&take.join("tracks/screen.mp4"), &bytes(1_100_000, 7));
    write(&take.join("thumbs/poster.jpg"), &bytes(500, 8));
    write(&take.join(".lock"), b"");
    write(
        &take.join("project.json"),
        format!(
            r#"{{"schema_version":1,"id":"{id}","created_at":"2026-12-03T10:00:00Z","app_version":"0.1.0","state":"finalized","title":"Pushed take","recording":{{"start_host_ns":1000,"stop_host_ns":2000001000}}}}"#
        )
        .as_bytes(),
    );
    helper
        .send(&json!({"cmd": "push", "device": device, "path": take, "kind": "project"}))
        .expect("send");
    let pushed = wait_for(&helper, "push_done", &mut seen);
    assert_eq!(pushed["name"], "Take.sc");
    assert_eq!(pushed["already"], false);
    let landed = phone.join("Take.sc");
    assert_eq!(files_under(&landed), ["project.json", "tracks/screen.mp4"]);
    for rel in ["project.json", "tracks/screen.mp4"] {
        assert!(
            std::fs::read(take.join(rel)).expect("mac file")
                == std::fs::read(landed.join(rel)).expect("phone file"),
            "{rel} differs"
        );
    }
    helper
        .send(&json!({"cmd": "list", "device": device}))
        .expect("send");
    let projects = wait_for(&helper, "projects", &mut seen);
    assert_eq!(projects["projects"][0]["id"], id);

    assert!(
        seen.iter()
            .any(|v| v["ev"] == "progress" && v["push"] == take.to_string_lossy().as_ref()),
        "no push progress: {seen:?}"
    );
    let all = serde_json::to_string(&seen).expect("json");
    assert!(!all.contains(KEY_HEX), "the link key appeared in an event");
    let status = helper.close(Duration::from_secs(1));
    assert!(status.is_some_and(|s| s.success()));
    let _ = std::fs::remove_dir_all(&dir);
}
