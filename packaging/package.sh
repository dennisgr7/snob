#!/usr/bin/env bash
#
# Packs one edition of a release for one target, from binaries already built.
#
#     packaging/package.sh cli     VERSION TARGET path/to/snob
#     packaging/package.sh desktop VERSION TARGET path/to/snob path/to/snob-desktop path/to/ffmpeg
#     packaging/package.sh desktop-installer VERSION TARGET path/to/snob path/to/snob-desktop path/to/ffmpeg
#     packaging/package.sh desktop-bundle VERSION TARGET path/to/snob path/to/snob-desktop path/to/ffmpeg
#     packaging/package.sh cli-symbols     VERSION TARGET path/to/symbols...
#     packaging/package.sh desktop-symbols VERSION TARGET path/to/symbols...
#
# **This is the one definition of what an edition's archive holds**; the
# release workflow runs it and nothing else writes an archive.
#
#   cli      snob-v<version>-<target>           snob
#   desktop  snob-desktop-v<version>-<target>   snob-desktop, snob and ffmpeg
#
# both with README.md and LICENSE, and the desktop edition with ffmpeg's
# COPYING.LGPLv2.1 and FFMPEG-SOURCE.txt, under one directory named as the
# archive. On Linux the desktop edition also carries share/: the hicolor
# icons and dev.dennisgr7.snob.desktop (docs/icons.md). Windows carries the
# icon in the executable; macOS has the bundle below instead. The debug
# symbols of each edition's own program are an archive
# of their own beside it, `<edition's name>.symbols`, holding the files
# handed in under their names (docs/release.md, "Debug symbols"); nothing
# installs or updates from them, and no install or update reads that name.
# The command line's archive keeps the name every released snob updates from
# and Homebrew, Scoop and WinGet install from. The desktop edition's `snob`
# is the very file the command line's archive holds, handed over, never
# built a second time; on Linux that is the static one, in an archive named
# for the app's glibc target.
#
# The archive is written to the directory this is run from, as a .zip for a
# Windows target and a .tar.gz otherwise: a .tar.gz keeps the executable bit
# a .zip would lose on Unix, and Windows opens a .zip with nothing installed.
#
# `desktop-installer` stages what the desktop archive holds, the same way,
# and compiles it into `snob-desktop-v<version>-<target>-setup.exe` with
# Inno Setup (`packaging/windows/snob.iss`, the compiler named by $ISCC)
# instead of archiving it: Windows targets only.
#
# `desktop-bundle` is macOS's desktop edition: Snob.app, with the three
# programs in Contents/MacOS (the app finds the others beside itself), the
# icon and the license texts in Contents/Resources, and
# packaging/macos/Info.plist, signed ad hoc, inside out. It is written as
# `snob-desktop-v<version>-<target>.zip`, Snob.app at its top, and as a
# `.dmg` holding Snob.app and a link to /Applications. The .zip gives the
# same bytes twice; a .dmg does not (hdiutil writes its own identifiers and
# times), and holds the same signed bundle.
#
# Two runs on one commit give the same bytes. Both formats embed a
# modification time, so both are given one: SOURCE_DATE_EPOCH, else the
# committer date of the commit checked out.

set -euo pipefail

usage="usage: package.sh cli|desktop|desktop-installer|desktop-bundle VERSION TARGET SNOB [APP FFMPEG], or cli-symbols|desktop-symbols VERSION TARGET FILE..."
edition="${1:?$usage}"
version="${2:?$usage}"
target="${3:?$usage}"
snob="${4:?$usage}"
root="$(cd "$(dirname "$0")/.." && pwd)"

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

epoch="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct)}"
# A time in UTC, in `date`'s FORMAT, from GNU's date or BSD's.
utc() { date -u -d "@$1" "$2" 2>/dev/null || date -u -r "$1" "$2"; }

rm -rf "staging/$name"
mkdir -p "staging/$name"
case "$edition" in
  *-symbols)
    # Under their own names: a reader of symbols looks for the name the
    # build gave them (a `.pdb` is found by the name the executable holds).
    shift 3
    for symbols in "$@"; do
      cp -R "$symbols" "staging/$name/"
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
    # Under the names an install looks for, whatever the files handed in
    # are called.
    cp "$snob" "staging/$name/snob$exe"
    ;;
esac
if [ "$edition" = desktop ] || [ "$edition" = desktop-installer ]; then
  cp "$app" "staging/$name/snob-desktop$exe"
  cp "$ffmpeg" "staging/$name/ffmpeg$exe"
  cp "$root/packaging/ffmpeg/COPYING.LGPLv2.1" \
    "$root/packaging/ffmpeg/FFMPEG-SOURCE.txt" \
    "staging/$name/"
  # Linux only: the hicolor icons and the desktop entry, beside the
  # binary. Windows carries the icon inside the executable (docs/icons.md).
  if [ -z "$exe" ]; then
    cp -a "$root/apps/desktop/assets/app/linux/share" "staging/$name/share"
  fi
fi

if [ "$edition" = desktop-installer ]; then
  # Every path in Windows' own form, and none rewritten by MSYS on the way:
  # Inno Setup is a Windows program.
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
  # The helpers first: the bundle's signature seals them with every
  # resource, and is checked whole.
  codesign --force --sign - --identifier dev.dennisgr7.snob.cli "$bundle/Contents/MacOS/snob"
  codesign --force --sign - --identifier dev.dennisgr7.snob.ffmpeg "$bundle/Contents/MacOS/ffmpeg"
  codesign --force --sign - "$bundle"
  codesign --verify --strict --deep --verbose=2 "$bundle"
  # After signing, which writes files of its own. A zip's DOS time has
  # two-second resolution and no zone, so an even second, in UTC.
  even=$((epoch - epoch % 2))
  TZ=UTC find "$bundle" -exec touch -h -t "$(utc "$even" +%Y%m%d%H%M.%S)" {} +
  rm -f "$name.zip" "$name.dmg"
  (cd "staging/$name" && find Snob.app | LC_ALL=C sort | TZ=UTC zip -X -q -@ "../../$name.zip")
  ln -s /Applications "staging/$name/Applications"
  # hdiutil fails now and then on a busy runner ("Resource busy").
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
  # Compress-Archive rather than 7z: it ships with PowerShell, and the
  # Windows on ARM image cannot be assumed to carry 7-Zip.
  #
  # It stores each entry's LastWriteTime, and there is no flag for that, so
  # the times are set on the files first. A zip's DOS timestamp has
  # two-second resolution, so the value is rounded down to an even second
  # here rather than left for the format to round unpredictably.
  even=$((epoch - epoch % 2))
  rm -f "$name.zip"
  (cd staging && powershell -NoProfile -Command \
    "\$stamp = [DateTimeOffset]::FromUnixTimeSeconds($even).UtcDateTime; \
     Get-ChildItem -Recurse '$name' | ForEach-Object { \$_.LastWriteTimeUtc = \$stamp }; \
     Compress-Archive -Path '$name' -DestinationPath '../$name.zip'")
  echo "$name.zip"
else
  # The modes are part of the bytes: said here rather than left to whatever
  # the files arrived with (a binary handed from one job to another loses
  # its executable bit).
  find "staging/$name" -type d -exec chmod 755 {} +
  find "staging/$name" -type f -exec chmod 644 {} +
  if [ -e "staging/$name/snob" ]; then
    chmod 755 "staging/$name/snob"
  fi
  if [ "$edition" = desktop ]; then
    chmod 755 "staging/$name/snob-desktop" "staging/$name/ffmpeg"
  fi
  # --sort=name so the order does not depend on the filesystem, --mtime so
  # it does not depend on when this ran, and --owner/--group so it does not
  # depend on who the runner is. gzip -n because gzip writes its own
  # timestamp into the header as well, which is the one everybody forgets.
  #
  # Those flags are GNU tar's, and macOS ships BSD tar as `tar`, which
  # refuses --sort=name outright. The runner image carries GNU tar as
  # `gtar`, so that name is preferred wherever it exists. The fallback to
  # plain `tar` is for Linux, where it is GNU; a macOS host without gtar
  # still fails loudly on the first flag rather than quietly building an
  # archive whose bytes depend on the filesystem.
  tar="$(command -v gtar || command -v tar)"
  "$tar" --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner \
    -C staging -cf - "$name" | gzip -n > "$name.tar.gz"
  echo "$name.tar.gz"
fi

rm -rf "staging/$name"
rmdir staging 2>/dev/null || true
