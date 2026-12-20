# Credits

snob carries or follows the work of the projects below, and thanks them. Where
something of theirs is kept in this repository, the folder that holds it says
what it is, where it came from and under which license; this page only points
there. Of the Rust crates snob is built from, only those a person meets in the
desktop app are named here; `Cargo.lock` names them all.

- **[GPUI](https://www.gpui.rs/)** by Zed Industries: what draws the desktop
  app, under the Apache License 2.0, through
  **[GPUI Kit](https://github.com/longbridge/gpui-kit)** by Longbridge, whose
  components the app's controls are built on, under the Apache License 2.0.
- **[SQLite](https://www.sqlite.org/)**: the database inside snob, which keeps
  the lists and their history, in the public domain.
- **[lobe-icons](https://github.com/lobehub/lobe-icons)** by LobeHub: the marks
  of the apps the desktop app connects snob to, under the MIT License
  ([`apps/desktop/assets/icons/README.md`](apps/desktop/assets/icons/README.md)).
- **[Inter](https://github.com/rsms/inter)** by the Inter Project Authors: the
  desktop app's text, under the SIL Open Font License 1.1
  ([`apps/desktop/assets/fonts/README.md`](apps/desktop/assets/fonts/README.md)).
- **[IBM Plex](https://github.com/IBM/plex)** by IBM: IBM Plex Mono for the
  desktop app's brand and code and for the outlines of its icon, and IBM Plex
  Sans and Mono on the website, under the SIL Open Font License 1.1
  ([`apps/desktop/assets/fonts/README.md`](apps/desktop/assets/fonts/README.md),
  [`apps/desktop/assets/app/README.md`](apps/desktop/assets/app/README.md)).
- **[FFmpeg](https://ffmpeg.org/)**, with
  **[dav1d](https://code.videolan.org/videolan/dav1d)** by VideoLAN: the
  `ffmpeg` the desktop edition ships, built unmodified, under the GNU LGPL 2.1
  and the BSD 2-Clause License
  ([`packaging/ffmpeg/FFMPEG-SOURCE.txt`](packaging/ffmpeg/FFMPEG-SOURCE.txt),
  [`packaging/ffmpeg/COPYING.LGPLv2.1`](packaging/ffmpeg/COPYING.LGPLv2.1)).
- **[Chromium](https://www.chromium.org/)**: the brand list snob sends as
  `sec-ch-ua` when it speaks without a browser is built the way Chromium's
  `GetGreasedUserAgentBrandVersion` builds it
  ([`crates/snob-ig/src/client_hints.rs`](crates/snob-ig/src/client_hints.rs)).
