#!/usr/bin/env bash
set -euo pipefail

# Builds the mobile_ffi crate for Android and generates its Kotlin bindings.
#
#   scripts/build-android.sh [--debug] [--out DIR] [ABI...]
#
# Writes DIR/jniLibs/<abi>/libmobile_ffi.so and DIR/kotlin/ (default: target/android).
# ABIs default to arm64-v8a, armeabi-v7a and x86_64.
#
# Needs cargo-ndk, the Rust targets of the ABIs, and the Android NDK: ANDROID_NDK_HOME, or
# version ${NUT_NDK_VERSION} in the Android SDK (ANDROID_HOME).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
NUT_NDK_VERSION="${NUT_NDK_VERSION:-28.2.13676358}"
MIN_SDK=26

fail() {
  echo "error: $*" >&2
  exit 1
}

PROFILE=release
OUT_DIR="${ROOT_DIR}/target/android"
ABIS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) PROFILE=debug ;;
    --out)
      [[ $# -ge 2 ]] || fail "--out needs a directory"
      mkdir -p "$2"
      OUT_DIR="$(cd "$2" && pwd)"
      shift
      ;;
    -h | --help)
      sed -n '4,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*) fail "unknown option '$1'" ;;
    *) ABIS+=("$1") ;;
  esac
  shift
done
[[ ${#ABIS[@]} -gt 0 ]] || ABIS=(arm64-v8a armeabi-v7a x86_64)

target_of() {
  case "$1" in
    arm64-v8a) echo aarch64-linux-android ;;
    armeabi-v7a) echo armv7-linux-androideabi ;;
    x86_64) echo x86_64-linux-android ;;
    *) fail "unsupported ABI '$1' (use arm64-v8a, armeabi-v7a or x86_64)" ;;
  esac
}

# Android Studio on macOS starts without the shell's PATH.
export PATH="${PATH}:${CARGO_HOME:-${HOME}/.cargo}/bin"

command -v cargo-ndk >/dev/null || fail "cargo-ndk is missing; run: cargo install cargo-ndk"

if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  for sdk in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "${HOME}/Library/Android/sdk" "${HOME}/Android/Sdk"; do
    if [[ -n "${sdk}" && -d "${sdk}/ndk/${NUT_NDK_VERSION}" ]]; then
      ANDROID_NDK_HOME="${sdk}/ndk/${NUT_NDK_VERSION}"
      break
    fi
  done
fi
[[ -d "${ANDROID_NDK_HOME:-}" ]] ||
  fail "Android NDK ${NUT_NDK_VERSION} not found; run: sdkmanager 'ndk;${NUT_NDK_VERSION}', or set ANDROID_NDK_HOME"
export ANDROID_NDK_HOME

TARGETS=()
NDK_ARGS=()
for abi in "${ABIS[@]}"; do
  target="$(target_of "${abi}")"
  TARGETS+=("${target}")
  NDK_ARGS+=(-t "${abi}")
done
if command -v rustup >/dev/null; then
  installed="$(rustup target list --installed)"
  missing=()
  for target in "${TARGETS[@]}"; do
    grep -qx "${target}" <<<"${installed}" || missing+=("${target}")
  done
  [[ ${#missing[@]} -eq 0 ]] ||
    fail "Rust targets are missing; run: rustup target add ${missing[*]}"
fi

# Panic messages contain source paths. Without this machine's own, everyone who builds this
# commit with the same tools gets the same library.
CARGO_DIR="${CARGO_HOME:-${HOME}/.cargo}"
# The standard library's paths depend on whether its source is installed (rust-src).
RUST_SRC="$(rustc --print sysroot)/lib/rustlib/src/rust"
RUST_COMMIT="$(rustc -vV | sed -n 's/^commit-hash: //p')"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${ROOT_DIR}=/src --remap-path-prefix=${CARGO_DIR}=/cargo --remap-path-prefix=${RUST_SRC}=/rustc/${RUST_COMMIT}"

BUILD_ARGS=(--lib -p mobile_ffi)
[[ "${PROFILE}" == debug ]] || BUILD_ARGS+=(--release)

cd "${ROOT_DIR}"
echo "==> Building libmobile_ffi.so (${PROFILE}) for ${ABIS[*]}"
mkdir -p "${OUT_DIR}/jniLibs"
cargo ndk "${NDK_ARGS[@]}" --platform "${MIN_SDK}" -o "${OUT_DIR}/jniLibs" build "${BUILD_ARGS[@]}"

# The bindings are the same for every ABI, so any of the libraries will do. The one in
# target/ is used because cargo-ndk may strip its copy, and with it the UniFFI metadata.
echo "==> Generating Kotlin bindings"
rm -rf "${OUT_DIR}/kotlin/uniffi/mobile_ffi"
cargo run --quiet -p mobile_ffi --features bindgen --bin uniffi-bindgen -- generate \
  --language kotlin --no-format --out-dir "${OUT_DIR}/kotlin" \
  "${CARGO_TARGET_DIR:-target}/${TARGETS[0]}/${PROFILE}/libmobile_ffi.so"

echo "==> Done: ${OUT_DIR}"
