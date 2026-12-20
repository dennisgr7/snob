#!/usr/bin/env bash

set -euo pipefail

usage="usage: package.sh cli|desktop|desktop-installer|desktop-bundle VERSION TARGET SNOB [APP FFMPEG], or cli-symbols|desktop-symbols VERSION TARGET FILE..., or symbols VERSION ARCHIVE..."
edition="${1:?$usage}"
version="${2:?$usage}"
root="$(cd "$(dirname "$0")/.." && pwd)"
epoch="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct)}"

if [ "$edition" = symbols ]; then
  shift 2
  if [ "$#" = 0 ]; then
    echo "$usage" >&2
    exit 2
  fi
  name="snob-v$version-symbols"
  rm -rf "staging/$name"
  mkdir -p "staging/$name"
  cp "$@" "staging/$name/"
  find "staging/$name" -type d -exec chmod 755 {} +
  find "staging/$name" -type f -exec chmod 644 {} +
  tar="$(command -v gtar || command -v tar)"
  "$tar" --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner \
    -C staging -cf "$name.tar" "$name"
  rm -rf "staging/$name"
  rmdir staging 2>/dev/null || true
  echo "$name.tar"
  exit 0
fi

target="${3:?$usage}"
snob="${4:?$usage}"

case "$target" in
  *windows*) exe=.exe ;;
  *) exe= ;;
esac

case "$edition" in
  cli)
    name="snob-v$version-$target"
    ;;
  desktop | desktop-installer | desktop-bundle)
    app="${5:?the desktop edition needs the app too: $usage}"
    ffmpeg="${6:?the desktop edition needs ffmpeg too: $usage}"
    name="snob-desktop-v$version-$target"
    if [ "$edition" = desktop-installer ]; then
      case "$target" in
        x86_64-pc-windows-msvc) arch=x64os ;;
        aarch64-pc-windows-msvc) arch=arm64 ;;
        *)
          echo "the installer is for Windows; $target has none" >&2
          exit 2
          ;;
      esac
    fi
    if [ "$edition" = desktop-bundle ] && [ "$target" = "${target%-apple-darwin}" ]; then
      echo "the bundle is for macOS; $target has none" >&2
      exit 2
    fi
    ;;
  cli-symbols)
    name="snob-v$version-$target.symbols"
    ;;
  desktop-symbols)
    name="snob-desktop-v$version-$target.symbols"
    ;;
  *)
    echo "$usage" >&2
    exit 2
    ;;
esac

utc() { date -u -d "@$1" "$2" 2>/dev/null || date -u -r "$1" "$2"; }

rm -rf "staging/$name"
mkdir -p "staging/$name"
case "$edition" in
  *-symbols)
    shift 3
    for symbols in "$@"; do
      cp -RL "$symbols" "staging/$name/"
    done
    ;;
  desktop-bundle)
    contents="staging/$name/Snob.app/Contents"
    mkdir -p "$contents/MacOS" "$contents/Resources"
    sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$contents/Info.plist"
    cp "$app" "$contents/MacOS/snob-desktop"
    cp "$snob" "$contents/MacOS/snob"
    cp "$ffmpeg" "$contents/MacOS/ffmpeg"
    cp "$root/apps/desktop/assets/app/snob.icns" "$root/README.md" "$root/LICENSE" \
      "$root/packaging/ffmpeg/COPYING.LGPLv2.1" "$root/packaging/ffmpeg/FFMPEG-SOURCE.txt" \
      "$contents/Resources/"
    ;;
  *)
    cp "$root/README.md" "$root/LICENSE" "staging/$name/"
    cp "$snob" "staging/$name/snob$exe"
    ;;
esac
if [ "$edition" = desktop ] || [ "$edition" = desktop-installer ]; then
  cp "$app" "staging/$name/snob-desktop$exe"
  cp "$ffmpeg" "staging/$name/ffmpeg$exe"
  cp "$root/packaging/ffmpeg/COPYING.LGPLv2.1" \
    "$root/packaging/ffmpeg/FFMPEG-SOURCE.txt" \
    "staging/$name/"
  if [ -z "$exe" ]; then
    cp -a "$root/apps/desktop/assets/app/linux/share" "staging/$name/share"
  fi
fi

if [ "$edition" = desktop-installer ]; then
  win() { cygpath -wa "$1"; }
  MSYS2_ARG_CONV_EXCL='*' "${ISCC:-iscc}" -Q \
    "-DVersion=$version" \
    "-DSource=$(win "staging/$name")" \
    "-DOutput=$(win "$PWD")" \
    "-DName=$name-setup" \
    "-DArch=$arch" \
    "-DIcon=$(win "$root/apps/desktop/assets/app/snob.ico")" \
    "-DDate=$(utc "$epoch" +%Y-%m-%d)" \
    "-DTime=$(utc "$epoch" +%H:%M:%S)" \
    "$(win "$root/packaging/windows/snob.iss")"
  echo "$name-setup.exe"
elif [ "$edition" = desktop-bundle ]; then
  bundle="staging/$name/Snob.app"
  find "$bundle" -type d -exec chmod 755 {} +
  find "$bundle" -type f -exec chmod 644 {} +
  chmod 755 "$bundle/Contents/MacOS/"*
  xattr -cr "$bundle"
  codesign --force --sign - --identifier dev.dennisgr7.snob.cli "$bundle/Contents/MacOS/snob"
  codesign --force --sign - --identifier dev.dennisgr7.snob.ffmpeg "$bundle/Contents/MacOS/ffmpeg"
  codesign --force --sign - "$bundle"
  codesign --verify --strict --deep --verbose=2 "$bundle"
  even=$((epoch - epoch % 2))
  TZ=UTC find "$bundle" -exec touch -h -t "$(utc "$even" +%Y%m%d%H%M.%S)" {} +
  rm -f "$name.zip" "$name.dmg"
  (cd "staging/$name" && find Snob.app | LC_ALL=C sort | TZ=UTC zip -X -q -@ "../../$name.zip")
  ln -s /Applications "staging/$name/Applications"
  for attempt in 1 2 3; do
    if hdiutil create -quiet -volname snob -srcfolder "staging/$name" -fs HFS+ \
      -format UDZO "$name.dmg"; then
      break
    fi
    if [ "$attempt" = 3 ]; then exit 1; fi
    sleep 10
  done
  echo "$name.zip"
  echo "$name.dmg"
elif [ -n "$exe" ]; then
  even=$((epoch - epoch % 2))
  rm -f "$name.zip"
  (cd staging && powershell -NoProfile -Command \
    "\$stamp = [DateTimeOffset]::FromUnixTimeSeconds($even).UtcDateTime; \
     Get-ChildItem -Recurse '$name' | ForEach-Object { \$_.LastWriteTimeUtc = \$stamp }; \
     Compress-Archive -Path '$name' -DestinationPath '../$name.zip'")
  echo "$name.zip"
else
  find "staging/$name" -type d -exec chmod 755 {} +
  find "staging/$name" -type f -exec chmod 644 {} +
  if [ -e "staging/$name/snob" ]; then
    chmod 755 "staging/$name/snob"
  fi
  if [ "$edition" = desktop ]; then
    chmod 755 "staging/$name/snob-desktop" "staging/$name/ffmpeg"
  fi
  tar="$(command -v gtar || command -v tar)"
  "$tar" --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner \
    -C staging -cf - "$name" | gzip -n > "$name.tar.gz"
  echo "$name.tar.gz"
fi

rm -rf "staging/$name"
rmdir staging 2>/dev/null || true
