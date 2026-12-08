//! What macOS says and GPUI does not: accessibility display options (increase
//! contrast, reduce motion, reduce transparency), Low Power Mode, OS-only
//! network reachability (`Network.framework` `NWPathMonitor`), and power-off
//! shutdown (`NSWorkspaceWillPowerOffNotification`).
//!
//! **Nothing is sent over the network**: `NWPathMonitor` reports OS routing
//! state alone.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
    NSWorkspaceWillPowerOffNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSProcessInfo,
    NSProcessInfoPowerStateDidChangeNotification, NSString,
};
use snob_engine::platform::system::sync::lock;

use super::parse::{NOT_SAID, OFFLINE, nw_path_status, online_from};
use super::{Event, Settings};

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *const c_void);
    fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: *const c_void);
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_monitor_cancel(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> i32;
    fn nw_release(obj: *mut c_void);
}

/// Reads macOS accessibility and low-power settings into `settings`.
fn read_into(settings: &mut Settings) {
    let workspace = NSWorkspace::sharedWorkspace();
    let low_power = NSProcessInfo::processInfo().isLowPowerModeEnabled();
    settings.more_contrast = workspace.accessibilityDisplayShouldIncreaseContrast();
    settings.reduce_motion = workspace.accessibilityDisplayShouldReduceMotion();
    settings.saving_battery = low_power;
    settings.reduce_transparency =
        low_power || workspace.accessibilityDisplayShouldReduceTransparency();
}

struct Shared {
    settings: Arc<Mutex<Settings>>,
    said: Box<dyn Fn(Event) + Send + Sync>,
    network: AtomicU8,
}

impl Shared {
    fn say(&self, event: Event) {
        (self.said)(event);
    }

    fn settings_may_have_changed(&self) {
        let changed = {
            let mut settings = lock(&self.settings);
            let before = settings.clone();
            read_into(&mut settings);
            (*settings != before).then(|| settings.clone())
        };
        if let Some(settings) = changed {
            self.say(Event::Settings(settings));
        }
    }

    fn network_status(&self, status: i32) {
        let now = nw_path_status(status);
        let before = self.network.swap(now, Ordering::Relaxed);
        if now != before && (now == OFFLINE || before == OFFLINE) {
            self.say(Event::Online(now != OFFLINE));
        }
    }
}

/// Owned `nw_path_monitor_t`, canceled and released on drop.
struct PathMonitor {
    monitor: *mut c_void,
    _queue: DispatchRetained<DispatchQueue>,
    _block: RcBlock<dyn Fn(*mut c_void)>,
}

impl Drop for PathMonitor {
    fn drop(&mut self) {
        if !self.monitor.is_null() {
            // SAFETY: `self.monitor` was returned by `nw_path_monitor_create`
            // and is canceled and released once here.
            unsafe {
                nw_path_monitor_cancel(self.monitor);
                nw_release(self.monitor);
            }
        }
    }
}

struct Observer {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: `self.token` was returned by `addObserverForName:object:queue:usingBlock:`
        // on `self.center`.
        unsafe {
            self.center.removeObserver(self.token.as_ref());
        }
    }
}

/// macOS listeners kept for the life of [`Native`](super::native::Native).
pub(super) struct Macos {
    shared: Arc<Shared>,
    _observers: Vec<Observer>,
    _path: Option<PathMonitor>,
}

impl Macos {
    pub(super) fn listen(
        settings: Arc<Mutex<Settings>>,
        said: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        read_into(&mut lock(&settings));
        let shared = Arc::new(Shared {
            settings,
            said: Box::new(said),
            network: AtomicU8::new(NOT_SAID),
        });

        let workspace_center = NSWorkspace::sharedWorkspace().notificationCenter();
        let default_center = NSNotificationCenter::defaultCenter();

        let accessibility = {
            let shared = Arc::clone(&shared);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                shared.settings_may_have_changed();
            });
            // SAFETY: notification name is a valid AppKit global constant;
            // the block is `'static` and thread-safe.
            let token = unsafe {
                workspace_center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                    None,
                    &block,
                )
            };
            Observer {
                center: workspace_center.clone(),
                token,
            }
        };

        let power_state = {
            let shared = Arc::clone(&shared);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                shared.settings_may_have_changed();
            });
            // SAFETY: notification name is a valid Foundation global constant;
            // the block is `'static` and thread-safe.
            let token = unsafe {
                default_center.addObserverForName_object_queue_usingBlock(
                    Some(NSProcessInfoPowerStateDidChangeNotification),
                    None,
                    None,
                    &block,
                )
            };
            Observer {
                center: default_center,
                token,
            }
        };

        let power_off = {
            let shared = Arc::clone(&shared);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                shared.say(Event::ShuttingDown);
            });
            // SAFETY: notification name is a valid AppKit global constant;
            // the block is `'static` and thread-safe.
            let token = unsafe {
                workspace_center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceWillPowerOffNotification),
                    None,
                    None,
                    &block,
                )
            };
            Observer {
                center: workspace_center,
                token,
            }
        };

        let path = start_path_monitor(Arc::clone(&shared));

        Self {
            shared,
            _observers: vec![accessibility, power_state, power_off],
            _path: path,
        }
    }

    pub(super) fn online(&self) -> Option<bool> {
        online_from(self.shared.network.load(Ordering::Relaxed))
    }

    /// Disables macOS sudden and automatic termination until the returned guard
    /// drops so in-flight state flushes cleanly during shutdown.
    pub(super) fn hold_shutdown(&self, why: &str) -> Box<dyn Send> {
        let info = NSProcessInfo::processInfo();
        let reason = NSString::from_str(why);
        info.disableSuddenTermination();
        info.disableAutomaticTermination(&reason);
        Box::new(Hold {
            reason: why.to_string(),
        })
    }
}

fn start_path_monitor(shared: Arc<Shared>) -> Option<PathMonitor> {
    // SAFETY: creates a default `nw_path_monitor_t` observing all interfaces.
    let monitor = unsafe { nw_path_monitor_create() };
    if monitor.is_null() {
        tracing::debug!("macOS NWPathMonitor could not be created");
        return None;
    }
    let queue = DispatchQueue::new("dev.dennisgr7.snob.network", None);
    let block = RcBlock::new(move |path: *mut c_void| {
        if !path.is_null() {
            // SAFETY: `path` is a valid `nw_path_t` supplied by `Network.framework`
            // for the duration of the update handler.
            let status = unsafe { nw_path_get_status(path) };
            shared.network_status(status);
        }
    });
    // SAFETY: `monitor` is valid, `queue` is a live `dispatch_queue_t` kept on
    // `PathMonitor`, and `block` is a valid heap block copied by `Network.framework`.
    unsafe {
        nw_path_monitor_set_update_handler(monitor, RcBlock::as_ptr(&block).cast::<c_void>());
        nw_path_monitor_set_queue(monitor, std::ptr::from_ref(&*queue).cast::<c_void>());
        nw_path_monitor_start(monitor);
    }
    Some(PathMonitor {
        monitor,
        _queue: queue,
        _block: block,
    })
}

struct Hold {
    reason: String,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let info = NSProcessInfo::processInfo();
        let reason = NSString::from_str(&self.reason);
        info.enableAutomaticTermination(&reason);
        info.enableSuddenTermination();
    }
}
