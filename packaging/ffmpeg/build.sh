#!/usr/bin/env bash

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
  PATH="$(dirname "$(command -v cl)"):$PATH"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

sources="${SOURCES:-$work/sources}"
mkdir -p "$sources"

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
  cp "$work/dav1d/lib/libdav1d.a" "$work/dav1d/lib/dav1d.lib"
fi
export PKG_CONFIG_PATH="$work/dav1d/lib/pkgconfig"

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
  --enable-demuxer=mov
  --enable-muxer=mp4
  --enable-muxer=rawvideo
  --enable-muxer=pcm_f32le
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
  --enable-protocol=file
  --enable-protocol=pipe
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
    configure_args+=(
      --arch=aarch64
      --target-os=darwin
      --extra-cflags="-mmacosx-version-min=11.0"
      --extra-ldflags="-mmacosx-version-min=11.0"
    )
    ;;
  x86_64-pc-windows-msvc)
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
  "../ffmpeg-$FFMPEG_VERSION/configure" "${configure_args[@]}"
  case "$target" in
    aarch64-*)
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
