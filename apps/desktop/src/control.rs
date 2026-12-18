//! How a test drives the real app from outside: a channel only this user
//! reaches, in the app's own data directory, that reads the window as a
//! screen reader would, acts on a control by its name, speaks for the system
//! and takes a picture. **Only a `testing` build has it**, so a release
//! binary opens no such socket whatever it is started with.
//!
//! One JSON object a line each way: a [`Request`], then its [`Answer`].
//! **Nothing it does brings the window forward**: it is resized without
//! being activated, and a hidden one is never minimized or maximized.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::base::test_support;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, ElementId, px, size};
use serde::{Deserialize, Serialize};
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::local_socket::{self, Endpoint, Listener};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::{mpsc, oneshot};

use crate::system::Event;
use crate::system::simulated::Simulated;

/// Where the app listens for a test.
pub const CONTROL: Endpoint = Endpoint {
    file: "desktop-control",
    pipe: "desktop-control",
};

/// What a test asks of the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    /// Reads the window: the screen, the status, every control.
    Look,
    /// Draws the window once, then reads it as [`Request::Look`] does: what
    /// a view fits to the size it was last drawn at shows only in a frame
    /// drawn after it, which a hidden window may not draw by itself. What
    /// asked for the next frame is told it then, as the window's own next
    /// frame would tell it, and the answer says whether anything did
    /// ([`Answer::moving`]).
    Draw,
    /// Presses the control `id` with the pointer, in its middle.
    Click { id: String },
    /// Presses a key, with its modifiers: `tab`, `shift-tab`, `ctrl-,`.
    Press { key: String },
    /// Types `text` where focus is.
    Type { text: String },
    /// Puts `text` on the clipboard, as the person copying it elsewhere.
    Copy { text: String },
    /// Has the system say something.
    System { say: Said },
    /// Draws the window to a PNG file, the pointer taken off it first unless
    /// `pointed`: then it stays where the test last put it ([`Pointing`]),
    /// for a picture of what shows under it.
    Capture {
        to: PathBuf,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pointed: bool,
    },
    /// Makes the window this large, in logical pixels.
    Resize { width: f32, height: f32 },
    /// Does one thing with the pointer at `x`, `y`, in logical pixels of
    /// the window: what a drag is made of, one step at a time, so a test
    /// can look at the window with the button still held.
    Pointer { x: f32, y: f32, act: Pointing },
    /// Closes the app.
    Quit,
}

/// What the pointer does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointing {
    /// Moves there, no button held.
    Move,
    /// Presses the left button there.
    Down,
    /// Moves there with the left button held.
    Drag,
    /// Lets the left button go there.
    Up,
    /// Turns the wheel there by this many logical pixels, down when
    /// positive.
    Wheel(f32),
}

/// What a test has the system say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Online(bool),
    Sleeping,
    /// Back, after this many seconds.
    Woke(u64),
    ShuttingDown,
    /// Another start of the app handed over.
    Activate,
    Dark(bool),
    MoreContrast(bool),
    ReduceMotion(bool),
    ReduceTransparency(bool),
    SavingBattery(bool),
    TextScale(f32),
    Locale(String),
    /// The default sound device changed (its new sample rate, or none).
    AudioDeviceChanged(Option<u32>),
    /// The active sound output stream failed.
    AudioStreamError,
    /// Whether the window is in front (`WA_ACTIVE` / `WA_INACTIVE`).
    Front(bool),
    /// Whether the window is visible (shown vs minimized/occluded).
    Visible(bool),
    /// The folder the next choice of a folder answers, or that none is
    /// chosen.
    ChosenFolder(Option<PathBuf>),
}

/// A control, as a screen reader is told it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// What it is found by: its own id, `name#3` for one of a list.
    pub id: String,
    /// Every id above it, outermost first.
    pub inside: Vec<String>,
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub description: Option<String>,
    /// Left, top, width and height, in logical pixels of the window.
    pub bounds: [f32; 4],
    pub visible: bool,
    pub focused: Option<bool>,
    pub disabled: Option<bool>,
    pub expanded: Option<bool>,
    pub checked: Option<bool>,
    #[serde(default)]
    pub selected: Option<bool>,
}

/// What the app answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// Why the request was not done, when it was not.
    pub error: Option<String>,
    /// The screen shown, as the log names it.
    pub screen: String,
    /// Whether the settings are open over it.
    #[serde(default)]
    pub settings: bool,
    /// What the band says, in the app's words.
    pub status: Option<String>,
    /// Whether the engine's browser answered lately, so the next read through
    /// it starts nothing: what a test waits for when the band's line about
    /// the engine being prepared would be in its picture by chance.
    #[serde(default)]
    pub engine_up: bool,
    /// What a screen reader was last told.
    pub announced: String,
    /// The window's width and height, in logical pixels.
    pub window: [f32; 2],
    pub nodes: Vec<Node>,
    /// What is on the clipboard.
    pub clipboard: Option<String>,
    /// The notifications shown so far, as `title: body`.
    pub notified: Vec<String>,
    /// The folders opened so far.
    pub opened: Vec<PathBuf>,
    /// The addresses opened in the person's browser so far.
    pub links: Vec<String>,
    /// How many times the app asked to be started again.
    pub restarts: usize,
    /// Whether the app is drawn dark, by the system's theme or one chosen.
    pub dark: bool,
    /// The language the app's words are in.
    pub language: String,
    /// Whether the system's more contrast is what the app is drawn with.
    #[serde(default)]
    pub more_contrast: bool,
    /// The system's text size the app is drawn with, where 1 is its default.
    #[serde(default)]
    pub text_scale: f32,
    /// Whether the window asked for another frame for something that has
    /// yet to rest, as what comes in or goes: said by [`Request::Draw`]
    /// alone, and never for what turns for as long as it is drawn, as a
    /// loading ring.
    #[serde(default)]
    pub moving: bool,
    /// How many video frames the window has been given to show so far: a
    /// reel's, a post's or a story's.
    #[serde(default)]
    pub presented: u64,
}

/// A request on its way to the window's thread, and where its answer goes.
pub type Asked = (Request, oneshot::Sender<Answer>);

/// How long a connection may take to say a whole line.
const PATIENCE: Duration = Duration::from_secs(30);

/// Listens for tests until dropped, handing each request to the window's
/// thread through `asked`.
pub async fn serve(mut listener: Listener, asked: mpsc::UnboundedSender<Asked>) {
    loop {
        let stream = match listener.accept().await {
            Ok(stream) => stream,
            Err(e) => {
                tracing::warn!(error = %e, "the app stopped listening for a test");
                return;
            }
        };
        let asked = asked.clone();
        tokio::spawn(async move {
            let (reading, mut writing) = tokio::io::split(stream);
            let mut lines = BufReader::new(reading).lines();
            while let Ok(Ok(Some(line))) = tokio::time::timeout(PATIENCE, lines.next_line()).await {
                let answer = match serde_json::from_str::<Request>(&line) {
                    Ok(request) => {
                        let (answer, answered) = oneshot::channel();
                        if asked.send((request, answer)).is_err() {
                            return;
                        }
                        answered.await.unwrap_or_else(|_| Answer {
                            error: Some("the app went away".to_string()),
                            ..Answer::default()
                        })
                    }
                    Err(e) => Answer {
                        error: Some(format!("not a request: {e}")),
                        ..Answer::default()
                    },
                };
                let mut line = serde_json::to_vec(&answer).unwrap_or_default();
                line.push(b'\n');
                if writing.write_all(&line).await.is_err() || writing.flush().await.is_err() {
                    return;
                }
            }
        });
    }
}

/// Claims the control channel of the app in `paths`: `None` when another
/// app already listens there.
pub fn bind(paths: &AppPaths) -> std::io::Result<Option<Listener>> {
    local_socket::bind(paths, &CONTROL)
}

/// An id as a test writes it: `name`, or `name#3` for one of a list.
fn element_id(id: &str) -> ElementId {
    match id.rsplit_once('#') {
        Some((name, index)) => match index.parse::<u64>() {
            Ok(index) => ElementId::NamedInteger(name.to_string().into(), index),
            Err(_) => ElementId::Name(id.to_string().into()),
        },
        None => ElementId::Name(id.to_string().into()),
    }
}

fn id_of(id: &ElementId) -> Option<String> {
    match id {
        ElementId::Name(name) => Some(name.to_string()),
        ElementId::NamedInteger(name, index) => Some(format!("{name}#{index}")),
        _ => None,
    }
}

/// What the window's thread needs to answer a test.
pub struct Driven {
    /// The window the app started with.
    pub first: AnyWindowHandle,
    /// The window last opened and its shell: one opened again from beside
    /// the clock is driven as the first was, and one closed is not held, so
    /// what a test build keeps of a closed window is what a release does.
    pub shown: crate::background::Shown,
    /// The system the test speaks for, when the app was started on one.
    pub system: Option<Simulated>,
}

/// The window's controls a click on which would put a hidden window on the
/// screen: refused by name, so the test is told. A press any other way is
/// kept by the simulated system and not done (`System::minimize`, `zoom`).
const SHOWS_THE_WINDOW: [&str; 2] = ["window-minimize", "window-zoom"];

/// Makes the window this large without bringing it forward: on Windows
/// GPUI's own resize activates the window and raises it over the person's.
#[cfg(windows)]
fn resize(window: &mut gpui_kit::Window, to: gpui_kit::Size<gpui_kit::Pixels>, cx: &mut App) {
    crate::system::hidden::resize(window, to, cx);
}

#[cfg(not(windows))]
fn resize(window: &mut gpui_kit::Window, to: gpui_kit::Size<gpui_kit::Pixels>, _: &mut App) {
    window.resize(to);
}

impl Driven {
    /// Whether the app keeps its windows off the screen.
    fn hidden(&self) -> bool {
        use crate::system::System as _;
        self.system
            .as_ref()
            .is_some_and(|system| !system.shows_windows())
    }

    /// The window a test drives now.
    fn window(&self) -> AnyWindowHandle {
        self.shown
            .borrow()
            .as_ref()
            .map_or(self.first, |(window, _)| *window)
    }

    fn look(&self, cx: &mut App) -> Answer {
        let shell = self
            .shown
            .borrow()
            .as_ref()
            .and_then(|(_, shell)| shell.upgrade());
        let Some(shell) = shell else {
            return Answer {
                error: Some("the window is gone: no window is open".to_string()),
                ..Answer::default()
            };
        };
        let shell = shell.read(cx);
        let mut answer = Answer {
            screen: shell.screen_name().to_string(),
            settings: shell.settings_open(),
            status: shell.status().map(|status| {
                crate::ui::frame::status_line(
                    status,
                    crate::ui::now::of(cx),
                    crate::ui::look::Look::now(cx),
                )
                .1
            }),
            announced: shell.announced.to_string(),
            engine_up: shell.engine_is_up(),
            dark: crate::ui::look::Look::now(cx).scheme == crate::theme::tokens::Scheme::Dark,
            language: crate::ui::look::Look::now(cx).texts.language().to_string(),
            more_contrast: crate::ui::look::Look::now(cx).settings.more_contrast,
            text_scale: crate::ui::look::Look::now(cx).settings.text_scale,
            ..Answer::default()
        };
        if let Some(system) = &self.system {
            answer.clipboard = system.clipboard();
            answer.notified = system
                .notified()
                .into_iter()
                .map(|shown| format!("{}: {}", shown.title, shown.body))
                .collect();
            answer.opened = system.opened();
            answer.links = system.links();
            answer.restarts = system.restarts();
        }
        let read = self.window().update(cx, |_, window, cx| {
            window.render_frame(cx);
            let viewport = window.viewport_size();
            let nodes = test_support::snapshots(window)
                .iter()
                .filter_map(|found| {
                    let named: Vec<String> = found.path().iter().filter_map(id_of).collect();
                    let (id, inside) = named.split_last()?;
                    let bounds = found.bounds();
                    Some(Node {
                        id: id.clone(),
                        inside: inside.to_vec(),
                        role: found.role().map(|role| format!("{role:?}")),
                        label: found.label().map(str::to_string),
                        value: found.value().map(str::to_string),
                        description: found.description().map(str::to_string),
                        bounds: [
                            bounds.origin.x.into(),
                            bounds.origin.y.into(),
                            bounds.size.width.into(),
                            bounds.size.height.into(),
                        ],
                        visible: found.visible(),
                        focused: found.focused(),
                        disabled: found.disabled(),
                        expanded: found.expanded(),
                        checked: found.checked(),
                        selected: found.selected(),
                    })
                })
                .collect();
            let presented = crate::ui::frames::presented(window);
            (
                [viewport.width.into(), viewport.height.into()],
                nodes,
                presented,
            )
        });
        match read {
            Ok((window, nodes, presented)) => {
                answer.window = window;
                answer.nodes = nodes;
                answer.presented = presented;
            }
            Err(e) => answer.error = Some(format!("the window is gone: {e}")),
        }
        answer
    }

    /// Does what `request` asks, and answers with the window as it is after.
    fn act(&self, request: Request, cx: &mut App) -> Answer {
        tracing::debug!(?request, "a test asked");
        let mut moving = false;
        let done: Result<(), String> = match request {
            Request::Look => Ok(()),
            Request::Draw => self
                .window()
                .update(cx, |_, window, cx| {
                    window.render_frame(cx);
                    // Everything that asked for a frame, the toolkit's own
                    // included, waits in the window's next-frame callbacks.
                    let unresting = crate::ui::frames::unresting(window);
                    let asked = window.simulate_next_frame(cx) as u64;
                    moving = asked > crate::ui::frames::unresting(window) - unresting;
                })
                .map_err(|e| e.to_string()),
            // Minimized or maximized, a hidden window would be on the screen.
            Request::Click { id } if self.hidden() && SHOWS_THE_WINDOW.contains(&id.as_str()) => {
                Err(format!("{id} would show the hidden window"))
            }
            Request::Click { id } => self
                .window()
                .update(cx, |_, window, cx| {
                    window.render_frame(cx);
                    let target = element_id(&id);
                    match window.try_find(target.clone()) {
                        Some(found) if found.visible() => {
                            window.click(target, cx);
                            Ok(())
                        }
                        Some(_) => Err(format!("{id} is not visible")),
                        None => Err(format!("nothing is called {id}")),
                    }
                })
                .unwrap_or_else(|e| Err(e.to_string())),
            Request::Press { key } => self
                .window()
                .update(cx, |_, window, cx| window.press(&key, cx))
                .map_err(|e| e.to_string()),
            Request::Type { text } => self
                .window()
                .update(cx, |_, window, cx| window.input(&text, cx))
                .map_err(|e| e.to_string()),
            Request::Copy { text } => match &self.system {
                Some(system) => {
                    system.put_on_clipboard(&text);
                    Ok(())
                }
                None => Err("the clipboard is the real one: not a test's".to_string()),
            },
            Request::System { say } => match &self.system {
                Some(system) => {
                    match say {
                        Said::Online(online) => system.say(Event::Online(online)),
                        Said::Sleeping => system.say(Event::Sleeping),
                        Said::Woke(secs) => system.say(Event::Woke {
                            slept: Duration::from_secs(secs),
                        }),
                        Said::ShuttingDown => system.say(Event::ShuttingDown),
                        Said::Activate => system.say(Event::Activate),
                        Said::Dark(dark) => system.change(|settings| settings.dark = dark),
                        Said::MoreContrast(more) => {
                            system.change(|settings| settings.more_contrast = more);
                        }
                        Said::ReduceMotion(reduce) => {
                            system.change(|settings| settings.reduce_motion = reduce);
                        }
                        Said::ReduceTransparency(reduce) => {
                            system.change(|settings| settings.reduce_transparency = reduce);
                        }
                        Said::SavingBattery(on) => {
                            system.change(|settings| settings.saving_battery = on);
                        }
                        Said::TextScale(scale) => {
                            system.change(|settings| settings.text_scale = scale);
                        }
                        Said::Locale(locale) => system.change(|settings| settings.locale = locale),
                        Said::AudioDeviceChanged(rate) => system.change_audio_device(rate),
                        Said::AudioStreamError => system.fail_audio_stream(),
                        Said::Visible(visible) => system.say(Event::Visible(visible)),
                        Said::ChosenFolder(folder) => system.set_chosen_folder(folder),
                        Said::Front(front) => {
                            #[cfg(windows)]
                            {
                                let _ = self.window().update(cx, |_, window, _| {
                                    crate::system::hidden::set_front(window, front);
                                });
                            }
                            #[cfg(not(windows))]
                            {
                                system.say(Event::Visible(front));
                            }
                        }
                    }
                    Ok(())
                }
                None => Err("the system is the real one: nothing speaks for it".to_string()),
            },
            Request::Pointer { x, y, act } => self
                .window()
                .update(cx, |_, window, cx| {
                    use gpui_kit::{
                        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
                        PlatformInput, ScrollDelta, ScrollEvent, point,
                    };
                    let position = point(px(x), px(y));
                    let modifiers = Modifiers::default();
                    window.render_frame(cx);
                    let event = match act {
                        Pointing::Move | Pointing::Drag => {
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position,
                                pressed_button: (act == Pointing::Drag)
                                    .then_some(MouseButton::Left),
                                modifiers,
                            })
                        }
                        Pointing::Down => PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers,
                            click_count: 1,
                            first_mouse: false,
                        }),
                        Pointing::Up => PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers,
                            click_count: 1,
                        }),
                        Pointing::Wheel(by) => PlatformInput::Scroll(ScrollEvent {
                            position,
                            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
                            modifiers,
                            ..ScrollEvent::default()
                        }),
                    };
                    window.dispatch_event(event, cx);
                    window.render_frame(cx);
                })
                .map_err(|e| e.to_string()),
            Request::Capture { to, pointed } => self
                .window()
                .update(cx, |_, window, cx| {
                    // **The pointer is taken off the window first**: the
                    // real one lies wherever the person left it, and a
                    // control under it would be pictured hovered.
                    if !pointed {
                        window.dispatch_event(
                            gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                                position: gpui_kit::point(px(-100.), px(-100.)),
                                pressed_button: None,
                                modifiers: gpui_kit::Modifiers::default(),
                            }),
                            cx,
                        );
                    }
                    window.render_frame(cx);
                    window
                        .render_to_image()
                        .and_then(|picture| Ok(picture.save(&to)?))
                        .map_err(|e| format!("no picture: {e}"))
                })
                .unwrap_or_else(|e| Err(e.to_string())),
            Request::Resize { width, height } => self
                .window()
                .update(cx, |_, window, cx| {
                    resize(window, size(px(width), px(height)), cx)
                })
                .map_err(|e| e.to_string()),
            Request::Quit => {
                cx.quit();
                Ok(())
            }
        };
        let mut answer = self.look(cx);
        answer.moving = moving;
        if let Err(why) = done {
            answer.error = Some(why);
        }
        answer
    }

    /// Answers tests from the window's thread until nobody asks any more.
    pub async fn answer(self, mut asked: mpsc::UnboundedReceiver<Asked>, cx: &mut AsyncApp) {
        while let Some((request, answer)) = asked.recv().await {
            let answered = cx.update(|cx| self.act(request, cx));
            let _ = answer.send(answered);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_one_line_of_json_a_test_can_write_by_hand() {
        for (line, request) in [
            (r#"{"do":"look"}"#, Request::Look),
            (r#"{"do":"draw"}"#, Request::Draw),
            (
                r#"{"do":"click","id":"start-paste"}"#,
                Request::Click {
                    id: "start-paste".into(),
                },
            ),
            (
                r#"{"do":"system","say":{"online":false}}"#,
                Request::System {
                    say: Said::Online(false),
                },
            ),
            (
                r#"{"do":"system","say":"sleeping"}"#,
                Request::System {
                    say: Said::Sleeping,
                },
            ),
            (
                r#"{"do":"system","say":{"woke":7200}}"#,
                Request::System {
                    say: Said::Woke(7200),
                },
            ),
            (
                r#"{"do":"system","say":{"audio_device_changed":44100}}"#,
                Request::System {
                    say: Said::AudioDeviceChanged(Some(44_100)),
                },
            ),
            (
                r#"{"do":"system","say":{"audio_device_changed":null}}"#,
                Request::System {
                    say: Said::AudioDeviceChanged(None),
                },
            ),
            (
                r#"{"do":"system","say":"audio_stream_error"}"#,
                Request::System {
                    say: Said::AudioStreamError,
                },
            ),
            (
                r#"{"do":"system","say":{"front":false}}"#,
                Request::System {
                    say: Said::Front(false),
                },
            ),
            (
                r#"{"do":"system","say":{"visible":false}}"#,
                Request::System {
                    say: Said::Visible(false),
                },
            ),
        ] {
            assert_eq!(serde_json::from_str::<Request>(line).unwrap(), request);
            assert_eq!(serde_json::to_string(&request).unwrap(), line);
        }
    }

    #[test]
    fn a_control_of_a_list_is_found_by_its_name_and_its_place() {
        assert_eq!(
            element_id("menu-account#2"),
            ElementId::NamedInteger("menu-account".into(), 2)
        );
        assert_eq!(
            element_id("start-paste"),
            ElementId::Name("start-paste".into())
        );
        assert_eq!(
            id_of(&element_id("menu-account#2")).as_deref(),
            Some("menu-account#2")
        );
    }
}
