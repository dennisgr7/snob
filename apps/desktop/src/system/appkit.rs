use std::path::PathBuf;

use block2::RcBlock;
use gpui_kit::{App, Window};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, class, msg_send};
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseOK, NSSavePanel, NSView, NSWindow,
};
use objc2_foundation::NSString;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tokio::sync::oneshot;

pub fn name_the_window_menu(title: &str) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(menu) = app.mainMenu() else {
        return;
    };
    let found = menu
        .itemArray()
        .iter()
        .filter_map(|item| item.submenu())
        .find(|submenu| submenu.title().to_string() == title);
    if let Some(found) = found {
        app.setWindowsMenu(Some(&found));
    }
}

fn window_of(window: &Window) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // SAFETY: GPUI hands the pointer to the NSView of a window that is open,
    // which it keeps alive for as long as `window` is borrowed, and this runs
    // on the main thread, where GPUI's windows live.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

fn save_panel() -> Option<Retained<NSSavePanel>> {
    MainThreadMarker::new()?;
    // SAFETY: `+[NSSavePanel savePanel]` takes nothing and returns an
    // autoreleased panel or nil, read here as the `Option` it is; the main
    // thread was checked above.
    unsafe { msg_send![class!(NSSavePanel), savePanel] }
}

pub fn ask_for_a_file(
    proposed: &str,
    window: &Window,
    cx: &mut App,
) -> oneshot::Receiver<Option<PathBuf>> {
    let (answer, answered) = oneshot::channel();
    let over = window_of(window);
    let proposed = NSString::from_str(proposed);
    cx.spawn(async move |_| {
        let Some(panel) = save_panel() else {
            tracing::warn!("macOS gave no save panel");
            return;
        };
        panel.setNameFieldStringValue(&proposed);
        panel.setCanCreateDirectories(true);
        let answer = std::cell::Cell::new(Some(answer));
        let handler = {
            let panel = panel.clone();
            RcBlock::new(move |response: NSModalResponse| {
                let Some(answer) = answer.take() else {
                    return;
                };
                let chosen = (response == NSModalResponseOK)
                    .then(|| panel.URL())
                    .flatten()
                    .and_then(|url| url.path())
                    .map(|path| PathBuf::from(path.to_string()));
                let _ = answer.send(chosen);
            })
        };
        match over {
            Some(over) => panel.beginSheetModalForWindow_completionHandler(&over, &handler),
            None => panel.beginWithCompletionHandler(&handler),
        }
    })
    .detach();
    answered
}
