//! The lists both interfaces choose effects from.

use serde_json::Value;

/// `SC_BLESS=1` writes it.
#[test]
fn the_interfaces_copy_of_the_effects_is_this_list() {
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lib/effects.json");
    let list = sc_core::effects::offered();
    if std::env::var_os("SC_BLESS").is_some() {
        let text = serde_json::to_string_pretty(&list).expect("json") + "\n";
        std::fs::write(&file, text).expect("written");
    }
    let copy: Value =
        serde_json::from_slice(&std::fs::read(&file).expect("effects.json")).expect("json");
    assert_eq!(copy, list);
    for (what, n) in [
        ("filters", 14),
        ("ramps", 7),
        ("voices", 10),
        ("sounds", 20),
    ] {
        let items = list[what].as_array().expect(what);
        assert_eq!(items.len(), n, "{what}");
        assert!(
            items
                .iter()
                .all(|i| i["id"].is_string() && i["name"].is_string())
        );
    }
}
