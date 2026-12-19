#!/bin/sh
# Builds the Gizlet OS package dist/<id>-<version>-aarch64-unknown-linux-gnu-lite.gzl
# on a Mac or Linux host with zig, Rust target aarch64-unknown-linux-gnu, Python 3.11+,
# and Gizlet runtime 1's libraylib.so in GIZLET_RAYLIB_LIB.
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

python=${PYTHON:-python3}
: "${GIZLET_RAYLIB_LIB:?set GIZLET_RAYLIB_LIB to the folder holding runtime 1 libraylib.so}"
[ -f "$GIZLET_RAYLIB_LIB/libraylib.so" ] || { echo "no libraylib.so in $GIZLET_RAYLIB_LIB" >&2; exit 1; }
target=aarch64-unknown-linux-gnu

version=$("$python" -c 'import tomllib; print(tomllib.load(open("gizlet.toml", "rb"))["version"], end="")')

# bindgen reads raylib.h for the device: give it zig's glibc headers.
zig_lib=$(zig env | sed -n -e 's/.*\.lib_dir = "\(.*\)".*/\1/p' -e 's/.*"lib_dir": *"\([^"]*\)".*/\1/p')
inc=$zig_lib/libc/include
[ -d "$inc/generic-glibc" ] || { echo "zig's glibc headers are missing under $inc" >&2; exit 1; }

export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$root/scripts/zig-cc"
export CC_aarch64_unknown_linux_gnu="$root/scripts/zig-cc"
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_unknown_linux_gnu="-isystem $inc/aarch64-linux-gnu -isystem $inc/generic-glibc -isystem $inc/any-linux-any"
export GIZLET_APP_VERSION="$version"

cargo build --release --locked --target "$target" --features gizlet-os

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$stage/bin" "$stage/licenses"
cp "${CARGO_TARGET_DIR:-target}/$target/release/shelf-launcher" "$stage/bin/"
cp -R assets "$stage/assets"
cp LICENSE NOTICE ASSETS.md "$stage/licenses/"
if [ -d licenses ]; then
    cp -R licenses/. "$stage/licenses/"
fi

"$python" scripts/pack.py "$root" "$stage" "$root/dist"
