//! What the app remembers between runs that is the app's alone: where its
//! window was, the method chosen before a restart for an update, the theme
//! and language chosen in its settings, which accounts were shown the
//! automations' introduction (`state::automations::Introduced`), whether a
//! scan's filters were open (`state::filters`), and whether the Reels
//! section is muted (`state::reels`).
//! `desktop.json` in the data directory. **Nothing of an account's own is
//! kept here**, only what the app showed it: sessions, lists and budgets are
//! the engine's, in its own files.

use std::io::Read as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use snob_core::Epoch;
use snob_core::telemetry::Depth;
use snob_engine::local::fs_security;
use snob_engine::local::paths::AppPaths;

use super::flow::Method;

/// How long a method chosen before a restart is still gone back to: past
/// it, the restart was not the update's, and the app starts as usual.
pub const RESUME_WITHIN_SECS: i64 = 10 * 60;

/// The most of the file that is read.
const MAX_BYTES: u64 = 64 * 1024;

/// Where the window was, in logical pixels of its display.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

/// The smallest window the app is used in.
pub const MIN_WIDTH: f32 = 800.0;
pub const MIN_HEIGHT: f32 = 600.0;

/// The window the app opens with the first time.
pub const FIRST_WIDTH: f32 = 1100.0;
pub const FIRST_HEIGHT: f32 = 760.0;

impl Placement {
    /// This placement clamped into a display of `screens`, each
    /// `(x, y, width, height)` of visible work area: no smaller than the least
    /// the app is used in, and with enough of its top band on one display to
    /// be dragged back. A display unplugged since must not leave the window
    /// out of reach, and a resolution shrink or taskbar change clamps the size
    /// and origin cleanly into that display's visible area.
    pub fn usable_on(self, screens: &[(f32, f32, f32, f32)]) -> Option<Self> {
        let sane = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite());
        if !sane || self.width < MIN_WIDTH || self.height < MIN_HEIGHT {
            return None;
        }
        // The band's middle third, 20 px down.
        let (grab_x, grab_y) = (self.x + self.width / 2.0, self.y + 20.0);
        let (center_x, center_y) = (self.x + self.width / 2.0, self.y + self.height / 2.0);
        let screen = screens.iter().copied().find(|&(sx, sy, sw, sh)| {
            if !sw.is_finite() || !sh.is_finite() || sw <= 0.0 || sh <= 0.0 {
                return false;
            }
            let band_fits = (grab_x - self.width / 6.0) >= sx
                && (grab_x + self.width / 6.0) <= sx + sw
                && grab_y >= sy
                && grab_y <= sy + sh;
            let maximized_on = self.maximized
                && center_x >= sx
                && center_x <= sx + sw
                && center_y >= sy
                && center_y <= sy + sh;
            band_fits || maximized_on
        })?;
        Some(self.clamped_to(screen))
    }

    /// Wayland compositors own global window coordinates and do not report
    /// reliable `(x, y)` origins: preserve size and maximized state, clamped
    /// and centered inside the first available display's visible area.
    pub fn usable_on_wayland(self, screens: &[(f32, f32, f32, f32)]) -> Option<Self> {
        if !self.width.is_finite()
            || !self.height.is_finite()
            || self.width < MIN_WIDTH
            || self.height < MIN_HEIGHT
        {
            return None;
        }
        let (sx, sy, sw, sh) = screens
            .iter()
            .copied()
            .find(|&(_, _, sw, sh)| sw.is_finite() && sh.is_finite() && sw > 0.0 && sh > 0.0)?;
        let width = self.width.min(sw).max(MIN_WIDTH.min(sw));
        let height = self.height.min(sh).max(MIN_HEIGHT.min(sh));
        let x = sx + ((sw - width) / 2.0).max(0.0);
        let y = sy + ((sh - height) / 2.0).max(0.0);
        Some(Self {
            x,
            y,
            width,
            height,
            maximized: self.maximized,
        })
    }

    fn clamped_to(self, (sx, sy, sw, sh): (f32, f32, f32, f32)) -> Self {
        let width = self.width.min(sw).max(MIN_WIDTH.min(sw));
        let height = self.height.min(sh).max(MIN_HEIGHT.min(sh));
        let max_x = (sx + sw - width).max(sx);
        let max_y = (sy + sh - height).max(sy);
        Self {
            x: self.x.clamp(sx, max_x),
            y: self.y.clamp(sy, max_y),
            width,
            height,
            maximized: self.maximized,
        }
    }
}

/// If an open window's size `(width, height)` overflows its display's visible
/// work area `(vis_w, vis_h)`, returns the clamped size; otherwise `None`.
pub fn clamped_size_for_display(
    width: f32,
    height: f32,
    vis_w: f32,
    vis_h: f32,
) -> Option<(f32, f32)> {
    if ![width, height, vis_w, vis_h]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
    {
        return None;
    }
    let next_w = width.min(vis_w).max(MIN_WIDTH.min(vis_w));
    let next_h = height.min(vis_h).max(MIN_HEIGHT.min(vis_h));
    ((next_w - width).abs() > 0.5 || (next_h - height).abs() > 0.5).then_some((next_w, next_h))
}

/// The theme chosen: the system's, or one of the two whatever the system
/// says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

/// How the person chose the app to look, over what the system says. **The
/// contrast is always the system's**: it is asked for by somebody who needs
/// it, and a choice made here must not take it away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Appearance {
    pub theme: ThemeChoice,
    /// A language tag, or the system's language with none. One the app does
    /// not speak reads as none.
    pub language: Option<String>,
}

/// A method chosen, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    pub method: Method,
    pub at: Epoch,
}

fn default_true() -> bool {
    true
}

fn least_diagnostics() -> Depth {
    Depth::Stats
}

/// The file's contents. Every field may be absent: an older or a damaged
/// file reads as nothing remembered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub window: Option<Placement>,
    #[serde(default)]
    pub resume: Option<Resume>,
    /// The account whose session was found dead: asked to sign in again at
    /// the next start, without asking Instagram a second time.
    #[serde(default)]
    pub expired: Option<snob_core::Pk>,
    /// When each account's session was last found to work, by signing in,
    /// or by a day's check before it moved the session's own `validated_at`.
    #[serde(default)]
    pub checked: Vec<Checked>,
    /// The browser the last pasted session was said to come from: the one
    /// offered first the next time.
    #[serde(default)]
    pub browser: Option<String>,
    #[serde(default)]
    pub theme: ThemeChoice,
    /// The language chosen, as a tag: the system's when there is none.
    #[serde(default)]
    pub language: Option<String>,
    /// The accounts that went past the automations' introduction, which is
    /// shown once an account.
    #[serde(default)]
    pub introduced: Vec<snob_core::Pk>,
    /// Whether a scan's results were shown with their filters open. **Not
    /// which subfilter**, which is never remembered.
    #[serde(default)]
    pub filters_open: bool,
    /// Whether the Reels section starts muted: `true` until unmuted, and
    /// remembered across visits and restarts.
    #[serde(default = "default_true")]
    pub reels_muted: bool,
    /// Whether the story viewer goes on to the next story by itself: `true`
    /// until turned off, and remembered like the sound.
    #[serde(default = "default_true")]
    pub stories_advance: bool,
    /// Whether closing the window leaves the app running in the
    /// notification area, where the automations go on: `true` until turned
    /// off.
    #[serde(default = "default_true")]
    pub keeps_in_tray: bool,
    /// Whether starting with the system was offered after a first
    /// automation was saved: it is offered once.
    #[serde(default)]
    pub offered_start_with_system: bool,
    /// The automations whose runs the app shows no notification of, by
    /// their ids: every other one is told.
    #[serde(default)]
    pub quiet_automations: Vec<String>,
    /// How much the diagnostic data written to a file holds: the counts
    /// alone until the person chooses more.
    #[serde(default = "least_diagnostics")]
    pub diagnostics: Depth,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            window: None,
            resume: None,
            expired: None,
            checked: Vec::new(),
            browser: None,
            theme: ThemeChoice::default(),
            language: None,
            introduced: Vec::new(),
            filters_open: false,
            reels_muted: true,
            stories_advance: true,
            keeps_in_tray: true,
            offered_start_with_system: false,
            quiet_automations: Vec::new(),
            diagnostics: least_diagnostics(),
        }
    }
}

/// An account's session, found to work at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub pk: snob_core::Pk,
    pub at: Epoch,
}

/// How long a session found to work is taken to: Instagram is asked about
/// it once a day at most.
pub const CHECKED_FOR_SECS: i64 = 24 * 60 * 60;

/// Whether a session found to work `at` is still taken to at `now`. A moment
/// ahead of `now` is a clock that was moved: not taken.
pub fn checked_within_a_day(at: Option<Epoch>, now: Epoch) -> bool {
    at.is_some_and(|at| (0..CHECKED_FOR_SECS).contains(&(now.get() - at.get())))
}

fn file(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("desktop.json")
}

impl Prefs {
    /// What was remembered: nothing when there is no file or it does not
    /// read.
    pub fn load(paths: &AppPaths) -> Self {
        let mut text = String::new();
        let read = std::fs::File::open(file(paths))
            .and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text));
        match read {
            Ok(_) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Remembers this. A failure is logged and otherwise ignored: nothing
    /// here is worth stopping for.
    pub fn save(&self, paths: &AppPaths) {
        let saved = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|contents| {
                let file = file(paths);
                let temporary = file.with_file_name(".desktop.json.tmp");
                fs_security::replace_private_alone(&file, &temporary, &contents).map_err(|(_, e)| e)
            });
        if let Err(e) = saved {
            tracing::warn!(error = %e, "what the app remembers could not be saved");
        }
    }

    /// Reads what is remembered, applies `change` and saves the result,
    /// **one change at a time**: the app's changes run on the runtime's two
    /// threads, and two read at once would each save without the other's.
    pub fn change(paths: &AppPaths, change: impl FnOnce(&mut Self)) {
        static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _alone = snob_engine::platform::system::sync::lock(&CHANGING);
        let mut prefs = Self::load(paths);
        let before = prefs.clone();
        change(&mut prefs);
        if prefs != before {
            prefs.save(paths);
        }
    }

    /// Whether the session of `pk` was noted here as found to work less than
    /// a day before `now`. **Read for one release**: the day's check no
    /// longer notes it, and reads when the session itself was last taken
    /// (its `validated_at`, [`checked_within_a_day`]).
    pub fn checked_lately(&self, pk: snob_core::Pk, now: Epoch) -> bool {
        self.checked
            .iter()
            .any(|checked| checked.pk == pk && checked_within_a_day(Some(checked.at), now))
    }

    /// Notes that the session of `pk` worked at `now`.
    pub fn note_checked(&mut self, pk: snob_core::Pk, now: Epoch) {
        self.checked.retain(|checked| checked.pk != pk);
        self.checked.push(Checked { pk, at: now });
    }

    /// The theme and language chosen.
    pub fn appearance(&self) -> Appearance {
        Appearance {
            theme: self.theme,
            language: self.language.clone(),
        }
    }

    /// The method to go straight back to at `now`, when one was chosen
    /// shortly before.
    pub fn resumed(&self, now: Epoch) -> Option<Method> {
        self.resume
            .filter(|resume| (0..=RESUME_WITHIN_SECS).contains(&(now.get() - resume.at.get())))
            .map(|resume| resume.method)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_SCREEN: [(f32, f32, f32, f32); 1] = [(0.0, 0.0, 1920.0, 1080.0)];

    fn placed(x: f32, y: f32, width: f32, height: f32) -> Placement {
        Placement {
            x,
            y,
            width,
            height,
            maximized: false,
        }
    }

    #[test]
    fn a_session_found_to_work_is_taken_to_for_a_day_and_no_longer() {
        let (me, other) = (snob_core::Pk::new(42), snob_core::Pk::new(9001));
        let mut prefs = Prefs::default();
        let at = |secs: i64| Epoch::new(1_800_000_000 + secs);
        assert!(!prefs.checked_lately(me, at(0)));

        prefs.note_checked(me, at(0));
        assert!(prefs.checked_lately(me, at(0)));
        assert!(prefs.checked_lately(me, at(CHECKED_FOR_SECS - 1)));
        assert!(!prefs.checked_lately(me, at(CHECKED_FOR_SECS)));
        assert!(!prefs.checked_lately(other, at(0)), "each account its own");
        assert!(!prefs.checked_lately(me, at(-60)), "a clock moved back");

        prefs.note_checked(me, at(CHECKED_FOR_SECS));
        assert_eq!(prefs.checked.len(), 1, "one moment an account");
    }

    #[test]
    fn what_is_remembered_is_read_back_and_a_damaged_file_is_nothing() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        assert_eq!(Prefs::load(&paths), Prefs::default());

        let prefs = Prefs {
            window: Some(placed(100.0, 80.0, 1100.0, 760.0)),
            resume: Some(Resume {
                method: Method::Paste,
                at: Epoch::new(1_790_000_000),
            }),
            expired: Some(42.into()),
            checked: vec![Checked {
                pk: 42.into(),
                at: Epoch::new(1_790_000_000),
            }],
            browser: Some("Edge".to_string()),
            theme: ThemeChoice::Dark,
            language: Some("es".to_string()),
            introduced: vec![42.into()],
            filters_open: true,
            reels_muted: false,
            stories_advance: false,
            keeps_in_tray: false,
            offered_start_with_system: true,
            quiet_automations: vec!["abcd1234".to_string()],
            diagnostics: Depth::Full,
        };
        prefs.save(&paths);
        assert_eq!(Prefs::load(&paths), prefs);

        Prefs::change(&paths, |prefs| prefs.expired = None);
        assert_eq!(Prefs::load(&paths).expired, None);
        assert_eq!(Prefs::load(&paths).window, prefs.window);
        assert!(!Prefs::load(&paths).reels_muted);

        std::fs::write(file(&paths), b"{ not json").unwrap();
        assert_eq!(Prefs::load(&paths), Prefs::default());
        assert!(Prefs::load(&paths).reels_muted);
        assert!(Prefs::load(&paths).keeps_in_tray, "on until turned off");
    }

    #[test]
    fn a_file_from_before_the_theme_was_chosen_reads_as_the_system_s() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        std::fs::write(
            file(&paths),
            br#"{"window":{"x":100,"y":80,"width":1100,"height":760},"browser":"Edge"}"#,
        )
        .unwrap();
        let prefs = Prefs::load(&paths);
        assert_eq!(prefs.browser.as_deref(), Some("Edge"), "the rest is kept");
        assert_eq!(prefs.appearance(), Appearance::default());
        assert!(prefs.introduced.is_empty(), "nobody was introduced yet");
        assert!(prefs.reels_muted, "reels start muted until unmuted");
        assert!(
            prefs.stories_advance,
            "stories go on by themselves until told not to"
        );

        Prefs::change(&paths, |prefs| prefs.theme = ThemeChoice::Light);
        let text = std::fs::read_to_string(file(&paths)).unwrap();
        assert!(text.contains(r#""theme": "light""#), "{text}");
        assert_eq!(Prefs::load(&paths).theme, ThemeChoice::Light);
    }

    #[test]
    fn a_method_is_gone_back_to_only_shortly_after_it_was_chosen() {
        let prefs = Prefs {
            resume: Some(Resume {
                method: Method::Browser,
                at: Epoch::new(1_000),
            }),
            ..Prefs::default()
        };
        assert_eq!(prefs.resumed(Epoch::new(1_030)), Some(Method::Browser));
        assert_eq!(
            prefs.resumed(Epoch::new(1_000 + RESUME_WITHIN_SECS)),
            Some(Method::Browser)
        );
        assert_eq!(prefs.resumed(Epoch::new(1_001 + RESUME_WITHIN_SECS)), None);
        // A clock set back is no reason to skip the start screen.
        assert_eq!(prefs.resumed(Epoch::new(900)), None);
        assert_eq!(Prefs::default().resumed(Epoch::new(1_030)), None);
    }

    #[test]
    fn a_window_is_put_back_only_where_it_can_be_reached() {
        let good = placed(100.0, 80.0, 1100.0, 760.0);
        assert_eq!(good.usable_on(&ONE_SCREEN), Some(good));

        // On a second display to the left, and after it was unplugged.
        let left = placed(-1700.0, 100.0, 1100.0, 760.0);
        let two = [(-1920.0, 0.0, 1920.0, 1080.0), ONE_SCREEN[0]];
        assert_eq!(left.usable_on(&two), Some(left));
        assert_eq!(left.usable_on(&ONE_SCREEN), None);

        // Its band above the top of the display, too small, or not numbers.
        assert_eq!(
            placed(100.0, -300.0, 1100.0, 760.0).usable_on(&ONE_SCREEN),
            None
        );
        assert_eq!(
            placed(100.0, 80.0, 400.0, 300.0).usable_on(&ONE_SCREEN),
            None
        );
        assert_eq!(
            placed(f32::NAN, 80.0, 1100.0, 760.0).usable_on(&ONE_SCREEN),
            None
        );
        assert_eq!(good.usable_on(&[]), None);
    }

    #[test]
    fn a_window_is_clamped_into_shrunk_or_inset_visible_bounds() {
        // Monitor shrunk and acquired a top panel + bottom taskbar.
        let work = [(0.0, 40.0, 1280.0, 680.0)];
        let oversized = placed(100.0, 80.0, 1400.0, 900.0);
        assert_eq!(
            oversized.usable_on(&work),
            Some(placed(0.0, 40.0, 1280.0, 680.0))
        );

        // Window bottom would sit under a taller taskbar: lifted into visible work area.
        let low = placed(100.0, 300.0, 1100.0, 760.0);
        assert_eq!(
            low.usable_on(&[(0.0, 0.0, 1920.0, 1000.0)]),
            Some(placed(100.0, 240.0, 1100.0, 760.0))
        );

        // Maximized window saved at (0, 0) stays maximized on a display with a top menu bar.
        let max = Placement {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
            maximized: true,
        };
        assert_eq!(
            max.usable_on(&[(0.0, 32.0, 1440.0, 820.0)]),
            Some(Placement {
                x: 0.0,
                y: 32.0,
                width: 1440.0,
                height: 820.0,
                maximized: true,
            })
        );
    }

    #[test]
    fn wayland_placement_ignores_saved_origin_and_clamps_size() {
        let off = Placement {
            x: -5000.0,
            y: -5000.0,
            width: 1600.0,
            height: 900.0,
            maximized: true,
        };
        assert_eq!(
            off.usable_on_wayland(&[(0.0, 32.0, 1280.0, 720.0)]),
            Some(Placement {
                x: 0.0,
                y: 32.0,
                width: 1280.0,
                height: 720.0,
                maximized: true,
            })
        );
        assert_eq!(
            placed(0.0, 0.0, 1000.0, 700.0).usable_on_wayland(&[(0.0, 0.0, 1920.0, 1080.0)]),
            Some(placed(460.0, 190.0, 1000.0, 700.0))
        );
        assert_eq!(
            placed(0.0, 0.0, 400.0, 300.0).usable_on_wayland(&ONE_SCREEN),
            None
        );
    }

    #[test]
    fn open_window_size_clamps_only_when_exceeding_visible_display() {
        assert_eq!(
            clamped_size_for_display(1100.0, 760.0, 1920.0, 1040.0),
            None
        );
        assert_eq!(
            clamped_size_for_display(1600.0, 900.0, 1280.0, 720.0),
            Some((1280.0, 720.0))
        );
        assert_eq!(
            clamped_size_for_display(1100.0, 900.0, 1920.0, 760.0),
            Some((1100.0, 760.0))
        );
    }
}
