#!/usr/bin/env bash
#
# Builds the minimal LGPL ffmpeg bundled with the desktop edition.
#
#     packaging/ffmpeg/build.sh TARGET OUTPUT [TARBALL]
#
# TARGET is one of the desktop edition's five targets:
#   x86_64-pc-windows-msvc   aarch64-pc-windows-msvc
#   x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
#   aarch64-apple-darwin
#
# Reads version, URL and SHA-256 from packaging/ffmpeg/source.env, downloads
# the tarball when TARBALL is not given, and refuses any tarball whose
# SHA-256 differs. Never enables GPL or nonfree components, external
# libraries or network protocols; links libav* statically into one binary,
# and runs `check.sh` on it: what is not as said here is never packaged.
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

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

if [ -n "$given_tarball" ]; then
  tarball="$given_tarball"
else
  tarball="$work/ffmpeg-$FFMPEG_VERSION.tar.xz"
  curl -fsSL "$FFMPEG_URL" -o "$tarball"
fi

actual="$(sha256_of "$tarball")"
if [ "$actual" != "$FFMPEG_SHA256" ]; then
  echo "error: FFmpeg tarball SHA-256 mismatch" >&2
  echo "  expected: $FFMPEG_SHA256" >&2
  echo "  actual:   $actual" >&2
  exit 1
fi

tar -xJf "$tarball" -C "$work"
src="$work/ffmpeg-$FFMPEG_VERSION"
if [ ! -x "$src/configure" ]; then
  echo "error: unpacked archive has no $src/configure" >&2
  exit 1
fi

# Minimal LGPL configuration: only what snob's three command lines use.
# No --enable-gpl, no --enable-nonfree, no external libraries, no network.
# --disable-autodetect stops configure from picking up shared libraries
# installed on the runner (zlib, iconv, alsa, xcb, etc.).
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
  # Containers and tracks: MP4/fMP4 in, MP4 join and raw frames/samples out.
  --enable-demuxer=mov
  --enable-muxer=mp4
  --enable-muxer=rawvideo
  --enable-muxer=pcm_f32le
  # Codecs: VP9, H.264 and AAC (including HE-AAC) decode; raw outputs encode.
  --enable-decoder=vp9
  --enable-decoder=h264
  --enable-decoder=aac
  --enable-encoder=rawvideo
  --enable-encoder=pcm_f32le
  --enable-parser=vp9
  --enable-parser=h264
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
    # MSVC's armasm64.exe requires an external gas-preprocessor.pl script not
    # shipped with Visual Studio or MSYS2; --disable-asm builds cleanly with
    # MSVC alone while DXVA2 handles hardware decode on Windows.
    configure_args+=(
      --toolchain=msvc
      --arch=aarch64
      --target-os=win32
      --extra-cflags="-MT"
      --extra-ldflags="-Brepro"
      --disable-asm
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
  make -j"$jobs" "ffmpeg$exe"
)

mkdir -p "$(dirname "$output")"
cp "$build_dir/ffmpeg$exe" "$output"
if [ -z "$exe" ]; then
  chmod 755 "$output"
fi

bash "$script_dir/check.sh" "$target" "$output"
