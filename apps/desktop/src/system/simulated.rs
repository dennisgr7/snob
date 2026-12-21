use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gpui_kit::{App, Window, WindowBounds};
use snob_engine::platform::system::sync;
use tokio::sync::mpsc;

use super::{Event, Notice, Notification, Settings, Shows, System};

#[derive(Default)]
struct State {
    settings: Settings,
    online: Option<bool>,
    events: Option<mpsc::UnboundedSender<Event>>,
    ending: Option<mpsc::UnboundedSender<()>>,
    early: Vec<Event>,
    notified: Vec<Notification>,
    changed: Vec<Notification>,
    taken: Vec<Notice>,
    shows: Option<Shows>,
    opened: Vec<PathBuf>,
    revealed: Vec<PathBuf>,
    links: Vec<String>,
    clipboard: Option<String>,
    copied_image: Option<Vec<u8>>,
    holds: Vec<String>,
    restarts: usize,
    kept_hidden: Vec<&'static str>,
    downloads: Option<Option<PathBuf>>,
    chosen_folder: Option<PathBuf>,
    chosen_file: Option<Option<PathBuf>>,
    proposed: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Simulated {
    state: Arc<Mutex<State>>,
    held: Arc<AtomicUsize>,
    attended: Arc<AtomicBool>,
    resting: Arc<AtomicBool>,
    hidden: bool,
    audio: super::audio::SimulatedAudio,
}

impl Simulated {
    pub fn new(settings: Settings) -> Self {
        let system = Self::default();
        system.state().settings = settings;
        system.attended.store(true, Ordering::SeqCst);
        system
    }

    #[cfg(feature = "testing")]
    #[must_use]
    pub fn hiding_windows(mut self) -> Self {
        self.hidden = cfg!(windows);
        self
    }

    pub fn kept_hidden(&self) -> Vec<&'static str> {
        self.state().kept_hidden.clone()
    }

    fn keeps_hidden(&self, what: &'static str) -> bool {
        if self.hidden {
            tracing::info!(what, "a hidden window is neither minimized nor maximized");
            self.state().kept_hidden.push(what);
        }
        self.hidden
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    pub fn say(&self, event: Event) {
        let mut state = self.state();
        match &event {
            Event::Settings(settings) => state.settings = settings.clone(),
            Event::Online(online) => state.online = Some(*online),
            Event::ShuttingDown => {
                if let Some(ending) = &state.ending {
                    let _ = ending.send(());
                }
            }
            _ => {}
        }
        match &state.events {
            Some(events) => {
                let _ = events.send(event);
            }
            None => state.early.push(event),
        }
    }

    pub fn change(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.state().settings.clone();
        change(&mut settings);
        self.say(Event::Settings(settings));
    }

    pub fn notified(&self) -> Vec<Notification> {
        self.state().notified.clone()
    }

    pub fn changed(&self) -> Vec<Notification> {
        self.state().changed.clone()
    }

    pub fn taken(&self) -> Vec<Notice> {
        self.state().taken.clone()
    }

    pub fn show_only(&self, shows: Shows) {
        self.state().shows = Some(shows);
    }

    pub fn revealed(&self) -> Vec<PathBuf> {
        self.state().revealed.clone()
    }

    pub fn opened(&self) -> Vec<PathBuf> {
        self.state().opened.clone()
    }

    pub fn links(&self) -> Vec<String> {
        self.state().links.clone()
    }

    pub fn clipboard(&self) -> Option<String> {
        self.state().clipboard.clone()
    }

    pub fn put_on_clipboard(&self, text: &str) {
        self.state().clipboard = Some(text.to_string());
    }

    pub fn show(&self, notification: Notification) {
        self.state().notified.push(notification);
    }

    pub fn open(&self, folder: &Path) {
        self.state().opened.push(folder.to_path_buf());
    }

    pub fn link(&self, url: &str) {
        if super::opens(url) {
            self.state().links.push(url.to_string());
        }
    }

    pub fn holds(&self) -> (Vec<String>, usize) {
        (self.state().holds.clone(), self.held.load(Ordering::SeqCst))
    }

    pub fn restarts(&self) -> usize {
        self.state().restarts
    }

    pub fn is_attended(&self) -> bool {
        self.attended.load(Ordering::SeqCst)
    }

    pub fn is_resting(&self) -> bool {
        self.resting.load(Ordering::SeqCst)
    }
}

struct Hold(Arc<AtomicUsize>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl System for Simulated {
    fn settings(&self) -> Settings {
        self.state().settings.clone()
    }

    fn online(&self) -> Option<bool> {
        self.state().online
    }

    fn notify(&self, notification: Notification, _: &mut App) {
        self.show(notification);
    }

    fn renotify(&self, notification: Notification, _: &mut App) {
        self.state().changed.push(notification);
    }

    fn unnotify(&self, about: &Notice, _: &mut App) {
        self.state().taken.push(about.clone());
    }

    fn shows(&self) -> Shows {
        self.state().shows.unwrap_or(Shows::ALL)
    }

    fn reveal(&self, path: &Path, _: &mut App) {
        self.state().revealed.push(path.to_path_buf());
    }

    fn open_folder(&self, folder: &Path, _: &mut App) {
        self.open(folder);
    }

    fn copy(&self, text: &str, _: &mut App) {
        self.put_on_clipboard(text);
    }

    fn pasted(&self, _: &mut App) -> Option<String> {
        self.clipboard()
    }

    fn hold_shutdown(&self, why: &str) -> Box<dyn Send> {
        self.state().holds.push(why.to_string());
        self.held.fetch_add(1, Ordering::SeqCst);
        Box::new(Hold(Arc::clone(&self.held)))
    }

    fn attended(&self, attended: bool) {
        self.attended.store(attended, Ordering::SeqCst);
    }

    fn rest(&self, resting: bool) {
        self.resting.store(resting, Ordering::SeqCst);
    }

    fn restart(&self, _: &mut App) {
        self.state().restarts += 1;
    }

    fn events(&self) -> mpsc::UnboundedReceiver<Event> {
        let (said, heard) = mpsc::unbounded_channel();
        let mut state = self.state();
        for event in state.early.drain(..) {
            let _ = said.send(event);
        }
        state.events = Some(said);
        heard
    }

    fn sessions_ending(&self) -> mpsc::UnboundedReceiver<()> {
        let (said, heard) = mpsc::unbounded_channel();
        self.state().ending = Some(said);
        heard
    }

    fn copy_image(&self, bytes: Vec<u8>, _: &mut App) {
        self.state().copied_image = Some(bytes);
    }

    fn downloads(&self) -> Option<PathBuf> {
        match &self.state().downloads {
            Some(overridden) => overridden.clone(),
            None => Some(std::env::temp_dir().join("snob-test-downloads")),
        }
    }

    fn choose_a_file(
        &self,
        proposed: &str,
        _: &mut Window,
        _: &mut App,
    ) -> Option<tokio::sync::oneshot::Receiver<Option<PathBuf>>> {
        let mut state = self.state();
        let chosen = state.chosen_file.clone()?;
        state.proposed.push(proposed.to_string());
        let (answer, answered) = tokio::sync::oneshot::channel();
        let _ = answer.send(chosen);
        Some(answered)
    }

    fn choose_folder(
        &self,
        _: Option<String>,
        _: &mut App,
    ) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
        let chosen = self.state().chosen_folder.clone();
        let (answer, answered) = tokio::sync::oneshot::channel();
        let _ = answer.send(chosen);
        answered
    }

    fn open_url(&self, url: &str, _: &mut App) {
        self.link(url);
    }

    fn put(&self, window: &mut Window, bounds: WindowBounds, cx: &mut App) {
        #[cfg(windows)]
        if self.hidden {
            return super::hidden::put(window, bounds, cx);
        }
        let _ = (bounds, cx);
        window.activate_window();
    }

    fn bring_forward(&self, window: &mut Window, _: &mut App) {
        #[cfg(windows)]
        if self.hidden {
            return super::hidden::bring_forward(window);
        }
        window.activate_window();
    }

    fn shows_windows(&self) -> bool {
        !self.hidden
    }

    fn minimize(&self, window: &mut Window) {
        if !self.keeps_hidden("minimize") {
            window.minimize_window();
        }
    }

    fn zoom(&self, window: &mut Window) {
        if !self.keeps_hidden("zoom") {
            window.zoom_window();
        }
    }

    fn audio(&self) -> Arc<dyn super::audio::Audio> {
        Arc::new(self.audio.clone())
    }
}

impl Simulated {
    pub fn copied_image(&self) -> Option<Vec<u8>> {
        self.state().copied_image.clone()
    }

    pub fn change_audio_device(&self, rate: Option<u32>) {
        self.audio.change_device(rate);
    }

    pub fn fail_audio_stream(&self) {
        self.audio.fail_stream();
    }

    pub fn set_downloads(&self, folder: Option<PathBuf>) {
        self.state().downloads = Some(folder);
    }

    pub fn set_chosen_file(&self, file: Option<PathBuf>) {
        self.state().chosen_file = Some(file);
    }

    pub fn names_proposed(&self) -> Vec<String> {
        self.state().proposed.clone()
    }

    pub fn set_chosen_folder(&self, folder: Option<PathBuf>) {
        self.state().chosen_folder = folder;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::system::Notice;

    #[test]
    fn what_the_system_says_is_heard_in_order_early_or_late() {
        let system = Simulated::new(Settings::default());
        system.say(Event::Sleeping);
        let mut heard = system.events();
        system.say(Event::Woke {
            slept: Duration::from_secs(7200),
        });
        system.say(Event::ShuttingDown);

        assert_eq!(
            std::iter::from_fn(|| heard.try_recv().ok()).collect::<Vec<_>>(),
            [
                Event::Sleeping,
                Event::Woke {
                    slept: Duration::from_secs(7200)
                },
                Event::ShuttingDown,
            ]
        );
    }

    #[test]
    fn a_change_said_is_what_the_system_answers_from_then_on() {
        let system = Simulated::new(Settings::default());
        let mut heard = system.events();
        assert_eq!(system.online(), None);

        system.change(|settings| settings.dark = true);
        system.say(Event::Online(false));

        assert!(system.settings().dark);
        assert_eq!(system.online(), Some(false));
        assert_eq!(std::iter::from_fn(|| heard.try_recv().ok()).count(), 2);
    }

    #[test]
    fn what_the_app_asked_for_is_read_back() {
        let system = Simulated::new(Settings::default());
        system.show(Notification::words(
            Notice::UpdateReady,
            "snob".into(),
            "A new version is ready.".into(),
        ));
        system.open(Path::new("/data/logs"));
        system.put_on_clipboard("a report");
        system.attended(false);

        assert_eq!(system.notified().len(), 1);
        assert_eq!(system.opened(), [PathBuf::from("/data/logs")]);
        assert_eq!(system.clipboard().as_deref(), Some("a report"));
        assert!(!system.is_attended());

        let hold = system.hold_shutdown("saving");
        assert_eq!(system.holds(), (vec!["saving".to_string()], 1));
        drop(hold);
        assert_eq!(system.holds().1, 0, "released as soon as it is dropped");
    }

    #[test]
    fn a_link_opened_is_read_back_and_one_refused_is_not() {
        let system = Simulated::new(Settings::default());
        system.link("https://www.instagram.com/someone/");
        system.link("https://example.com/someone/");
        system.link("https://www.instagram.com/someone/?next=x");

        assert_eq!(system.links(), ["https://www.instagram.com/someone/"]);
    }
}
