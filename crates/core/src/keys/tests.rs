use super::*;

const MS: i64 = 1_000_000;
const S: i64 = 1_000 * MS;

fn held(s: &str) -> Held {
    Held {
        control: s.contains('c'),
        alt: s.contains('a'),
        shift: s.contains('s'),
        meta: s.contains('m'),
    }
}

fn shown(h: &str, code: &str, typed: Option<char>, mac: bool) -> Option<String> {
    Shortcut::new(held(h), code, typed, mac).map(|s| s.shown)
}

#[test]
fn a_shortcut_reads_as_the_system_writes_it() {
    let mac = |h, c, t| shown(h, c, t, true).expect("a shortcut");
    let win = |h, c, t| shown(h, c, t, false).expect("a shortcut");
    assert_eq!(mac("sm", "KeyS", Some('s')), "⇧⌘S");
    assert_eq!(mac("casm", "ArrowLeft", None), "⌃⌥⇧⌘←");
    assert_eq!(mac("m", "KeyQ", Some('a')), "⌘A", "the layout in use");
    assert_eq!(mac("m", "Digit1", Some('&')), "⌘1");
    assert_eq!(mac("m", "Space", Some(' ')), "⌘Space");
    assert_eq!(mac("", "F5", None), "F5");
    assert_eq!(win("cs", "KeyT", Some('T')), "Ctrl + Shift + T");
    assert_eq!(win("a", "Tab", Some('\t')), "Alt + Tab");
    assert_eq!(win("m", "KeyE", None), "Win + E");
}

#[test]
fn typing_is_never_a_shortcut() {
    for h in ["", "s", "a", "as"] {
        assert_eq!(shown(h, "KeyP", Some('p'), true), None, "{h}");
    }
    for h in ["", "s"] {
        assert_eq!(shown(h, "KeyP", Some('p'), false), None, "{h}");
        assert_eq!(shown(h, "Enter", None, false), None, "{h}");
    }
}

fn recorded(dir: &Path, pressed: &[(i64, &str, char)]) {
    let mut p = ProjectV1::new_recording(
        "id".into(),
        "t".into(),
        "now".into(),
        "v".into(),
        crate::time::ClockKind::MachHost,
    );
    p.edl = crate::edit::edl_between_pauses(10 * S, &[(4 * S, 6 * S)]);
    p.save(dir).expect("save");
    let lines: Vec<String> = pressed
        .iter()
        .filter_map(|(t, code, c)| Some(Shortcut::new(held("m"), code, Some(*c), true)?.line(*t)))
        .collect();
    std::fs::write(dir.join(FILE_NAME), lines.join("\n") + "\n{\"t\":12").expect("write");
}

#[test]
fn a_new_recording_shows_its_shortcuts_where_they_were_pressed() {
    let dir = std::env::temp_dir().join(format!("sc-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    recorded(
        &dir,
        &[
            (S, "KeyC", 'c'),
            (S + 500 * MS, "KeyV", 'v'),
            (S + 900 * MS, "KeyV", 'v'),
            (7 * S, "KeyZ", 'z'),
            (9 * S + 500 * MS, "KeyR", 'r'),
            (9 * S + 500 * MS, "KeyW", 'w'),
        ],
    );
    assert_eq!(show_new(&dir, &["Super+KeyR".into()]).expect("show"), 4);
    let p = ProjectV1::load(&dir).expect("load");
    let got: Vec<_> = p
        .text
        .iter()
        .map(|t| (&*t.content, t.start_tl_ns / MS, t.end_tl_ns / MS))
        .collect();
    assert_eq!(
        got,
        [
            ("⌘C", 1_000, 1_500),
            ("⌘V ×2", 1_500, 3_900),
            ("⌘Z", 5_000, 7_000),
            ("⌘W", 7_500, 8_000),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(show_new(&dir, &[]).expect("no log"), 0);
}
