#!/usr/bin/env bash
# Text to speech (docs/DECISIONS.md ADR-135), from the sources pinned in versions.toml:
#   third_party/voice/build.sh fetch        download and verify everything build.sh needs
#   third_party/voice/build.sh model        the voice files, into third_party/out/voice
#   third_party/voice/build.sh lib [PLAT]   ONNX Runtime with only the operators the model has and
#                                           our interface to it, as one static library in
#                                           third_party/out/voice-PLAT
#   third_party/voice/build.sh licenses     after a change of versions.toml: the license texts, into
#                                           third_party/native/all
# PLAT: macos-arm64, ios-arm64, ios-sim-arm64, linux-x86_64, linux-arm64, windows-x86_64; this
# machine's by default. Needs cmake, patch, python3 and a C++20 compiler, and ninja except on Windows.
# SC_VOICE_BUILD: another folder for the build tree.
set -euo pipefail
. "$(dirname -- "$0")/../lib.sh"
HERE="$TP_ROOT/voice"
TP_VERSIONS="$HERE/versions.toml"
VOICES="af_heart af_bella af_nicole af_aoede af_kore af_sarah af_nova af_alloy am_fenrir am_michael am_puck bf_emma bf_isabella bm_fable bm_george"
DEPS="abseil_cpp date eigen flatbuffers json kleidiai microsoft_gsl mp11 onnx protobuf pytorch_cpuinfo re2 safeint"

PYTHON=$(command -v python3 || command -v python || true)
[ -n "$PYTHON" ] || die "python3 is missing"

# A path as the programs of this system take it.
native() {
    if command -v cygpath >/dev/null; then cygpath -m "$1"; else printf '%s\n' "$1"; fi
}

host() {
    case "$(uname -s)-$(uname -m)" in
        Darwin-arm64) echo macos-arm64 ;;
        Linux-x86_64) echo linux-x86_64 ;;
        Linux-aarch64) echo linux-arm64 ;;
        MINGW*-x86_64 | MSYS*-x86_64) echo windows-x86_64 ;;
        *) die "no voice library for $(uname -sm)" ;;
    esac
}

protoc_for_host() {
    case "$(host)" in
        macos-*) echo protoc_mac_universal ;;
        linux-x86_64) echo protoc_linux_x64 ;;
        linux-arm64) echo protoc_linux_aarch64 ;;
        windows-*) echo protoc_win64 ;;
    esac
}

fetch_sources() {
    local d
    for d in onnxruntime $DEPS "$(protoc_for_host)"; do fetch "$d" >/dev/null; done
}

fetch_model() {
    local v
    for v in model $VOICES; do fetch "$v" >/dev/null; done
}

model() {
    local out="$TP_OUT/voice" v
    rm -rf "$out"
    mkdir -p "$out"
    cp "$(fetch model)" "$out/model.onnx"
    for v in $VOICES; do cp "$(fetch "$v")" "$out/$v.bin"; done
    log "$(du -sh "$out" | cut -f1) of voice files in $out"
}

# Without the network: what ONNX Runtime's CMake files would download is laid out as a mirror.
lay_out() {
    local d url
    unpack "$(fetch onnxruntime)" "$SRC"
    rm -rf "$MIRROR"
    for d in $DEPS "$(protoc_for_host)"; do
        url=$(pin "$d" url)
        mkdir -p "$MIRROR/$(dirname "${url#https://}")"
        cp "$(fetch "$d")" "$MIRROR/${url#https://}"
    done
    rm -rf "$PY"
    mkdir -p "$PY"
    "$PYTHON" - "$(native "$(fetch flatbuffers)")" "$(native "$PY")" <<'EOS'
import sys, zipfile
from pathlib import Path
with zipfile.ZipFile(sys.argv[1]) as z:
    for n in z.namelist():
        inner = n.partition("/python/")[2]
        if inner.startswith("flatbuffers/") and inner.endswith(".py"):
            to = Path(sys.argv[2], inner)
            to.parent.mkdir(parents=True, exist_ok=True)
            to.write_bytes(z.read(n))
EOS
}

lib() {
    local plat=${1:-$(host)} root=${SC_VOICE_BUILD:-$TP_BUILD/voice} out args=() ar libs f
    B="$root/$plat"
    SRC="$root/src"
    MIRROR="$root/mirror"
    PY="$root/python"
    out="$TP_OUT/voice-$plat"
    for f in cmake patch ninja; do
        [ "$f-${plat%%-*}" = ninja-windows ] || command -v "$f" >/dev/null || die "$f is missing"
    done
    lay_out
    rm -rf "$B" "$out"
    mkdir -p "$B" "$out"
    args=(
        -DCMAKE_BUILD_TYPE=Release
        -DCMAKE_COMPILE_WARNING_AS_ERROR=OFF
        -Donnxruntime_CMAKE_DEPS_MIRROR_DIR="$(native "$MIRROR")"
        -DFETCHCONTENT_TRY_FIND_PACKAGE_MODE=NEVER
        -Donnxruntime_USE_TELEMETRY=OFF
        -Donnxruntime_BUILD_SHARED_LIB=OFF
        -Donnxruntime_BUILD_UNIT_TESTS=OFF
        -Donnxruntime_REDUCED_OPS_BUILD=ON
        -Donnxruntime_DISABLE_ML_OPS=ON
        -Donnxruntime_DISABLE_GENERATION_OPS=ON
        -Donnxruntime_DISABLE_SPARSE_TENSORS=ON
        -Donnxruntime_DISABLE_OPTIONAL_TYPE=ON
        -Donnxruntime_DISABLE_FLOAT8_TYPES=ON
        -Donnxruntime_DISABLE_FLOAT4_TYPES=ON
        -Donnxruntime_DISABLE_DEVICE_DISCOVERY=ON
        -Donnxruntime_DISABLE_EXTERNAL_INITIALIZERS=ON
    )
    case "$plat" in
        *arm64) args+=(-Donnxruntime_USE_KLEIDIAI=ON) ;;
    esac
    case "$plat" in
        macos-arm64) args+=(-DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0) ;;
        ios-arm64) args+=(-DCMAKE_OSX_SYSROOT=iphoneos) ;;
        ios-sim-arm64) args+=(-DCMAKE_OSX_SYSROOT=iphonesimulator) ;;
    esac
    case "$plat" in
        ios-*) args+=(-DCMAKE_SYSTEM_NAME=iOS -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=26.0) ;;
    esac
    case "$plat" in
        # The C runtime as a DLL in all of it, as Rust links it. Protobuf's own default is the other.
        windows-*)
            args+=(
                -A x64
                -DONNX_USE_MSVC_STATIC_RUNTIME=OFF
                -Dprotobuf_MSVC_STATIC_RUNTIME=OFF
                -DABSL_MSVC_STATIC_RUNTIME=OFF
            )
            ;;
        *) args+=(-G Ninja) ;;
    esac

    log "operators: $(tr ',' '\n' < "$HERE/operators.config" | wc -l | tr -d ' ') lines of them kept"
    PYTHONPATH="$(native "$PY")" "$PYTHON" "$(native "$SRC/tools/ci_build/reduce_op_kernels.py")" \
        --cmake_build_dir "$(native "$B/ort")" --is_extended_minimal_build_or_higher \
        "$(native "$HERE/operators.config")"
    log "configure ONNX Runtime $(pin onnxruntime version) for $plat"
    cmake -S "$(native "$SRC/cmake")" -B "$(native "$B/ort")" "${args[@]}"
    cmake --build "$(native "$B/ort")" --config Release --parallel "${JOBS:-$(ncpu)}"

    # Everything but the build tools' own libraries, and ours last, which nothing else needs.
    libs="$B/libs.txt"
    find "$B/ort" \( -name '*.a' -o -name '*.lib' \) \
        | grep -vE 'protoc|flatc|(lib)?protobuf\.(a|lib)$|gtest|gmock|/op_reduction' | LC_ALL=C sort > "$libs"
    cmake -S "$(native "$HERE")" -B "$(native "$B/ours")" "${args[@]}" \
        -DORT_INCLUDE="$(native "$SRC/include/onnxruntime/core/session")"
    cmake --build "$(native "$B/ours")" --config Release
    find "$B/ours" -name 'libsc_voice_c.a' -o -name 'sc_voice_c.lib' >> "$libs"
    case "$plat" in
        macos-* | ios-*)
            xcrun libtool -static -no_warning_for_no_symbols -filelist "$libs" -o "$out/libsc_voice.a"
            xcrun strip -S "$out/libsc_voice.a"
            ;;
        linux-*)
            { echo "CREATE $out/libsc_voice.a"; sed 's/^/ADDLIB /' "$libs"; echo SAVE; echo END; } | ar -M
            strip --strip-debug "$out/libsc_voice.a"
            ;;
        windows-*)
            ar=$(sed -n 's/^CMAKE_AR:FILEPATH=//p' "$B/ort/CMakeCache.txt")
            cygpath -m -f "$libs" > "$libs.win"
            MSYS2_ARG_CONV_EXCL='*' "$ar" /NOLOGO "/OUT:$(cygpath -m "$out/sc_voice.lib")" \
                "@$(cygpath -m "$libs.win")"
            ;;
    esac
    no_network "$out" "$plat"
    f=$(find "$out" -name '*sc_voice.*')
    log "$(du -h "$f" | cut -f1) $f"
}

# The library must not be able to talk to anyone, whatever a later version turns on.
no_network() {
    local names='(socket|connect|getaddrinfo|gethostbyname|sendto|curl_easy_[a-z]+|CFReadStream[A-Za-z]*HTTP[A-Za-z]*|CFSocket[A-Za-z]*|nw_connection[a-z_]*|WSAStartup|WinHttp[A-Za-z]+|Internet[A-Z][A-Za-z]+)'
    local hits
    if LC_ALL=C grep -aqF 'data.microsoft.com' "$1"/*sc_voice.*; then
        die "the voice library has the address of a telemetry server"
    fi
    case "$2" in
        windows-*) hits=$(LC_ALL=C grep -aoE "__imp_$names" "$1"/sc_voice.lib | sort -u || true) ;;
        *) hits=$(nm -u "$1"/libsc_voice.a 2>/dev/null | grep -wE "(U )?_?$names" | sort -u || true) ;;
    esac
    [ -z "$hits" ] || die "the voice library calls the network: $hits"
}

licenses() {
    local to="$TP_ROOT/native/all"
    "$PYTHON" -I - "$TP_DOWNLOADS" "$HERE/versions.toml" "$to" <<'EOS'
import sys, tarfile, tomllib, zipfile
from pathlib import Path
downloads, versions, to = map(Path, sys.argv[1:])
pins = tomllib.loads(versions.read_text())
wanted = {
    "onnxruntime": {"LICENSE": "onnxruntime-LICENSE", "ThirdPartyNotices.txt": "onnxruntime-ThirdPartyNotices.txt"},
    "abseil_cpp": {"LICENSE": "abseil-LICENSE"},
    "date": {"LICENSE.txt": "date-LICENSE.txt"},
    "eigen": {"COPYING.MPL2": "eigen-COPYING.MPL2"},
    "flatbuffers": {"LICENSE": "flatbuffers-LICENSE"},
    "json": {"LICENSE.MIT": "nlohmann-json-LICENSE.MIT"},
    "kleidiai": {"LICENSES/Apache-2.0.txt": "kleidiai-LICENSE-Apache-2.0", "LICENSES/BSD-3-Clause.txt": "kleidiai-LICENSE-BSD-3-Clause"},
    "microsoft_gsl": {"LICENSE": "gsl-LICENSE"},
    "onnx": {"LICENSE": "onnx-LICENSE"},
    "protobuf": {"LICENSE": "protobuf-LICENSE"},
    "pytorch_cpuinfo": {"LICENSE": "cpuinfo-LICENSE"},
    "re2": {"LICENSE": "re2-LICENSE"},
    "safeint": {"LICENSE": "safeint-LICENSE"},
}
for name, files in wanted.items():
    path = downloads / pins[name]["file"]
    if path.suffix == ".zip":
        z = zipfile.ZipFile(path)
        read = {n.partition("/")[2]: (lambda n=n: z.read(n)) for n in z.namelist()}
    else:
        t = tarfile.open(path)
        read = {m.name.partition("/")[2]: (lambda m=m: t.extractfile(m).read()) for m in t if m.isfile()}
    for inner, out in files.items():
        (to / out).write_bytes(read[inner]().replace(b"\r\n", b"\n"))
EOS
}

case "${1:-}" in
    licenses) fetch_sources; licenses ;;
    fetch) fetch_sources; fetch_model ;;
    model) model ;;
    lib) lib "${2:-}" ;;
    *) sed -n '2,14p' "$0" >&2; exit 2 ;;
esac
