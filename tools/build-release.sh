#!/bin/sh
# Builds the program of a release on Linux, for Windows on x64. Needs Rust with the target x86_64-pc-windows-gnu, cargo-zigbuild with
# zig, and a resource compiler. Signing comes after that: see sign-release.py.
set -eu
target=x86_64-pc-windows-gnu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$root"

need() {
    command -v "$1" > /dev/null 2>&1 || { echo "build-release: $1 is missing${2:+ ($2)}" >&2; exit 1; }
}
need cargo
need cargo-zigbuild
# Without it cargo only warns, and the program has no icon, no manifest and no version.
need x86_64-w64-mingw32-windres "the resource compiler, from binutils-mingw-w64-x86-64"

# No folder of this computer may be readable in the program. The last rule that fits counts. The odd
# character between the rules lets folders have spaces in their names.
sep=$(printf '\037')
rules=
hide() {
    rules="$rules${rules:+$sep}--remap-path-prefix=$1=$2"
}
cargo_home=${CARGO_HOME:-$HOME/.cargo}
hide "$HOME" home
hide "$cargo_home" cargo
hide "$cargo_home/registry/src" crates
hide "${RUSTUP_HOME:-$HOME/.rustup}" rust
hide "$root" smooth
export CARGO_ENCODED_RUSTFLAGS="$rules"

build() {
    cargo zigbuild --release --locked --target "$target" --target-dir "$root/target" -p "$1"
}
out=$root/target/$target/release
dll=$out/smooth_player_klang.dll
exe=$out/smooth.exe

# First the equalizer of Smooth Player: the program carries it inside.
build smooth-player-klang
[ -s "$dll" ] || { echo "build-release: $dll was not made" >&2; exit 1; }
export SMOOTH_KLANG="$dll"
build smooth-shell
[ -s "$exe" ] || { echo "build-release: $exe was not made" >&2; exit 1; }

printf '%s\n' "$exe" "$dll"
