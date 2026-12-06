# The app's icon

A white "s." on a `#be185d` squircle. The "s" and the period are the
outlines of IBM Plex Mono Bold Italic (`../fonts`, SIL Open Font License
1.1). Nothing here is taken from another project. The wordmark on the
website is a separate drawing and is left as it is.

`generate.py` (Pillow and fontTools) writes every size from those outlines
and from the squircle path in the script, which is the approved 1024 pixel
silhouette. docs/icons.md says what each operating system does with the
files, and which of them this tree cannot render.

| File | What it is |
|---|---|
| `snob.svg`, `monogram.svg` | the masters |
| `snob.ico`, `snob.rc` | the Windows executable, resource 1 (`../../build.rs`) |
| `snob.icns` | the macOS fallback |
| `macos/snob.icon/` | the Icon Composer document (macOS 26+) |
| `linux/share/` | hicolor, the symbolic icon, and the desktop entry |
| `android/` | Material You layers, not installed by anything here |
| `../tray/` | the tray: color on Linux, a template on macOS |
