use super::*;

const MS: i64 = 1_000_000;
const ON: RectPt = RectPt {
    x: 100.0,
    y: 0.0,
    w: 1000.0,
    h: 500.0,
};

fn log(lines: &[&str]) -> Log {
    let dir = std::env::temp_dir().join(format!("sc-pointer-{}", crate::ids::new_id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join(FILE_NAME), lines.join("\n")).expect("write");
    let log = Log::read(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    log
}

fn line(ms: i64, x: f64, b: u8) -> String {
    format!(r#"{{"t":{},"x":{x},"y":250,"b":{b}}}"#, ms * MS)
}

fn x(l: &Log, ms: i64, smooth: bool) -> f64 {
    let whole = smooth.then_some((0, 60_000 * MS));
    l.at(ms * MS, 0, ON, whole).expect("a place").x
}

#[test]
fn a_look_lasts_until_the_next_and_null_hides_the_pointer() {
    let l = log(&[
        r#"{"t":0,"x":1,"y":1,"b":0,"c":{"n":0,"w":20,"h":30,"x":4,"y":5}}"#,
        r#"{"t":10,"x":2,"y":1,"b":0}"#,
        r#"{"t":20,"c":null}"#,
        r#"{"t":30,"c":{"n":1,"w":9,"h":9,"x":0,"y":0},"new":"key"}"#,
    ]);
    assert_eq!(l.look(15).map(|k| (k.n, k.w, k.y)), Some((0, 20.0, 5.0)));
    assert_eq!(l.look(25), None);
    assert_eq!(l.look(99).map(|k| k.n), Some(1));
}

#[test]
fn it_rests_until_it_moves_and_moves_evenly_between_lines() {
    let l = log(&[
        &line(0, 100.0, 0),
        &line(1000, 600.0, 0),
        &line(1016, 700.0, 0),
    ]);
    assert_eq!(x(&l, 500, false), 0.0);
    assert_eq!(x(&l, 1000, false), 0.5);
    assert!((x(&l, 1008, false) - 0.55).abs() < 1e-9);
    assert!((x(&l, 9000, false) - 0.6).abs() < 1e-9);
}

#[test]
fn a_smooth_path_wobbles_less_and_still_meets_each_click() {
    let mut lines = Vec::new();
    for i in 0..200i64 {
        let wobble = if i % 2 == 0 { 20.0 } else { -20.0 };
        let b = u8::from((100..104).contains(&i));
        lines.push(line(i * 16, 300.0 + i as f64 + wobble, b));
    }
    let l = log(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    let spread = |smooth| {
        (30..80)
            .map(|i| (x(&l, i * 16 + 16, smooth) - x(&l, i * 16, smooth)).abs())
            .fold(0.0, f64::max)
    };
    assert!(spread(false) > 0.03);
    assert!(spread(true) < 0.005, "{}", spread(true));
    assert!(
        (x(&l, 1600, true) - x(&l, 1600, false)).abs() < 1e-9,
        "at the click"
    );
}

#[test]
fn smoothing_stays_inside_its_span() {
    let l = log(&[&line(0, 100.0, 0), &line(1000, 1100.0, 0)]);
    let p = |span| l.at(1000 * MS, 0, ON, Some(span)).expect("a place").x;
    assert!(p((0, 2000 * MS)) < 0.9);
    assert!((p((1000 * MS, 2000 * MS)) - 1.0).abs() < 1e-9);
}

#[test]
fn a_moved_window_carries_the_pointer_and_an_earlier_window_does_not() {
    let l = log(&[
        r#"{"t":0,"r":{"x":0,"y":0,"w":10,"h":10}}"#,
        &line(100, 600.0, 0),
        &format!(
            r#"{{"t":{},"r":{{"x":350,"y":0,"w":1000,"h":500}}}}"#,
            200 * MS
        ),
    ]);
    let at = |ms: i64| l.at(ms * MS, 50 * MS, ON, None).expect("a place").x;
    assert_eq!(at(120), 0.5);
    assert_eq!(at(300), 0.25);
}

#[test]
fn a_still_pointer_fades_and_comes_back_as_it_moves() {
    let l = log(&[
        &line(0, 1.0, 0),
        &line(10_000, 2.0, 0),
        &line(11_000, 3.0, 0),
    ]);
    assert_eq!(l.in_use(1_900 * MS), 1.0);
    assert_eq!(l.in_use(2_150 * MS), 0.5);
    assert_eq!(l.in_use(5_000 * MS), 0.0);
    assert_eq!(l.in_use(9_850 * MS), 0.5);
    assert_eq!(l.in_use(10_500 * MS), 1.0, "a short rest shows no gap");
}

#[test]
fn rests_stand_in_for_clicks_only_when_buttons_are_unknown() {
    let quiet = |ms: i64, x: f64| format!(r#"{{"t":{},"x":{x},"y":250}}"#, ms * MS);
    let lines = [
        quiet(0, 200.0),
        quiet(3_000, 600.0),
        quiet(3_100, 800.0),
        quiet(3_200, 820.0),
        quiet(6_000, 5000.0),
        quiet(6_500, 810.0),
    ];
    let l = log(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(!l.parts[0].knows_buttons && l.presses.is_empty());
    let r = l.rests(0, 20_000 * MS, ON);
    assert_eq!(
        r.iter()
            .map(|r| (r.t_rec_ns / MS, r.at.x))
            .collect::<Vec<_>>(),
        vec![(3_100, 0.7)],
        "not where it began, passed by, left the picture, or came back to"
    );
    assert!(log(&[&line(0, 1.0, 0)]).parts[0].knows_buttons);
}

#[test]
fn presses_come_from_button_down_edges() {
    let l = log(&[
        &line(0, 1.0, 0),
        &line(10, 2.0, 1),
        &line(20, 3.0, 1),
        &line(30, 4.0, 0),
        "not json",
        &line(40, 5.0, 2),
    ]);
    let got: Vec<_> = l
        .presses
        .iter()
        .map(|p| (p.t_rec_ns / MS, p.at.x))
        .collect();
    assert_eq!(got, vec![(10, 2.0), (40, 5.0)]);
}

#[test]
fn a_press_eases_in_and_out_and_a_quick_one_lasts() {
    let l = log(&[
        &line(0, 1.0, 0),
        &line(1000, 1.0, 1),
        &line(1016, 1.0, 0),
        &line(3000, 1.0, 1),
        &line(5000, 1.0, 0),
    ]);
    assert_eq!(l.pressed(500 * MS), 0.0);
    assert_eq!(l.pressed(955 * MS), 0.5);
    assert_eq!(l.pressed(1100 * MS), 1.0);
    assert_eq!(l.pressed(1300 * MS), 0.0);
    assert_eq!(l.pressed(4000 * MS), 1.0, "held");
    assert_eq!(l.pressed(5045 * MS), 0.5);
}
