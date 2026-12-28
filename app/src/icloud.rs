//! "iCloud" in the Library (ADR-101): copies recordings to and from the person's own iCloud with
//! [`sc_core::cloud`], once they turn it on. Only a Mac app signed for iCloud offers it; every
//! other build answers `{"available": false}` and the Library hides it.
//!
//! `SC_ICLOUD_DIR=<folder>` puts a plain folder in iCloud's place on any system, for tests and
//! development: two apps with the same folder copy with each other.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use sc_core::cloud::{Cloud, Device, Drive, Folder};
use serde_json::{Value, json};

use crate::commands::arg;
use crate::core::{Core, Reply};

pub const ACTIONS: [&str; 6] = [
    "cloud_status",
    "cloud_enable",
    "cloud_put",
    "cloud_take",
    "cloud_cancel",
    "cloud_remove",
];

/// The app's one [`Cloud`]; `None` inside when this build has no iCloud.
#[derive(Default)]
pub struct Slot(OnceLock<Option<Arc<Cloud>>>);

fn drive() -> Option<Arc<dyn Drive>> {
    if let Some(dir) = std::env::var_os("SC_ICLOUD_DIR") {
        return Some(Arc::new(Folder(PathBuf::from(dir))));
    }
    #[cfg(target_os = "macos")]
    if sc_capture_macos::icloud::entitled() {
        return Some(Arc::new(sc_capture_macos::icloud::ICloud::new()));
    }
    None
}

fn device_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = sc_capture_macos::icloud::computer_name() {
        return name;
    }
    "This computer".into()
}

/// This device's id in iCloud, made once and kept in `file`. The device link has its own, which
/// only its helper reads.
fn device_id(file: &Path) -> Result<String, String> {
    if let Ok(id) = std::fs::read_to_string(file)
        && !id.trim().is_empty()
    {
        return Ok(id.trim().to_owned());
    }
    let id = sc_core::ids::new_id();
    sc_core::fsio::atomic_write(file, id.as_bytes()).map_err(|e| e.to_string())?;
    Ok(id)
}

impl Core {
    fn cloud(self: &Arc<Self>) -> Option<Arc<Cloud>> {
        self.cloud
            .0
            .get_or_init(|| {
                let drive = drive()?;
                let id = device_id(&self.data_dir.join("cloud-device"))
                    .map_err(|e| tracing::warn!("iCloud: {e}"))
                    .ok()?;
                let core = Arc::downgrade(self);
                Some(Cloud::new(
                    drive,
                    Device {
                        id,
                        name: device_name(),
                    },
                    Box::new(move |out| {
                        let Some(core) = core.upgrade() else { return };
                        if out.op == "take" && out.ok && !out.already {
                            core.emit("library-changed", json!({}));
                        }
                        core.emit("cloud-changed", json!(out));
                    }),
                ))
            })
            .clone()
    }

    /// At launch: deletes this Mac's copies that are older than 30 days. Does nothing, and asks
    /// iCloud nothing, while the person has not turned it on.
    pub fn cloud_autostart(self: &Arc<Self>) {
        if !self.settings.load().icloud {
            return;
        }
        let core = self.clone();
        std::thread::spawn(move || {
            if let Some(cloud) = core.cloud() {
                let n = cloud.expire();
                if n > 0 {
                    tracing::info!("iCloud: {n} old copies deleted");
                }
            }
        });
    }

    pub fn cloud_action(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        let Some(cloud) = self.cloud() else {
            return Ok(json!({ "available": false }));
        };
        let on = self.settings.load().icloud;
        let library = self.projects_dir();
        match action {
            "cloud_status" if !on => Ok(json!({ "available": true, "on": false })),
            "cloud_status" => {
                let mut v =
                    serde_json::to_value(cloud.status(&library)).map_err(|e| e.to_string())?;
                v["available"] = json!(true);
                v["on"] = json!(true);
                Ok(v)
            }
            "cloud_enable" => {
                let on: bool = arg(args, "on")?;
                if !on {
                    cloud.cancel();
                }
                self.edit_settings_pub(|s| s.icloud = on)?;
                Ok(Value::Null)
            }
            "cloud_cancel" => {
                cloud.cancel();
                Ok(Value::Null)
            }
            _ if !on => Err("Turn on iCloud first.".into()),
            "cloud_put" => {
                let dir = self.library_dir(args)?;
                if self.editing(&dir) {
                    self.editor_save_now();
                }
                cloud.put(dir, library).map(|()| Value::Null)
            }
            "cloud_take" => cloud
                .take(&arg::<String>(args, "item")?, library)
                .map(|()| Value::Null),
            "cloud_remove" => cloud
                .remove(&arg::<String>(args, "item")?)
                .map(|()| Value::Null),
            other => Err(format!("unknown app action {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_id_is_made_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("sc-cloud-id-{}", sc_core::ids::new_id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("cloud-device");
        let id = device_id(&file).expect("made");
        assert!(!id.is_empty());
        assert_eq!(device_id(&file).expect("kept"), id);
        std::fs::write(&file, " \n").expect("blank");
        assert_ne!(device_id(&file).expect("made again"), id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unsigned_build_offers_no_icloud() {
        if std::env::var_os("SC_ICLOUD_DIR").is_none() {
            assert!(drive().is_none());
        }
    }
}
