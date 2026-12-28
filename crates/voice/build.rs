//! Links the voice library when third_party/voice/build.sh has made one for this target. Without
//! it the crate still builds, and says that speech isn't part of the build (ADR-135).

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(voice_library)");
    println!("cargo::rerun-if-env-changed=SC_VOICE_DIR");
    println!("cargo::rerun-if-env-changed=SC_REQUIRE_VOICE");
    let var = |name: &str| env::var(name).unwrap_or_default();
    let (os, arch) = (var("CARGO_CFG_TARGET_OS"), var("CARGO_CFG_TARGET_ARCH"));
    let sim = var("CARGO_CFG_TARGET_ABI") == "sim";
    let plat = match (os.as_str(), arch.as_str()) {
        ("macos", "aarch64") => "macos-arm64",
        ("ios", "aarch64") if sim => "ios-sim-arm64",
        ("ios", "aarch64") => "ios-arm64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-arm64",
        ("windows", "x86_64") => "windows-x86_64",
        _ => "none",
    };
    let dir = env::var_os("SC_VOICE_DIR").map_or_else(
        || {
            PathBuf::from(var("CARGO_MANIFEST_DIR"))
                .join("../../third_party/out")
                .join(format!("voice-{plat}"))
        },
        PathBuf::from,
    );
    let file = if os == "windows" {
        "sc_voice.lib"
    } else {
        "libsc_voice.a"
    };
    let library = dir.join(file);
    println!("cargo::rerun-if-changed={}", library.display());
    if !library.is_file() {
        assert!(
            env::var_os("SC_REQUIRE_VOICE").is_none(),
            "{} is missing: third_party/voice/build.sh lib {plat}",
            library.display()
        );
        return;
    }
    println!("cargo::rustc-cfg=voice_library");
    println!("cargo::rustc-link-search=native={}", dir.display());
    println!("cargo::rustc-link-lib=static=sc_voice");
    match os.as_str() {
        "macos" | "ios" => {
            println!("cargo::rustc-link-lib=c++");
            println!("cargo::rustc-link-lib=framework=Foundation");
        }
        "linux" => println!("cargo::rustc-link-lib=stdc++"),
        "windows" => {
            println!("cargo::rustc-link-lib=advapi32");
            println!("cargo::rustc-link-lib=shell32");
        }
        _ => {}
    }
}
