# Icons

One drawing: a white italic "s." (IBM Plex Mono Bold Italic, the real
outlines) and a white period, on a `#be185d` squircle. The wordmark on the
website is unchanged. `apps/desktop/assets/app/generate.py` writes every
file below from `snob.svg` and `monogram.svg`. Run it again, with Pillow
and fontTools, when the mark changes. `pnpm brand` runs it and then redraws
`web/public/og.png`, which is the wordmark and does not embed this tile.

The squircle is the silhouette of the approved 1024 pixel base, kept as a
short path. The glyph placement is the one that lands on that base.

## What each system does

**macOS.** Icon Composer (macOS 26 and later, and the same document for iOS)
is a folder, `apps/desktop/assets/app/macos/snob.icon`: `icon.json` plus the
monogram SVG. The system masks it, tints it, and draws the Liquid Glass
(light, dark, tinted, clear). The background fill is the brand magenta, and
a deeper rose in the dark appearance; tinted and clear are left to the
system, which does not take a bespoke clear treatment.
`actool` compiles that document to `Assets.car`, and `CFBundleIconName` names
the asset (`snob`). This tree has no Xcode, so the `.icon` is not compiled
here and its glass rendering was not checked on a Mac.

Older macOS reads `CFBundleIconFile` (`snob.icns`, PNG frames from 16 to
1024, including the `@2x` types). Ship both: `Assets.car` with
`CFBundleIconName` for macOS 26+, and `snob.icns` with `CFBundleIconFile` for
the rest. Snob.app (docs/release.md, "The macOS bundle") ships
`snob.icns` with `CFBundleIconFile`; `Assets.car` and `CFBundleIconName`
wait for a Mac with Xcode to compile `snob.icon`. The menu
bar icon stays a template image (`assets/tray/template-64.png`), black on
clear, so the bar tints it.

**Windows.** `snob.ico` holds 16, 20, 24, 32, 40, 48, 64 and 256.
`build.rs` embeds it as resource 1, which GPUI loads for the window class
(taskbar, Alt-Tab, the title bar). The tray asks that resource for
`SM_CXSMICON`. The desktop edition is a zip of the executable, or the
same installed by an Inno Setup installer whose own icon is `snob.ico` and
whose Start menu entry shows the executable's; not an MSIX, so there is no
manifest and no unplated `targetsize` asset for Start to pick up. The magenta tile reads on a light or a dark taskbar without one.
Those assets matter only if the app is later packaged as MSIX: then
`Square44x44Logo.targetsize-*_altform-unplated.png` and the `lightunplated`
twin are what keep the taskbar from plating the icon.

**Linux.** hicolor PNGs (16, 24, 32, 48, 64, 128, 256, 512), a scalable SVG,
and `dev.dennisgr7.snob-symbolic.svg` (black, so GNOME and KDE can recolor
it). The desktop entry is `dev.dennisgr7.snob.desktop`, `Icon=` that name,
`StartupWMClass` the same. The window's app id is already `dev.dennisgr7.snob`
(`ui::window::APP_ID`): Wayland matches it to that entry, and X11 sets
`WM_CLASS` to it. The Linux archive carries `share/` so a package or a person
can copy it into `/usr/share` or `~/.local/share` (`packaging/package.sh`).
The app does not write those files itself. The tray picture stays
`assets/tray/color-64.png`, the same file the tray has always loaded.

The Material You layers (`assets/app/android/`: a full-bleed background, and
the mark inside the 66/108 safe zone, with the same pixels as the monochrome
layer) are generated with the rest. Nothing in this repository packages an
Android app, so nothing installs them.

## Where the files go

| File | Used by |
|---|---|
| `apps/desktop/assets/app/snob.svg`, `monogram.svg` | the masters |
| `snob.ico`, `snob.rc` | the Windows executable, resource 1; the installer (`packaging/windows/snob.iss`) |
| `snob.icns` | Snob.app, `Contents/Resources/` (`packaging/package.sh desktop-bundle`) |
| `macos/snob.icon/` | not compiled yet (no `Assets.car`) |
| `linux/share/` | the Linux archive (`packaging/package.sh`) |
| `android/` | the adaptive layers, not installed |
| `assets/tray/color-64.png`, `color-32.png` | the tray on Linux (the code uses 64) |
| `assets/tray/template-64.png`, `template-32.png` | the macOS menu bar (the code uses 64) |
| `web/public/favicon.svg`, `favicon.ico`, `favicon-32.png`, `apple-touch-icon.png` | the site. There is no web app manifest |
| `crates/snob-mcp/src/icon-32.png` | the MCP server's icon |

`web/public/og.png` is still the wordmark.

## Docs

- [Creating your app icon using Icon Composer](https://developer.apple.com/documentation/xcode/creating-your-app-icon-using-icon-composer)
- [App icons](https://developer.apple.com/design/human-interface-guidelines/app-icons) (Human Interface Guidelines)
- [`CFBundleIconName`](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleiconname)
- [`CFBundleIconFile`](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleiconfile)
- [Construct your Windows app's icon](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction)
- [Icon Theme Specification](https://specifications.freedesktop.org/icon-theme-spec/latest/)
- [Desktop Entry Specification](https://specifications.freedesktop.org/desktop-entry-spec/latest/)
- [Integrating with GNOME](https://developer.gnome.org/documentation/guidelines/maintainer/integrating.html)
- [xdg-shell `set_app_id`](https://wayland.app/protocols/xdg-shell#xdg_toplevel:request:set_app_id)
- [`_NET_WM_ICON`](https://specifications.freedesktop.org/wm-spec/1.4/ar01s05.html#id-1.6.13)

Not checked on a real machine: Liquid Glass rendering of `snob.icon` (no
`ictool` or `actool` here), Snob.app's icon in the Dock and the Finder (the
bundle is built and signed in CI, never opened on a Mac), an
MSIX taskbar, and a Wayland compositor resolving the desktop entry after
`share/` is copied into place.
