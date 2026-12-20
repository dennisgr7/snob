# Icons

## What each system does

**macOS.** macOS 26 and later masks, tints and draws the Liquid Glass of
`apps/desktop/assets/app/macos/snob.icon` itself; tinted and clear are left to the
system, which does not take a bespoke clear treatment. The `.icon` is not compiled to
`Assets.car` (no build step runs Xcode's `actool`), so Snob.app ships `snob.icns` with
`CFBundleIconFile` alone; `Assets.car` and `CFBundleIconName` wait for a Mac with Xcode.

**Windows.** The executable carries the icon (`build.rs`), so the archive has no icon
file of its own. There is no MSIX, so no unplated `targetsize` asset: the magenta tile
reads on a light or a dark taskbar without one. If the app is ever packaged as MSIX,
`Square44x44Logo.targetsize-*_altform-unplated.png` and the `lightunplated` twin are what
keep the taskbar from plating the icon.

**Linux.** The desktop entry `dev.dennisgr7.snob.desktop` is named like the window's app
id (`ui::window::APP_ID`), with `Icon=` and `StartupWMClass` the same: Wayland matches the
app id to that entry, and X11 sets `WM_CLASS` to it. The app does not install `share/`
itself; `install.sh` copies it from the archive, and an update copies the new one over the
entry that starts that install's app (`platform::update::integrate`).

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

Not checked on a real machine: Liquid Glass rendering of `snob.icon` (no step of the build or
of CI runs `ictool` or `actool`), Snob.app's icon in the Dock and the Finder (the bundle is built and signed
in CI, never opened on a Mac), an MSIX taskbar, and a Wayland compositor resolving the
desktop entry after `share/` is copied into place.
