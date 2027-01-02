use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, Render, Result, Subscription,
    TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, div, size,
};

use super::look::{Look, color};
use super::screens::people;
use super::shell::{PeopleList, Shell};
use super::{CloseWindow, Dismiss};
use crate::system::System;
use crate::theme::fonts::SANS;
use crate::ui::look::sp;

const WIDTH: f32 = 440.0;
const HEIGHT: f32 = 640.0;

pub struct Detached {
    list: Entity<PeopleList>,
    shell: WeakEntity<Shell>,
    main: AnyWindowHandle,
    system: Rc<dyn System>,
    title: FocusHandle,
    _watching: [Subscription; 4],
}

impl Render for Detached {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::now(cx).clone();
        let palette = look.palette;
        let (shell, main) = (self.shell.clone(), self.main);
        let copy = {
            let (shell, list) = (shell.clone(), self.list.clone());
            Rc::new(move |_: &mut Window, cx: &mut App| {
                shell
                    .update(cx, |shell, cx| shell.copy_the_usernames(&list, cx))
                    .ok();
            })
        };
        let system = Rc::clone(&self.system);
        let open: people::Open = Rc::new(move |who, _, cx| {
            main.update(cx, |_, window, cx| {
                system.bring_forward(window, cx);
                shell
                    .update(cx, |shell, cx| shell.open_profile(who, window, cx))
                    .ok();
            })
            .ok();
        });
        let acts = people::Acts {
            open,
            copy,
            detach: None,
            filters: None,
        };
        let list = self.list.clone();
        let stays = super::scroll::stays("people-heading", window, cx);
        div()
            .id("detached")
            .key_context("Snob")
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(move |_: &Dismiss, window, cx| {
                list.update(cx, |list, cx| list.dismiss(window, cx));
            })
            .size_full()
            .flex()
            .flex_col()
            .bg(color(palette.panel))
            .font_family(SANS)
            .text_size(sp(15.))
            .text_color(color(palette.text))
            .child(people::body(
                &self.list,
                acts,
                &self.title,
                stays,
                &look,
                window,
                cx,
            ))
    }
}

pub fn open(
    list: Entity<PeopleList>,
    shell: WeakEntity<Shell>,
    main: AnyWindowHandle,
    system: Rc<dyn System>,
    cx: &mut App,
) -> Result<AnyWindowHandle> {
    let look = Look::now(cx).clone();
    let named = {
        let read = list.read(cx);
        people::list_title(read, true, &look)
    };
    let display_id = main
        .update(cx, |_, window, cx| window.display(cx).map(|d| d.id()))
        .ok()
        .flatten();
    let at = WindowBounds::Windowed(Bounds::centered(
        display_id,
        size(gpui_kit::px(WIDTH), gpui_kit::px(HEIGHT)),
        cx,
    ));
    let shows = system.shows_windows();
    let options = WindowOptions {
        window_bounds: Some(at),
        show: shows,
        focus: shows,
        titlebar: Some(TitlebarOptions {
            title: Some(format!("{named} \u{2014} snob").into()),
            ..Default::default()
        }),
        window_min_size: Some(size(gpui_kit::px(320.), gpui_kit::px(360.))),
        app_id: Some(super::window::APP_ID.to_string()),
        ..Default::default()
    };
    let kept = Rc::clone(&system);
    let (handle, _) = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| {
            let redraw = cx.observe(&list, |_, _, cx| cx.notify());
            let looked = {
                let shell = shell.clone();
                cx.observe_window_activation(window, move |_, _, cx| {
                    let shell = shell.clone();
                    cx.defer(move |cx| {
                        main.update(cx, |_, window, cx| {
                            shell
                                .update(cx, |shell, cx| shell.stirred_elsewhere(window, cx))
                                .ok();
                        })
                        .ok();
                    });
                })
            };
            let gone = match shell.upgrade() {
                Some(shell) => cx.observe_release_in(&shell, window, |_, _, window, _| {
                    window.remove_window();
                }),
                None => cx.observe(&list, |_, _, _| {}),
            };
            let lost = cx.on_focus_lost(window, |detached: &mut Detached, window, cx| {
                window.focus(&detached.title, cx);
            });
            let title = cx.focus_handle();
            window.focus(&title, cx);
            Detached {
                list,
                shell,
                main,
                system: kept,
                title,
                _watching: [redraw, gone, looked, lost],
            }
        })
    })?;
    if !shows {
        handle.update(cx, |_, window, cx| system.put(window, at, cx))?;
    }
    Ok(handle)
}
