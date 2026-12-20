#!/usr/bin/env bash

set -euo pipefail

usage="usage: check.sh TARGET FFMPEG"
target="${1:?$usage}"
ffmpeg="${2:?$usage}"

script_dir="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=source.env
. "$script_dir/source.env"

case "$ffmpeg" in
  /*|[A-Za-z]:*) ;;
  *) ffmpeg="$PWD/$ffmpeg" ;;
esac

export MSYS2_ARG_CONV_EXCL='*'

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM
clips=(vp9 h264 av1)
cp "$script_dir"/check/*.mp4 "$script_dir/check/aac.m4a" "$work/"
cd "$work"

fail() {
  echo "error: the ffmpeg built for $target $*" >&2
  exit 1
}

said() {
  "$ffmpeg" -hide_banner "$@" 2>&1 | tr -d '\r'
}

[ "${SOURCES_REF##*:}" = "sources-ffmpeg-$FFMPEG_VERSION-dav1d-$DAV1D_VERSION" ] \
  || fail "is not what source.env's SOURCES_REF names: $SOURCES_REF"
for pinned in "FFmpeg $FFMPEG_VERSION" "$FFMPEG_URL" "$FFMPEG_SHA256" \
  "dav1d $DAV1D_VERSION" "$DAV1D_URL" "$DAV1D_SHA256" "oras pull $SOURCES_REF" \
  "ffmpeg-$FFMPEG_VERSION.tar.xz dav1d-$DAV1D_VERSION.tar.xz"; do
  grep -qF -- "$pinned" "$script_dir/FFMPEG-SOURCE.txt" \
    || fail "is not what FFMPEG-SOURCE.txt says: it has no \"$pinned\""
done

version="$(said -version | head -n 1)"
case "$version" in
  "ffmpeg version $FFMPEG_VERSION "*) ;;
  *) fail "is not $FFMPEG_VERSION: $version" ;;
esac

license="$(said -L)"
case "$license" in
  *"GNU Lesser General Public"*"version 2.1 of the License"*) ;;
  *) fail "is not under the LGPL v2.1: $license" ;;
esac
config="$(said -buildconf)"
for flag in --enable-gpl --enable-nonfree --enable-version3; do
  case "$config" in
    *"$flag"*) fail "was configured with $flag" ;;
  esac
done
libraries="$(printf '%s\n' "$config" | tr ' ' '\n' | grep -e '^--enable-lib' | sort -u | tr '\n' ' ' | sed 's/ $//')"
[ "$libraries" = "--enable-libdav1d" ] \
  || fail "links \"$libraries\", not dav1d alone"

listed() {
  sort -u | tr '\n' ' ' | sed 's/ $//'
}
decoders="$(said -decoders | sed '1,/^ ------/d' | awk 'NF {print $2}' | listed)"
[ "$decoders" = "aac h264 libdav1d vp9" ] \
  || fail "decodes \"$decoders\", not aac, h264, vp9 and AV1 through dav1d alone"
protocols="$(said -protocols | sed '1,/^Input:/d' | grep -v ':$' | awk 'NF {print $1}' | listed)"
[ "$protocols" = "file pipe" ] || fail "reads \"$protocols\", not files and pipes alone"

hwaccels="$(said -hwaccels | sed 1d | awk 'NF {print $1}' | listed)"
case "$target" in
  *-windows-*) wanted=dxva2 ;;
  *) wanted= ;;
esac
[ "$hwaccels" = "$wanted" ] || fail "has the hardware decoders \"$hwaccels\", not \"$wanted\""

bytes_of() {
  wc -c < "$1" | tr -d ' '
}

quiet=(-nostdin -hide_banner -loglevel error)
local_only=(-protocol_whitelist file,pipe)

for clip in "${clips[@]}"; do
  for layout in yuv420p nv12; do
    "$ffmpeg" "${quiet[@]}" "${local_only[@]}" -i "$clip.mp4" -an \
      -pix_fmt "$layout" -fps_mode cfr -r 30 -avioflags direct -f rawvideo pipe:1 > frames
    [ "$(bytes_of frames)" = $((64 * 96 * 3 / 2 * 30)) ] \
      || fail "decoded $(bytes_of frames) bytes of $clip as $layout, not 30 frames"
  done
  "$ffmpeg" "${quiet[@]}" "${local_only[@]}" -ss 0.500000 -i "$clip.mp4" -an \
    -vf scale=32:48:flags=bilinear \
    -pix_fmt yuv420p -fps_mode cfr -r 30 -avioflags direct -f rawvideo pipe:1 > frames
  [ "$(bytes_of frames)" = $((32 * 48 * 3 / 2 * 15)) ] \
    || fail "decoded $(bytes_of frames) bytes of $clip from its middle, not 15 small frames"
done

sound() {
  "$ffmpeg" "${quiet[@]}" "${local_only[@]}" -i aac.m4a "$@" \
    -vn -ac 2 -ar 48000 -f f32le pipe:1 > samples
  bytes_of samples
}
near() {
  [ "$1" -ge $(($2 - 3840)) ] && [ "$1" -le $(($2 + 3840)) ]
}
whole="$(sound)"
near "$whole" 384000 || fail "decoded $whole bytes of sound, not one second"
half="$(sound -ss 0.500000)"
near "$half" 192000 || fail "decoded $half bytes of sound from its middle, not half a second"

for clip in "${clips[@]}"; do
  "$ffmpeg" "${quiet[@]}" -y -i "$clip.mp4" -i aac.m4a \
    -map 0:v:0 -map 1:a:0 -c copy -movflags +faststart -f mp4 joined.part
  "$ffmpeg" "${quiet[@]}" "${local_only[@]}" -i joined.part -an \
    -pix_fmt yuv420p -fps_mode cfr -r 30 -avioflags direct -f rawvideo pipe:1 > frames
  [ "$(bytes_of frames)" = $((64 * 96 * 3 / 2 * 30)) ] \
    || fail "joined $clip into a file that does not play whole"
  "$ffmpeg" "${quiet[@]}" "${local_only[@]}" -i joined.part \
    -vn -ac 2 -ar 48000 -f f32le pipe:1 > samples
  near "$(bytes_of samples)" 384000 || fail "joined $clip into a file without its sound"
done

echo "ffmpeg $FFMPEG_VERSION for $target: LGPL v2.1, $decoders, ${hwaccels:-software only}, every command line runs"
