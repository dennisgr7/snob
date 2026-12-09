#!/usr/bin/env bash
#
# Builds the minimal LGPL ffmpeg bundled with the desktop edition.
#
#     [SOURCES=DIR] packaging/ffmpeg/build.sh TARGET OUTPUT [TARBALL]
#
# TARGET is one of the desktop edition's five targets:
#   x86_64-pc-windows-msvc   aarch64-pc-windows-msvc
#   x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
#   aarch64-apple-darwin
#
# Reads each source's version, URL and SHA-256 from
# packaging/ffmpeg/source.env, downloads what TARBALL (FFmpeg's) or SOURCES
# (a directory the archives are looked for in, and left in for the release to
# publish beside the binaries) does not hold, and refuses any archive whose
# SHA-256 differs. Never enables GPL or nonfree components, network protocols
# or an external library but dav1d (BSD 2-Clause), which it builds from its
# own pinned source: FFmpeg's AV1 decoder decodes on a graphics card alone.
# Links everything statically into one binary and runs `check.sh` on it: what
# is not as said here is never packaged.
#
# Needs make, pkg-config, meson and ninja, with nasm on x86_64, MSVC's `cl` on
# Windows and perl on Windows arm64 (`gas-preprocessor.pl`, fetched here, is
# how MSVC's assembler reads the arm64 sources of both).
#
# Every command line snob gives ffmpeg (all of which this build must run):
#
#   1. Joining a video's best tracks (`crates/snob-engine/src/platform/ffmpeg/mod.rs`):
#      ffmpeg -nostdin -hide_banner -loglevel error -y \
#        -i <video> -i <audio> \
#        -map 0:v:0 -map 1:a:0 -c copy -movflags +faststart -f mp4 <out.part>
#
#   2. Decoding a reel's video (`crates/snob-engine/src/platform/ffmpeg/play.rs`):
#      ffmpeg -nostdin -hide_banner -loglevel error -protocol_whitelist file,pipe \
#        [-hwaccel dxva2] [-ss <seconds>] -i <video> -an \
#        [-vf scale=<w>:<h>:flags=bilinear] \
#        -pix_fmt <yuv420p|nv12> -fps_mode cfr -r <rate> \
#        -avioflags direct -f rawvideo pipe:1
#
#   3. Decoding a reel's sound (`crates/snob-engine/src/platform/ffmpeg/play.rs`):
#      ffmpeg -nostdin -hide_banner -loglevel error -protocol_whitelist file,pipe \
#        -i <audio> [-ss <seconds>] \
#        -vn -ac 2 -ar <rate> -f f32le pipe:1

set -euo pipefail

usage="usage: build.sh TARGET OUTPUT [TARBALL]"
target="${1:?$usage}"
output="${2:?$usage}"
given_tarball="${3:-}"

script_dir="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=source.env
. "$script_dir/source.env"

: "${FFMPEG_VERSION:?source.env must set FFMPEG_VERSION}"
: "${FFMPEG_URL:?source.env must set FFMPEG_URL}"
: "${FFMPEG_SHA256:?source.env must set FFMPEG_SHA256}"
: "${DAV1D_VERSION:?source.env must set DAV1D_VERSION}"
: "${DAV1D_URL:?source.env must set DAV1D_URL}"
: "${DAV1D_SHA256:?source.env must set DAV1D_SHA256}"
: "${GASPP_URL:?source.env must set GASPP_URL}"
: "${GASPP_SHA256:?source.env must set GASPP_SHA256}"

case "$target" in
  x86_64-pc-windows-msvc|aarch64-pc-windows-msvc)
    exe=.exe
    ;;
  x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu|aarch64-apple-darwin)
    exe=
    ;;
  *)
    echo "error: unsupported desktop target: $target" >&2
    exit 2
    ;;
esac

needed=(make pkg-config meson ninja)
case "$target" in
  x86_64-pc-windows-msvc) needed+=(nasm cl) ;;
  aarch64-pc-windows-msvc) needed+=(perl cl) ;;
  x86_64-*) needed+=(nasm) ;;
esac
for tool in "${needed[@]}"; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "error: building ffmpeg for $target needs ${needed[*]}; no $tool here" >&2
    exit 1
  fi
done

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    echo "error: need sha256sum or shasum to verify the FFmpeg tarball" >&2
    exit 1
  fi
}

if [ -n "$exe" ]; then
  # MSYS2 has a `link` of its own ahead of MSVC's on PATH: the linker is the
  # one beside the compiler.
  PATH="$(dirname "$(command -v cl)"):$PATH"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

sources="${SOURCES:-$work/sources}"
mkdir -p "$sources"

# Prints where the file at URL is, downloaded into SOURCES unless it is there
# already, and refuses one whose SHA-256 is not the pinned one.
fetched() {
  local url="$1" pinned="$2" file actual
  file="$sources/$(basename "$url")"
  if [ ! -f "$file" ]; then
    curl -fsSL "$url" -o "$file.part"
    mv "$file.part" "$file"
  fi
  actual="$(sha256_of "$file")"
  if [ "$actual" != "$pinned" ]; then
    echo "error: SHA-256 mismatch for $file" >&2
    echo "  expected: $pinned" >&2
    echo "  actual:   $actual" >&2
    exit 1
  fi
  printf '%s\n' "$file"
}

# A path as the native Windows programs of the build (meson, cl, link) read
# it; unchanged elsewhere.
native() {
  if [ -n "$exe" ] && command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$1"
  else
    printf '%s\n' "$1"
  fi
}

if [ -n "$given_tarball" ]; then
  mkdir -p "$work/given"
  cp "$given_tarball" "$work/given/$(basename "$FFMPEG_URL")"
  tarball="$(sources="$work/given" fetched "$FFMPEG_URL" "$FFMPEG_SHA256")"
else
  tarball="$(fetched "$FFMPEG_URL" "$FFMPEG_SHA256")"
fi
dav1d_tarball="$(fetched "$DAV1D_URL" "$DAV1D_SHA256")"

tar -xJf "$tarball" -C "$work"
src="$work/ffmpeg-$FFMPEG_VERSION"
if [ ! -x "$src/configure" ]; then
  echo "error: unpacked archive has no $src/configure" >&2
  exit 1
fi
tar -xJf "$dav1d_tarball" -C "$work"
if [ ! -f "$work/dav1d-$DAV1D_VERSION/meson.build" ]; then
  echo "error: unpacked archive has no dav1d-$DAV1D_VERSION/meson.build" >&2
  exit 1
fi

if [ "$target" = aarch64-pc-windows-msvc ]; then
  mkdir -p "$work/tools"
  cp "$(fetched "$GASPP_URL" "$GASPP_SHA256")" "$work/tools/gas-preprocessor.pl"
  chmod 755 "$work/tools/gas-preprocessor.pl"
  PATH="$work/tools:$PATH"
fi

# dav1d, static, the library alone. The same C runtime and the same oldest
# macOS as ffmpeg below.
dav1d_args=(
  --buildtype=release
  --default-library=static
  --prefix="$(native "$work/dav1d")"
  --libdir=lib
  -Denable_tools=false
  -Denable_examples=false
  -Denable_tests=false
)
case "$target" in
  *-pc-windows-msvc)
    export CC=cl
    dav1d_args+=(-Db_vscrt=mt)
    ;;
  aarch64-apple-darwin)
    dav1d_args+=(
      -Dc_args=-mmacosx-version-min=11.0
      -Dc_link_args=-mmacosx-version-min=11.0
    )
    ;;
esac
meson setup "$(native "$work/dav1d-build")" "$(native "$work/dav1d-$DAV1D_VERSION")" \
  "${dav1d_args[@]}"
meson install -C "$(native "$work/dav1d-build")"
if [ -n "$exe" ]; then
  # Meson names a static library `libdav1d.a` with MSVC too, and `link` looks
  # for the `dav1d.lib` that `-ldav1d` becomes.
  cp "$work/dav1d/lib/libdav1d.a" "$work/dav1d/lib/dav1d.lib"
fi
export PKG_CONFIG_PATH="$work/dav1d/lib/pkgconfig"

# Minimal LGPL configuration: only what snob's three command lines use.
# No --enable-gpl, no --enable-nonfree, no network, and no external library
# but the dav1d built above. --disable-autodetect stops configure from picking
# up shared libraries installed on the runner (zlib, iconv, alsa, xcb, etc.).
configure_args=(
  --disable-everything
  --disable-programs
  --enable-ffmpeg
  --disable-doc
  --disable-debug
  --disable-network
  --disable-autodetect
  --enable-static
  --disable-shared
  --pkg-config-flags=--static
  --enable-libdav1d
  # Containers and tracks: MP4/fMP4 in, MP4 join and raw frames/samples out.
  --enable-demuxer=mov
  --enable-muxer=mp4
  --enable-muxer=rawvideo
  --enable-muxer=pcm_f32le
  # Codecs: VP9, H.264, AV1 and AAC (including HE-AAC) decode; raw outputs
  # encode.
  --enable-decoder=vp9
  --enable-decoder=h264
  --enable-decoder=libdav1d
  --enable-decoder=aac
  --enable-encoder=rawvideo
  --enable-encoder=pcm_f32le
  --enable-parser=vp9
  --enable-parser=h264
  --enable-parser=av1
  --enable-parser=aac
  --enable-bsf=vp9_superframe
  --enable-bsf=vp9_superframe_split
  --enable-bsf=aac_adtstoasc
  # Local files and pipes only, matching -protocol_whitelist file,pipe.
  --enable-protocol=file
  --enable-protocol=pipe
  # Filters used by scaling (-vf scale=...:flags=bilinear), pixel format
  # conversion (-pix_fmt), audio resampling (-ac 2 -ar <rate>) and ffmpeg's
  # own filter graph.
  --enable-filter=scale
  --enable-filter=format
  --enable-filter=null
  --enable-filter=aresample
  --enable-filter=aformat
  --enable-filter=anull
  --enable-filter=trim
  --enable-filter=atrim
)

case "$target" in
  x86_64-unknown-linux-gnu)
    configure_args+=(
      --arch=x86_64
      --target-os=linux
    )
    ;;
  aarch64-unknown-linux-gnu)
    configure_args+=(
      --arch=aarch64
      --target-os=linux
    )
    ;;
  aarch64-apple-darwin)
    # The oldest macOS the bundle opens on (`LSMinimumSystemVersion` in
    # packaging/macos/Info.plist), Rust's own for this target.
    configure_args+=(
      --arch=aarch64
      --target-os=darwin
      --extra-cflags="-mmacosx-version-min=11.0"
      --extra-ldflags="-mmacosx-version-min=11.0"
    )
    ;;
  x86_64-pc-windows-msvc)
    # Static CRT (-MT) and deterministic PE timestamps (-Brepro), matching
    # .cargo/config.toml so ffmpeg.exe needs no VC++ redistributable.
    # Leading dashes avoid MSYS2 converting /MT or /Brepro into paths.
    configure_args+=(
      --toolchain=msvc
      --arch=x86_64
      --target-os=win32
      --extra-cflags="-MT"
      --extra-ldflags="-Brepro"
      --enable-dxva2
      --enable-hwaccel=vp9_dxva2
      --enable-hwaccel=h264_dxva2
    )
    ;;
  aarch64-pc-windows-msvc)
    # MSVC's armasm64.exe reads the arm64 sources through the
    # `gas-preprocessor.pl` put on PATH above: whatever is decoded in software
    # (every reel played at once, all of AV1) runs on NEON, not on plain C.
    configure_args+=(
      --toolchain=msvc
      --arch=aarch64
      --target-os=win32
      --extra-cflags="-MT"
      --extra-ldflags="-Brepro"
      --enable-dxva2
      --enable-hwaccel=vp9_dxva2
      --enable-hwaccel=h264_dxva2
    )
    ;;
esac

build_dir="$work/build"
mkdir -p "$build_dir"

jobs=1
if command -v nproc >/dev/null 2>&1; then
  jobs="$(nproc)"
elif command -v sysctl >/dev/null 2>&1; then
  jobs="$(sysctl -n hw.ncpu)"
fi

(
  cd "$build_dir"
  # Relative path to configure keeps the temporary work directory out of
  # FFMPEG_CONFIGURATION (`ffmpeg -buildconf`) and out of compiled __FILE__
  # strings.
  "../ffmpeg-$FFMPEG_VERSION/configure" "${configure_args[@]}"
  case "$target" in
    aarch64-*)
      # Whatever is decoded in software runs on NEON: a build whose assembler
      # could not read the arm64 sources, left with plain C, is refused.
      if ! grep -q '^#define HAVE_NEON 1$' config.h; then
        echo "error: ffmpeg was configured without NEON for $target" >&2
        exit 1
      fi
      ;;
  esac
  make -j"$jobs" "ffmpeg$exe"
)

mkdir -p "$(dirname "$output")"
cp "$build_dir/ffmpeg$exe" "$output"
if [ -z "$exe" ]; then
  chmod 755 "$output"
fi

bash "$script_dir/check.sh" "$target" "$output"
