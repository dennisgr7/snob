use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use snob_engine::platform::system::sync::lock;
use zbus::MatchRule;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::Value;

use super::{Answered, Identity, Shows, Toast};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

const DRAW_A_BAR: [&str; 5] = ["dunst", "mako", "xfce", "swaync", "notify-osd"];

enum Asked {
    Show(Toast),
    Change(Toast),
    Dismiss(String),
}

pub(super) struct Center {
    asked: Sender<Asked>,
    shows: Arc<Mutex<Shows>>,
}

type Numbers = Arc<Mutex<HashMap<String, (u32, bool)>>>;

impl Center {
    pub(super) fn new(identity: &Identity, answered: Answered) -> Option<Self> {
        let (asked, asks) = mpsc::channel();
        let shows = Arc::new(Mutex::new(Shows::WORDS));
        let (app, name) = (identity.id.clone(), identity.name.clone());
        let known = Arc::clone(&shows);
        std::thread::Builder::new()
            .name("notices".into())
            .spawn(move || {
                let Ok(bus) = Connection::session() else {
                    tracing::info!("no session bus: no notifications");
                    return;
                };
                let server = Server::asked(&bus);
                *lock(&known) = server.shows;
                let numbers = Numbers::default();
                hear(Arc::clone(&numbers), answered);
                for ask in asks {
                    match ask {
                        Asked::Show(toast) => server.show(&bus, &app, &name, &toast, &numbers),
                        Asked::Change(toast) => {
                            if lock(&numbers).contains_key(&toast.tag) {
                                server.show(&bus, &app, &name, &toast, &numbers);
                            }
                        }
                        Asked::Dismiss(tag) => {
                            if let Some((number, _)) = lock(&numbers).remove(&tag) {
                                close(&bus, number);
                            }
                        }
                    }
                }
                let going: Vec<u32> = lock(&numbers)
                    .values()
                    .filter(|(_, passing)| *passing)
                    .map(|(number, _)| *number)
                    .collect();
                for number in going {
                    close(&bus, number);
                }
            })
            .ok()?;
        Some(Self { asked, shows })
    }

    pub(super) fn show(&self, toast: &Toast) {
        let _ = self.asked.send(Asked::Show(toast.clone()));
    }

    pub(super) fn change(&self, toast: &Toast) {
        let _ = self.asked.send(Asked::Change(toast.clone()));
    }

    pub(super) fn dismiss(&self, tag: &str) {
        let _ = self.asked.send(Asked::Dismiss(tag.to_string()));
    }

    pub(super) fn shows(&self) -> Shows {
        *lock(&self.shows)
    }
}

struct Server {
    shows: Shows,
    markup: bool,
}

impl Server {
    fn asked(bus: &Connection) -> Self {
        let capabilities: Vec<String> = bus
            .call_method(Some(NAME), PATH, Some(NAME), "GetCapabilities", &())
            .ok()
            .and_then(|reply| reply.body().deserialize().ok())
            .unwrap_or_default();
        let name = bus
            .call_method(Some(NAME), PATH, Some(NAME), "GetServerInformation", &())
            .ok()
            .and_then(|reply| {
                reply
                    .body()
                    .deserialize::<(String, String, String, String)>()
                    .ok()
            })
            .map(|(name, ..)| name)
            .unwrap_or_default();
        tracing::debug!(server = %name, ?capabilities, "the desktop's notification server");
        let (shows, markup) = shown_by(&name, &capabilities);
        Self { shows, markup }
    }

    fn show(&self, bus: &Connection, app: &str, name: &str, toast: &Toast, numbers: &Numbers) {
        let replaces = lock(numbers)
            .get(&toast.tag)
            .map_or(0, |(number, _)| *number);
        let body = if self.markup {
            escaped(&toast.body)
        } else {
            toast.body.clone()
        };
        let buttons = if self.shows.buttons {
            actions(&toast.buttons)
        } else {
            Vec::new()
        };
        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert("desktop-entry", Value::from(app));
        let picture = toast
            .picture
            .as_ref()
            .filter(|_| self.shows.pictures)
            .map(|picture| address(&picture.path));
        if let Some(picture) = &picture {
            hints.insert("image-path", Value::from(picture.as_str()));
        }
        if let Some(progress) = &toast.progress {
            hints.insert("transient", Value::from(true));
            hints.insert("suppress-sound", Value::from(true));
            hints.insert("category", Value::from("transfer"));
            if let Some(percent) = percent(progress.done).filter(|_| self.shows.progress) {
                hints.insert("value", Value::from(percent));
            }
        }
        let shown = bus
            .call_method(
                Some(NAME),
                PATH,
                Some(NAME),
                "Notify",
                &(
                    name,
                    replaces,
                    "",
                    toast.title.as_str(),
                    body.as_str(),
                    buttons,
                    hints,
                    -1_i32,
                ),
            )
            .and_then(|reply| reply.body().deserialize::<u32>());
        match shown {
            Ok(number) => {
                lock(numbers).insert(toast.tag.clone(), (number, toast.passing()));
            }
            Err(error) => tracing::warn!(%error, "a notification was not shown"),
        }
    }
}

fn close(bus: &Connection, number: u32) {
    let _ = bus.call_method(
        Some(NAME),
        PATH,
        Some(NAME),
        "CloseNotification",
        &(number,),
    );
}

fn hear(numbers: Numbers, answered: Answered) {
    let heard = std::thread::Builder::new()
        .name("notices-heard".into())
        .spawn(move || {
            let Ok(bus) = Connection::session() else {
                return;
            };
            let Ok(dbus) = DBusProxy::new(&bus) else {
                return;
            };
            for member in ["ActionInvoked", "NotificationClosed"] {
                if let Ok(rule) = MatchRule::builder()
                    .msg_type(zbus::message::Type::Signal)
                    .interface(NAME)
                    .and_then(|rule| rule.member(member))
                    .map(|rule| rule.build())
                {
                    let _ = dbus.add_match_rule(rule);
                }
            }
            for message in MessageIterator::from(bus).flatten() {
                let header = message.header();
                if header.interface().map(|interface| interface.as_str()) != Some(NAME) {
                    continue;
                }
                let tag_of = |number: u32| {
                    lock(&numbers)
                        .iter()
                        .find(|(_, (shown, _))| *shown == number)
                        .map(|(tag, _)| tag.clone())
                };
                match header.member().map(|member| member.as_str()) {
                    Some("ActionInvoked") => {
                        let Ok((number, key)) = message.body().deserialize::<(u32, String)>()
                        else {
                            continue;
                        };
                        if let (Some(tag), Some(button)) = (tag_of(number), pressed(&key)) {
                            answered(&tag, button);
                        }
                    }
                    Some("NotificationClosed") => {
                        let Ok((number, _)) = message.body().deserialize::<(u32, u32)>() else {
                            continue;
                        };
                        if let Some(tag) = tag_of(number) {
                            lock(&numbers).remove(&tag);
                        }
                    }
                    _ => {}
                }
            }
        });
    if let Err(error) = heard {
        tracing::warn!(%error, "what is pressed on a notification is not heard");
    }
}

const ITSELF: &str = "default";

fn actions(buttons: &[String]) -> Vec<String> {
    let mut actions = vec![ITSELF.to_string(), String::new()];
    for (at, label) in buttons.iter().enumerate() {
        actions.push(at.to_string());
        actions.push(label.clone());
    }
    actions
}

fn pressed(key: &str) -> Option<Option<usize>> {
    if key == ITSELF {
        Some(None)
    } else {
        key.parse().ok().map(Some)
    }
}

fn shown_by(name: &str, capabilities: &[String]) -> (Shows, bool) {
    let has = |capability: &str| capabilities.iter().any(|said| said == capability);
    let name = name.to_lowercase();
    let bar = DRAW_A_BAR.iter().any(|known| name.starts_with(known));
    (
        Shows {
            progress: bar,
            changes: bar,
            pictures: has("icon-static"),
            buttons: has("actions"),
        },
        has("body-markup"),
    )
}

fn percent(done: Option<f32>) -> Option<i32> {
    let done = done.filter(|done| done.is_finite())?;
    #[allow(clippy::cast_possible_truncation)]
    Some((done.clamp(0.0, 1.0) * 100.0).round() as i32)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn address(path: &Path) -> String {
    let mut address = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                address.push(char::from(byte));
            }
            other => address.push_str(&format!("%{other:02X}")),
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(capabilities: &[&str]) -> Vec<String> {
        capabilities.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_server_is_handed_only_what_it_says_it_shows() {
        let gnome = said(&[
            "actions",
            "body",
            "body-markup",
            "icon-static",
            "persistence",
        ]);
        let (shows, markup) = shown_by("gnome-shell", &gnome);
        assert_eq!(
            shows,
            Shows {
                progress: false,
                changes: false,
                pictures: true,
                buttons: true,
            }
        );
        assert!(markup);

        let (shows, markup) = shown_by("dunst", &said(&["actions", "body", "icon-static"]));
        assert_eq!(shows, Shows::ALL);
        assert!(!markup);
        assert!(shown_by("Xfce Notify Daemon", &[]).0.progress);
        assert!(shown_by("mako", &[]).0.changes);
        assert_eq!(shown_by("", &[]).0, Shows::WORDS);
    }

    #[test]
    fn a_press_is_told_apart_from_another_apps_keys() {
        assert_eq!(
            actions(&["Open".into(), "Show in folder".into()]),
            ["default", "", "0", "Open", "1", "Show in folder"]
        );
        assert_eq!(pressed("default"), Some(None));
        assert_eq!(pressed("1"), Some(Some(1)));
        assert_eq!(pressed("reply"), None);
        assert_eq!(pressed(""), None);
    }

    #[test]
    fn what_a_server_reads_is_written_as_it_reads_it() {
        assert_eq!(escaped("a <b> & c"), "a &lt;b&gt; &amp; c");
        assert_eq!(
            address(Path::new("/home/some one/a&b/100%.png")),
            "file:///home/some%20one/a%26b/100%25.png"
        );
        assert_eq!(percent(Some(0.256)), Some(26));
        assert_eq!(percent(Some(7.0)), Some(100));
        assert_eq!(percent(Some(f32::NAN)), None);
        assert_eq!(percent(None), None);
    }
}
