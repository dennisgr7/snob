# The app's icon

The website's mark, "s." (see `web/DESIGN.md`, "Identity"): an "s" in IBM
Plex Mono Bold Italic (`../fonts`, SIL Open Font License 1.1) and a round dot,
`#f4f5f7` and `#f472b6`, on the `#0b0d10` tile the favicon uses. Nothing here
is new artwork and nothing is taken from another project.

`generate.py` draws every size on its own, so the 16 pixel icon is laid out for
16 pixels (a larger mark, no outline) and not scaled down from the large one;
from 32 up the tile gets a thin outline, which keeps its edge on a dark
taskbar. It writes `snob.ico` (PNG frames of 16, 20, 24, 32, 40, 48, 64 and
256 pixels) and `../tray/color-64.png`, the Linux tray's picture. `snob.rc`
names the icon for `../../build.rs`, which embeds it in the Windows executable.

| File | SHA-256 |
|---|---|
| `snob.ico` | `ff1a60c77eddf7e722b6c362695324e07be3ded9bb388e83c15373040ff503ae` |
| `snob.rc` | `3ff6f6f1d6c2f2e53430073867fd0fe067fef3736b21d9cedc345706f64d5127` |
| `generate.py` | `cb0af0b40dfd16abe88db31b6c06daf6aa74bb554600063eaa763445f7d5297b` |
| `../tray/color-64.png` | `46d605e045f3cfce32f1db1f15d76022953279e6bbb7711bf884b62f0fb3b199` |
