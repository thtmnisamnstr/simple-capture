//! The export sheet's back end (SPEC Export): settings remembered per format, named presets,
//! what this Mac can encode, an estimate before starting, and starting the export.

use std::path::Path;
use std::sync::Arc;

use sc_export::ExportJob;
use sc_export::plan::ExportRequest;
use sc_export::poster::save_frame;
use sc_export::settings::{ExportSettings, Format};
pub use sc_export::store::load;
#[cfg(target_os = "macos")]
pub use sc_export::store::save;
use sc_export::store::{
    availability, delete_preset, estimate, format_key, named_encoder_ok, options, remember,
    save_preset,
};
use serde_json::{Value, json};

use crate::commands::{arg, opt_arg as opt};
use crate::core::{Core, Reply};

impl Core {
    fn encoder_available(&self, name: &str) -> bool {
        self.probe_snapshot()
            .and_then(|p| p.encoder_ok(name))
            .unwrap_or(!name.ends_with("_videotoolbox") || cfg!(target_os = "macos"))
    }

    fn availability(&self) -> Value {
        let gifski = sc_helpers::locate(sc_helpers::HelperKind::Gifski).is_ok();
        availability(named_encoder_ok(|e| self.encoder_available(e)), gifski)
    }

    pub fn export_action(self: &Arc<Self>, action: &str, args: &Value) -> Reply {
        match action {
            "export_options" => {
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                let project = sc_core::project::ProjectV1::load(&dir).map_err(|e| e.to_string())?;
                Ok(options(
                    &project,
                    &dir,
                    &self.data_dir,
                    self.availability(),
                    None,
                ))
            }
            "export_estimate" => {
                let settings: ExportSettings = arg(args, "settings")?;
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                self.editor_save_now();
                let project = sc_core::project::ProjectV1::load(&dir).map_err(|e| e.to_string())?;
                #[cfg(target_os = "macos")]
                if let Some(d) = settings.out_dir.as_deref() {
                    let _ = crate::sandbox::reach_export_folder(&self.data_dir, d);
                }
                estimate(
                    &project,
                    &dir,
                    &settings,
                    opt(args, "range")?,
                    None,
                    self.platform.local_now(),
                    None,
                )
            }
            "export_start" => {
                let settings: ExportSettings =
                    arg::<ExportSettings>(args, "settings")?.normalized();
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                let _ = self.editor_pause();
                self.editor_save_now();
                remember(&self.data_dir, &settings)?;
                #[cfg(target_os = "macos")]
                let stage = crate::sandbox::export_stage(&self.data_dir, &settings, &dir)?;
                #[cfg(not(target_os = "macos"))]
                let stage = None;
                let range = opt(args, "range")?;
                let platform = self.platform.clone();
                let d = dir.clone();
                self.run_export(&dir.to_string_lossy(), move |obs| {
                    ExportJob::start_staged(
                        platform,
                        ExportRequest {
                            project_dir: d,
                            settings,
                            out_path: None,
                            canvas: None,
                            range,
                        },
                        stage,
                        obs,
                    )
                })
            }
            "export_frame" => {
                let at: i64 = arg(args, "tl_ns")?;
                let dir = self
                    .editor_dir()
                    .ok_or("no project is open in the editor")?;
                self.editor_save_now();
                let store = load(&self.data_dir);
                let last = store.last_format.unwrap_or(Format::Mp4);
                let settings = store
                    .per_format
                    .get(&format_key(last))
                    .cloned()
                    .unwrap_or_default();
                #[cfg(target_os = "macos")]
                crate::sandbox::export_stage(&self.data_dir, &settings, &dir)?;
                let out = settings.out_dir.as_deref();
                let file = save_frame(&dir, self.platform.decoder(), at, out)?;
                Ok(json!(file))
            }
            "export_preset_save" => {
                let name: String = arg(args, "name")?;
                let settings: ExportSettings = arg(args, "settings")?;
                Ok(json!(save_preset(&self.data_dir, name, settings)?))
            }
            "export_preset_delete" => {
                let name: String = arg(args, "name")?;
                Ok(json!(delete_preset(&self.data_dir, &name)?))
            }
            "choose_folder" => {
                let (tx, rx) = std::sync::mpsc::channel();
                self.platform.desktop().choose_folder(Box::new(move |p| {
                    let _ = tx.send(p);
                }));
                let p = rx
                    .recv()
                    .map_err(|_| "the folder chooser went away".to_string())?;
                #[cfg(target_os = "macos")]
                if let Some(p) = &p {
                    crate::sandbox::remember_export_folder(&self.data_dir, p);
                }
                Ok(p.map(|p| json!(p)).unwrap_or(Value::Null))
            }
            "copy_file" => {
                let path: String = arg(args, "path")?;
                #[cfg(target_os = "macos")]
                let _ = crate::sandbox::reach_export_folder(&self.data_dir, Path::new(&path));
                self.platform
                    .desktop()
                    .copy_file(Path::new(&path))
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "open_file" => self.open_file(Path::new(&arg::<String>(args, "path")?)),
            other => Err(format!("unknown export action {other:?}")),
        }
    }
}
