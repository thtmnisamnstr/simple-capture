//! The macOS menu bar (shown while the editor or another full window is in front): our About
//! window, the recorder, the Library, Export, the standard Edit and Window menus, and the
//! editor's Playback and Timeline menus (ADR-087).

use std::sync::Arc;

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};

use crate::core::Core;

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let sep = || PredefinedMenuItem::separator(app);
    let item =
        |id: &str, text: &str, keys: Option<&str>| MenuItem::with_id(app, id, text, true, keys);
    let app_menu = Submenu::with_items(
        app,
        "simple-capture",
        true,
        &[
            &item("app:about", "About simple-capture", None)?,
            &sep()?,
            &item("app:recorder", "Recorder…", Some("CmdOrCtrl+,"))?,
            &item("app:library", "Library", Some("CmdOrCtrl+L"))?,
            &sep()?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &sep()?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &item("app:import_video", "Import Video…", Some("CmdOrCtrl+I"))?,
            &item("app:export", "Export…", Some("CmdOrCtrl+E"))?,
            &sep()?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &sep()?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &sep()?,
            &PredefinedMenuItem::bring_all_to_front(app, None)?,
        ],
    )?;
    let playback = editor_menu(app, "Playback", PLAYBACK)?;
    let timeline = editor_menu(app, "Timeline", TIMELINE)?;
    Menu::with_items(
        app,
        &[&app_menu, &file, &edit, &playback, &timeline, &window],
    )
}

type Row = Option<(&'static str, &'static str, &'static str)>;

/// The menus that only show the editor's keys: their items run on a click, and the keys
/// themselves stay with the editor window, which ignores them while a text field has focus.
pub const EDITOR_MENUS: [&str; 2] = ["Playback", "Timeline"];

pub const PLAYBACK: &[Row] = &[
    Some(("play_pause", "Play or Pause", "Space")),
    None,
    Some(("shuttle_back", "Play Backward", "J")),
    Some(("shuttle_stop", "Stop", "K")),
    Some(("shuttle_forward", "Play Forward", "L")),
    None,
    Some(("frame_back", "Back One Frame", "Left")),
    Some(("frame_forward", "Forward One Frame", "Right")),
    Some(("second_back", "Back One Second", "Shift+Left")),
    Some(("second_forward", "Forward One Second", "Shift+Right")),
    Some(("previous_cut", "Previous Cut", "Up")),
    Some(("next_cut", "Next Cut", "Down")),
    Some(("previous_marker", "Previous Marker", "Semicolon")),
    Some(("next_marker", "Next Marker", "Quote")),
    Some(("start", "Go to Start", "Home")),
    Some(("end", "Go to End", "End")),
];

pub const TIMELINE: &[Row] = &[
    Some(("split", "Split at Playhead", "S")),
    Some(("hold", "Hold Frame", "H")),
    Some(("delete", "Delete", "Backspace")),
    None,
    Some(("mark_in", "Mark In", "I")),
    Some(("mark_out", "Mark Out", "O")),
    Some(("clear", "Clear Selection", "Escape")),
    None,
    Some(("add_text", "Add Text", "T")),
    Some(("add_blur", "Add Blur Box", "B")),
    Some(("add_zoom", "Add Zoom", "Z")),
    Some(("draw", "Draw on the Screen", "D")),
    Some(("add_marker", "Add Marker", "M")),
    None,
    Some(("add_picture", "Add Picture…", "P")),
    Some(("add_video", "Add Video…", "V")),
    Some(("add_sticker", "Add Sticker…", "E")),
    Some(("add_music", "Add Music…", "")),
    Some(("add_effect", "Add Sound Effect…", "X")),
    Some(("add_speech", "Add Text to Speech…", "R")),
    Some(("join_recording", "Join Recording…", "")),
    None,
    Some(("zoom_in", "Zoom In", "CmdOrCtrl+Equal")),
    Some(("zoom_out", "Zoom Out", "CmdOrCtrl+Minus")),
    Some(("snapping", "Snapping", "N")),
    None,
    Some(("save_frame", "Save Frame as Picture", "F")),
    Some(("export", "Export…", "CmdOrCtrl+E")),
];

fn editor_menu<R: Runtime>(
    app: &AppHandle<R>,
    title: &str,
    rows: &[Row],
) -> tauri::Result<Submenu<R>> {
    let menu = Submenu::new(app, title, true)?;
    for row in rows {
        match row {
            Some((cmd, text, keys)) => menu.append(&MenuItem::with_id(
                app,
                format!("editor:{cmd}"),
                *text,
                false,
                Some(*keys).filter(|k| !k.is_empty()),
            )?)?,
            None => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

/// Makes the Playback and Timeline menus show their keys without taking them, so a key typed
/// into a text field reaches the field. Call once the app menu is installed (in `setup`).
pub fn editor_keys_display_only() {
    // SAFETY: setup runs on the main thread after Tauri installs the app menu.
    unsafe { crate::objc::menus_keys_display_only(&EDITOR_MENUS) };
}

/// Enables the Playback and Timeline items while the editor window is focused.
pub fn editor_focused<R: Runtime>(app: &AppHandle<R>, focused: bool) {
    let Some(menu) = app.menu() else {
        return;
    };
    for kind in menu.items().unwrap_or_default() {
        let Some(sub) = kind.as_submenu() else {
            continue;
        };
        if !sub.text().is_ok_and(|t| EDITOR_MENUS.contains(&t.as_str())) {
            continue;
        }
        for it in sub.items().unwrap_or_default() {
            if let Some(item) = it.as_menuitem()
                && let Err(e) = item.set_enabled(focused)
            {
                tracing::warn!("menu enable: {e}");
            }
        }
    }
}

pub fn handle<R: Runtime>(app: &AppHandle<R>, ev: MenuEvent) {
    let Some(core) = app.try_state::<Arc<Core>>().map(|c| c.inner().clone()) else {
        return;
    };
    let shown = match ev.id().as_ref() {
        "app:about" => core.show_window("about", true),
        "app:recorder" => core.show_window("panel", true),
        "app:library" => core.show_window("library", true),
        "app:import_video" => core.show_window("library", true).map(|()| {
            let core = core.clone();
            std::thread::spawn(move || {
                if let Err(e) = core.import_video_choose() {
                    core.emit(
                        "video-import",
                        serde_json::json!({ "state": "failed", "error": e }),
                    );
                }
            });
        }),
        "app:export" if core.editor_dir().is_some() => {
            core.emit("editor-export-sheet", serde_json::json!({}));
            Ok(())
        }
        id if id.starts_with("editor:") && core.editor_dir().is_some() => {
            let command = &id["editor:".len()..];
            core.emit("editor-command", serde_json::json!({ "command": command }));
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(e) = shown {
        tracing::warn!("menu {}: {e}", ev.id().as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(menu: &[Row]) -> serde_json::Value {
        menu.iter()
            .map(|r| match r {
                Some((cmd, title, keys)) => serde_json::json!([cmd, title, keys]),
                None => serde_json::json!("-"),
            })
            .collect()
    }

    #[test]
    fn playback_and_timeline_items_in_the_phones_order() {
        let titles = |m: &[Row]| m.iter().flatten().map(|r| r.1).collect::<Vec<_>>();
        assert_eq!(
            titles(PLAYBACK),
            [
                "Play or Pause",
                "Play Backward",
                "Stop",
                "Play Forward",
                "Back One Frame",
                "Forward One Frame",
                "Back One Second",
                "Forward One Second",
                "Previous Cut",
                "Next Cut",
                "Previous Marker",
                "Next Marker",
                "Go to Start",
                "Go to End",
            ]
        );
        assert_eq!(
            titles(TIMELINE),
            [
                "Split at Playhead",
                "Hold Frame",
                "Delete",
                "Mark In",
                "Mark Out",
                "Clear Selection",
                "Add Text",
                "Add Blur Box",
                "Add Zoom",
                "Draw on the Screen",
                "Add Marker",
                "Add Picture…",
                "Add Video…",
                "Add Sticker…",
                "Add Music…",
                "Add Sound Effect…",
                "Add Text to Speech…",
                "Join Recording…",
                "Zoom In",
                "Zoom Out",
                "Snapping",
                "Save Frame as Picture",
                "Export…",
            ]
        );
        assert_eq!(EDITOR_MENUS, ["Playback", "Timeline"]);
    }

    /// The UI test (`ui/tests/editorkeys.test.ts`) checks each of these keys runs the same
    /// command as its menu item.
    #[test]
    fn menus_match_the_ui_fixture() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/tests/editor_menu.json");
        let fixture: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(fixture["Playback"], rows(PLAYBACK));
        assert_eq!(fixture["Timeline"], rows(TIMELINE));
    }
}
