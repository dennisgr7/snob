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

pub const CONTROL: Endpoint = Endpoint {
    file: "desktop-control",
    pipe: "desktop-control",
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    Look,
    Draw,
    Click {
        id: String,
    },
    Press {
        key: String,
    },
    Type {
        text: String,
    },
    Copy {
        text: String,
    },
    System {
        say: Said,
    },
    Capture {
        to: PathBuf,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pointed: bool,
    },
    Resize {
        width: f32,
        height: f32,
    },
    Pointer {
        x: f32,
        y: f32,
        act: Pointing,
    },
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointing {
    Move,
    Down,
    Drag,
    Up,
    Wheel(f32),
    Zoom(f32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Online(bool),
    Sleeping,
    Woke(u64),
    ShuttingDown,
    Activate,
    Dark(bool),
    MoreContrast(bool),
    ReduceMotion(bool),
    ReduceTransparency(bool),
    SavingBattery(bool),
    TextScale(f32),
    Locale(String),
    AudioDeviceChanged(Option<u32>),
    AudioStreamError,
    Front(bool),
    Visible(bool),
    ChosenFolder(Option<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub inside: Vec<String>,
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub description: Option<String>,
    pub bounds: [f32; 4],
    pub visible: bool,
    pub focused: Option<bool>,
    pub disabled: Option<bool>,
    pub expanded: Option<bool>,
    pub checked: Option<bool>,
    #[serde(default)]
    pub selected: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub error: Option<String>,
    pub screen: String,
    #[serde(default)]
    pub settings: bool,
    pub status: Option<String>,
    #[serde(default)]
    pub engine_up: bool,
    pub announced: String,
    #[serde(default)]
    pub said: Vec<String>,
    pub window: [f32; 2],
    pub nodes: Vec<Node>,
    pub clipboard: Option<String>,
    pub notified: Vec<String>,
    pub opened: Vec<PathBuf>,
    pub links: Vec<String>,
    pub restarts: usize,
    pub dark: bool,
    pub language: String,
    #[serde(default)]
    pub more_contrast: bool,
    #[serde(default)]
    pub text_scale: f32,
    #[serde(default)]
    pub moving: bool,
    #[serde(default)]
    pub presented: u64,
    #[serde(default)]
    pub pictures_waiting: usize,
}

pub type Asked = (Request, oneshot::Sender<Answer>);

const PATIENCE: Duration = Duration::from_secs(30);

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

pub fn bind(paths: &AppPaths) -> std::io::Result<Option<Listener>> {
    local_socket::bind(paths, &CONTROL)
}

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

pub struct Driven {
    pub first: AnyWindowHandle,
    pub shown: crate::background::Shown,
    pub system: Option<Simulated>,
}

const SHOWS_THE_WINDOW: [&str; 2] = ["window-minimize", "window-zoom"];

#[cfg(windows)]
fn resize(window: &mut gpui_kit::Window, to: gpui_kit::Size<gpui_kit::Pixels>, cx: &mut App) {
    crate::system::hidden::resize(window, to, cx);
}

#[cfg(not(windows))]
fn resize(window: &mut gpui_kit::Window, to: gpui_kit::Size<gpui_kit::Pixels>, _: &mut App) {
    window.resize(to);
}

impl Driven {
    fn hidden(&self) -> bool {
        use crate::system::System as _;
        self.system
            .as_ref()
            .is_some_and(|system| !system.shows_windows())
    }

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
            said: shell.said.iter().map(ToString::to_string).collect(),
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

    fn act(&self, request: Request, cx: &mut App) -> Answer {
        tracing::debug!(?request, "a test asked");
        let mut moving = false;
        let mut pictures_waiting = 0;
        let done: Result<(), String> = match request {
            Request::Look => Ok(()),
            Request::Draw => self
                .window()
                .update(cx, |_, window, cx| {
                    window.render_frame(cx);
                    let unresting = crate::ui::frames::unresting(window);
                    let asked = window.simulate_next_frame(cx) as u64;
                    moving = asked > crate::ui::frames::unresting(window) - unresting;
                    pictures_waiting = crate::ui::pictures::waiting(cx);
                })
                .map_err(|e| e.to_string()),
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
                        Pointing::Wheel(by) | Pointing::Zoom(by) => {
                            PlatformInput::Scroll(ScrollEvent {
                                position,
                                delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
                                modifiers: Modifiers {
                                    platform: crate::state::gestures::MAC
                                        && matches!(act, Pointing::Zoom(_)),
                                    ..modifiers
                                },
                                ..ScrollEvent::default()
                            })
                        }
                    };
                    window.dispatch_event(event, cx);
                    window.render_frame(cx);
                })
                .map_err(|e| e.to_string()),
            Request::Capture { to, pointed } => self
                .window()
                .update(cx, |_, window, cx| {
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
        answer.pictures_waiting = pictures_waiting;
        if let Err(why) = done {
            answer.error = Some(why);
        }
        answer
    }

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
