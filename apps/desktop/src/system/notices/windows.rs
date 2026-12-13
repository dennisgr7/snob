//! Notifications on Windows 10 and 11: toasts of the app's own
//! AppUserModelID, through `Windows.UI.Notifications`.
//!
//! **A bar that fills in place**: a toast's words and its bar are bound to
//! data, and the data alone is handed over again
//! (`UpdateWithTagAndGroup`), which changes the toast where it is, on the
//! screen or in the notification center, without bringing it up again.
//!
//! **Two groups**: what is going on (`going`) and what is worth reading
//! later (`told`). A toast outlives the process that showed it, so those of
//! the first group are taken away when the app starts and when it goes:
//! nothing would ever fill their bars again.
//!
//! **Pressed while the app runs alone**: the press is heard by this
//! process (`Activated`). With no COM activator registered, a toast of an
//! app that has gone does nothing when pressed, which is why nothing going
//! on is left behind.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use snob_engine::platform::system::sync::lock;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    NotificationData, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    ToastNotifier,
};
use windows::core::{HSTRING, IInspectable, Interface as _};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};

use super::{Answered, Identity, Shows, Toast};
use crate::system::Progress;

/// What is going on: gone with the app.
const GOING: &str = "going";
/// What is worth reading later.
const TOLD: &str = "told";

/// The app's picture beside its name in the notification center, which an
/// app with no shortcut in the Start menu has to name itself.
const ICON: &[u8] = include_bytes!("../../../assets/tray/color-64.png");

pub(super) struct Center {
    app: HSTRING,
    notifier: ToastNotifier,
    answered: Answered,
    /// How many times each toast's data was handed over: Windows drops
    /// data that arrives behind newer data.
    handed: Mutex<HashMap<String, u32>>,
}

impl Center {
    pub(super) fn new(identity: &Identity, answered: Answered) -> Option<Self> {
        register(identity);
        let app = HSTRING::from(identity.id.as_str());
        let notifier = match ToastNotificationManager::CreateToastNotifierWithId(&app) {
            Ok(notifier) => notifier,
            Err(error) => {
                tracing::warn!(%error, "Windows gives the app no toasts");
                return None;
            }
        };
        let center = Self {
            app,
            notifier,
            answered,
            handed: Mutex::default(),
        };
        center.forget_what_was_going();
        Some(center)
    }

    pub(super) fn show(&self, toast: &Toast) {
        if let Err(error) = self.shown(toast) {
            tracing::warn!(%error, "a notification was not shown");
        }
    }

    fn shown(&self, toast: &Toast) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml(toast)))?;
        let made = ToastNotification::CreateToastNotification(&document)?;
        let (group, other) = groups(toast);
        let tag = HSTRING::from(short(&toast.tag));
        made.SetTag(&tag)?;
        made.SetGroup(&HSTRING::from(group))?;
        made.SetData(&self.data(toast)?)?;

        let (answered, about) = (self.answered.clone(), toast.tag.clone());
        made.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, pressed| {
                let button = pressed
                    .as_ref()
                    .and_then(|pressed| pressed.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|pressed| pressed.Arguments().ok())
                    .and_then(|button| button.to_string().parse().ok());
                answered(&about, button);
                Ok(())
            },
        ))?;

        // One notification a thing: a run's end takes its progress away,
        // and a new run what the one before came to.
        self.forget(&tag, other);
        self.notifier.Show(&made)
    }

    pub(super) fn change(&self, toast: &Toast) {
        let handed = self.data(toast).and_then(|data| {
            self.notifier.UpdateWithTagAndGroup(
                &data,
                &HSTRING::from(short(&toast.tag)),
                &HSTRING::from(groups(toast).0),
            )
        });
        // Not found is the person having cleared it: it stays cleared.
        if let Err(error) = handed {
            tracing::debug!(%error, "a notification was not changed");
        }
    }

    pub(super) fn dismiss(&self, tag: &str) {
        lock(&self.handed).remove(tag);
        let tag = HSTRING::from(short(tag));
        self.forget(&tag, GOING);
        self.forget(&tag, TOLD);
    }

    pub(super) fn shows(&self) -> Shows {
        Shows::ALL
    }

    /// What `toast` says now, as the data its words and its bar are bound
    /// to.
    fn data(&self, toast: &Toast) -> windows::core::Result<NotificationData> {
        let data = NotificationData::new()?;
        let values = data.Values()?;
        for (name, value) in bound(toast) {
            values.Insert(&HSTRING::from(name), &HSTRING::from(value))?;
        }
        let mut handed = lock(&self.handed);
        let turn = handed.entry(toast.tag.clone()).or_insert(0);
        *turn += 1;
        data.SetSequenceNumber(*turn)?;
        Ok(data)
    }

    fn forget(&self, tag: &HSTRING, group: &str) {
        // Not there is the usual answer, and no trouble.
        let _ = ToastNotificationManager::History().and_then(|history| {
            history.RemoveGroupedTagWithId(tag, &HSTRING::from(group), &self.app)
        });
    }

    fn forget_what_was_going(&self) {
        let _ = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupWithId(&HSTRING::from(GOING), &self.app));
    }
}

impl Drop for Center {
    fn drop(&mut self) {
        self.forget_what_was_going();
    }
}

/// The group `toast` is in, and the one a toast about the same thing may
/// have been left in.
fn groups(toast: &Toast) -> (&'static str, &'static str) {
    if toast.passing() {
        (GOING, TOLD)
    } else {
        (TOLD, GOING)
    }
}

/// A tag Windows takes: 64 characters at most, so any of ours is cut down
/// to a number that tells it apart.
fn short(tag: &str) -> String {
    let mut hasher = DefaultHasher::new();
    tag.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The toast's layout. Its words and its bar are names the data fills
/// ([`bound`]), so nothing of them is written here; what is, is escaped.
fn xml(toast: &Toast) -> String {
    let mut xml = String::from(
        "<toast><visual><binding template=\"ToastGeneric\">\
         <text>{title}</text><text>{body}</text>",
    );
    if let Some(picture) = &toast.picture {
        let crop = if picture.round {
            " hint-crop=\"circle\""
        } else {
            ""
        };
        xml.push_str(&format!(
            "<image placement=\"appLogoOverride\"{crop} src=\"{}\"/>",
            escaped(&address(&picture.path))
        ));
    }
    if toast.progress.is_some() {
        xml.push_str(
            "<progress value=\"{value}\" valueStringOverride=\"{count}\" status=\"{status}\"/>",
        );
    }
    xml.push_str("</binding></visual>");
    if !toast.buttons.is_empty() {
        xml.push_str("<actions>");
        for (at, label) in toast.buttons.iter().enumerate() {
            xml.push_str(&format!(
                "<action content=\"{}\" arguments=\"{at}\" activationType=\"foreground\"/>",
                escaped(label)
            ));
        }
        xml.push_str("</actions>");
    }
    // Something going on makes no sound; the rest sound as the person set
    // Windows to.
    if toast.passing() {
        xml.push_str("<audio silent=\"true\"/>");
    }
    xml.push_str("</toast>");
    xml
}

/// What the names of the layout stand for now.
fn bound(toast: &Toast) -> Vec<(&'static str, String)> {
    let mut bound = vec![("title", toast.title.clone()), ("body", toast.body.clone())];
    if let Some(Progress {
        done,
        status,
        count,
    }) = &toast.progress
    {
        let done = done
            .filter(|done| done.is_finite())
            .map(|done| done.clamp(0.0, 1.0));
        bound.push((
            "value",
            done.map_or_else(|| "indeterminate".to_string(), |done| format!("{done:.3}")),
        ));
        // Empty would be drawn as a percentage beside a bar that has none.
        let said = count.clone().unwrap_or_else(|| match done {
            Some(done) => format!("{:.0}%", done * 100.0),
            None => " ".to_string(),
        });
        bound.push(("count", said));
        bound.push(("status", status.clone()));
    }
    bound
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // What XML 1.0 has no way to write is left out.
            control if control.is_control() && !matches!(control, '\t' | '\n' | '\r') => {}
            other => escaped.push(other),
        }
    }
    escaped
}

/// `path` as a toast is given a picture: a `file:///` address, with what an
/// address cannot hold written in percents.
fn address(path: &Path) -> String {
    let mut address = String::from("file:///");
    let path = path.to_string_lossy();
    // The long form of a path is one a toast does not read.
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    for byte in path.bytes() {
        match byte {
            b'\\' => address.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                address.push(char::from(byte));
            }
            other => address.push_str(&format!("%{other:02X}")),
        }
    }
    address
}

/// Tells Windows whose toasts these are: an app started from a folder has
/// no shortcut in the Start menu to say it, and a toast of an id Windows
/// does not know is never shown.
fn register(identity: &Identity) {
    let key = wide(&format!(r"Software\Classes\AppUserModelId\{}", identity.id));
    set(&key, "DisplayName", &identity.name);
    if let Some(icon) = icon(&identity.kept) {
        set(&key, "IconUri", &icon.to_string_lossy());
    }
}

/// The app's picture as a file, written once.
fn icon(kept: &Path) -> Option<PathBuf> {
    let icon = kept.join("snob.png");
    let there = std::fs::metadata(&icon).is_ok_and(|file| file.len() == ICON.len() as u64);
    if !there {
        std::fs::create_dir_all(kept).ok()?;
        std::fs::write(&icon, ICON).ok()?;
    }
    Some(icon)
}

fn set(key: &[u16], name: &str, value: &str) {
    let (name, value) = (wide(name), wide(value));
    let Ok(bytes) = u32::try_from(std::mem::size_of_val(value.as_slice())) else {
        return;
    };
    // SAFETY: the three strings are NUL-terminated UTF-16 that outlive the
    // call, and `bytes` is the size of `value` with its NUL.
    let failed = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            bytes,
        )
    };
    if failed != 0 {
        tracing::warn!(
            code = failed,
            "the app's id was not registered for its toasts"
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Picture;

    fn toast() -> Toast {
        Toast {
            tag: "run:abcd1234".into(),
            title: "Daily <scan>".into(),
            body: "Reading \"followers\" & more".into(),
            progress: None,
            picture: None,
            buttons: Vec::new(),
        }
    }

    #[test]
    fn another_person_s_words_never_reach_the_layout() {
        let made = xml(&Toast {
            buttons: vec!["Open <it> & \"go\"".into()],
            picture: Some(Picture {
                path: PathBuf::from(r"C:\Users\some one\a&b\100%.png"),
                round: true,
            }),
            ..toast()
        });
        assert!(made.contains("<text>{title}</text><text>{body}</text>"));
        assert!(!made.contains("Daily"), "the words are data: {made}");
        assert!(made.contains("content=\"Open &lt;it&gt; &amp; &quot;go&quot;\""));
        assert!(made.contains("src=\"file:///C:/Users/some%20one/a%26b/100%25.png\""));
        assert!(made.contains("hint-crop=\"circle\""));
        assert!(!made.contains("<audio"), "an end sounds as Windows is set");

        let said = bound(&toast());
        assert_eq!(said[0], ("title", "Daily <scan>".to_string()));
        assert_eq!(said.len(), 2);
    }

    #[test]
    fn a_bar_is_filled_as_far_as_is_known_and_goes_on_when_nothing_says() {
        let going = |done, count: Option<&str>| Toast {
            progress: Some(Progress {
                done,
                status: "Reading followers".into(),
                count: count.map(str::to_string),
            }),
            ..toast()
        };
        let made = xml(&going(None, None));
        assert!(made.contains("<progress value=\"{value}\""));
        assert!(made.contains("<audio silent=\"true\"/>"));

        let value = |toast: &Toast, name: &str| {
            bound(toast)
                .into_iter()
                .find(|(bound, _)| *bound == name)
                .map(|(_, value)| value)
        };
        let unknown = going(None, None);
        assert_eq!(value(&unknown, "value").as_deref(), Some("indeterminate"));
        let counted = going(Some(0.25), Some("1,200 of 4,800"));
        assert_eq!(value(&counted, "value").as_deref(), Some("0.250"));
        assert_eq!(value(&counted, "count").as_deref(), Some("1,200 of 4,800"));
        assert_eq!(
            value(&going(Some(0.5), None), "count").as_deref(),
            Some("50%")
        );
        for wrong in [f32::NAN, f32::INFINITY] {
            assert_eq!(
                value(&going(Some(wrong), None), "value").as_deref(),
                Some("indeterminate")
            );
        }
        assert_eq!(
            value(&going(Some(7.0), None), "value").as_deref(),
            Some("1.000")
        );
        assert_eq!(groups(&unknown), (GOING, TOLD));
        assert_eq!(groups(&toast()), (TOLD, GOING));
    }

    #[test]
    fn a_tag_of_any_length_is_one_windows_takes() {
        let long = short(&"a".repeat(300));
        assert_eq!(long.len(), 16);
        assert_ne!(short("run:abcd1234"), short("run:abcd1235"));
        assert_eq!(short("run:abcd1234"), short("run:abcd1234"));
    }
}
