//! What Linux and the BSDs say over D-Bus and GPUI does not: XDG Desktop
//! Portal accessibility settings (`contrast`, `reduced-motion`,
//! `text-scaling-factor`, `enable-animations`, `high-contrast`), power-saver
//! profile (`org.freedesktop.UPower.PowerProfiles` / `net.hadess.PowerProfiles`),
//! OS-only network reachability (`org.freedesktop.portal.NetworkMonitor` with
//! `org.freedesktop.NetworkManager` fallback), and graceful shutdown delay
//! (`org.freedesktop.login1.Manager::PrepareForShutdown` + `"delay"` inhibitor).
//!
//! **Nothing is sent over the network, and nothing blocks the UI thread**:
//! initial reads and live signal listeners run on two dedicated background
//! threads using `zbus::blocking`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use snob_engine::platform::system::sync::lock;
use zbus::MatchRule;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedFd, OwnedValue, Value};

use super::parse::{
    NOT_SAID, OFFLINE, nm_state, online_from, portal_connectivity, portal_text_scale,
    power_profile_saving_battery,
};
use super::{Event, Settings};

/// Maximum time a `"delay"` shutdown inhibitor is held while flushing:
/// comfortably inside systemd-logind's default 5 s `InhibitDelayMaxSec`.
const PATIENCE: Duration = Duration::from_millis(4_500);

/// Grace window for the UI thread to receive `Event::ShuttingDown` and
/// acquire `hold_shutdown` before logind's delay inhibitor is released.
const ACQUIRE_GRACE: Duration = Duration::from_millis(150);

const POWER_PROFILES: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];

/// Tracks portal vs GNOME keys separately so an unset portal key falls back
/// cleanly to the GNOME desktop interface key without clobbering.
#[derive(Default)]
struct PortalState {
    portal_contrast: Option<bool>,
    gnome_high_contrast: Option<bool>,
    portal_reduced_motion: Option<bool>,
    gnome_animations: Option<bool>,
    text_scale: Option<f32>,
    saving_battery: bool,
}

impl PortalState {
    fn apply_into(&self, settings: &mut Settings) {
        settings.more_contrast = self
            .portal_contrast
            .or(self.gnome_high_contrast)
            .unwrap_or(false);
        settings.reduce_motion = self
            .portal_reduced_motion
            .or_else(|| self.gnome_animations.map(|enabled| !enabled))
            .unwrap_or(false);
        settings.saving_battery = self.saving_battery;
        settings.reduce_transparency = self.saving_battery;
        settings.text_scale = self.text_scale.unwrap_or(1.0);
    }
}

struct Shared {
    settings: Arc<Mutex<Settings>>,
    portal: Mutex<PortalState>,
    said: Box<dyn Fn(Event) + Send + Sync>,
    network: AtomicU8,
    /// Set once `org.freedesktop.portal.NetworkMonitor` answered, so the
    /// `NetworkManager` fallback does not fight it.
    portal_network: AtomicBool,
    holds: Mutex<usize>,
    released: Condvar,
    /// Held `"delay"` shutdown inhibitor FD from systemd-logind.
    inhibitor: Mutex<Option<OwnedFd>>,
}

impl Shared {
    fn say(&self, event: Event) {
        (self.said)(event);
    }

    fn update_settings(&self, mutate: impl FnOnce(&mut PortalState)) {
        let changed = {
            let mut portal = lock(&self.portal);
            mutate(&mut portal);
            let mut settings = lock(&self.settings);
            let before = settings.clone();
            portal.apply_into(&mut settings);
            (*settings != before).then(|| settings.clone())
        };
        if let Some(settings) = changed {
            self.say(Event::Settings(settings));
        }
    }

    fn network_is(&self, now: u8) {
        let before = self.network.swap(now, Ordering::Relaxed);
        if now != before && (now == OFFLINE || before == OFFLINE) {
            self.say(Event::Online(now != OFFLINE));
        }
    }
}

/// Linux/BSD D-Bus listeners kept for the life of [`Native`](super::native::Native).
pub(super) struct Linux {
    shared: Arc<Shared>,
}

impl Linux {
    pub(super) fn listen(
        settings: Arc<Mutex<Settings>>,
        said: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let saving_battery = lock(&settings).saving_battery;
        let shared = Arc::new(Shared {
            settings,
            portal: Mutex::new(PortalState {
                saving_battery,
                ..PortalState::default()
            }),
            said: Box::new(said),
            network: AtomicU8::new(NOT_SAID),
            portal_network: AtomicBool::new(false),
            holds: Mutex::new(0),
            released: Condvar::new(),
            inhibitor: Mutex::new(None),
        });

        let session_shared = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("linux-session".into())
            .spawn(move || session_loop(session_shared));

        let system_shared = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("linux-system".into())
            .spawn(move || system_loop(system_shared));

        Self { shared }
    }

    pub(super) fn online(&self) -> Option<bool> {
        online_from(self.shared.network.load(Ordering::Relaxed))
    }

    pub(super) fn hold_shutdown(&self, _why: &str) -> Box<dyn Send> {
        *lock(&self.shared.holds) += 1;
        self.shared.released.notify_all();
        Box::new(Hold {
            shared: Arc::clone(&self.shared),
        })
    }
}

struct Hold {
    shared: Arc<Shared>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        {
            let mut holds = lock(&self.shared.holds);
            *holds = holds.saturating_sub(1);
        }
        self.shared.released.notify_all();
    }
}

fn unwrap_variant<'a>(mut value: &'a Value<'a>) -> &'a Value<'a> {
    while let Value::Value(inner) = value {
        value = inner;
    }
    value
}

fn apply_portal_key(portal: &mut PortalState, namespace: &str, key: &str, value: &Value<'_>) {
    let inner = unwrap_variant(value);
    match (namespace, key) {
        ("org.freedesktop.appearance", "contrast") => {
            if let Value::U32(level) = inner {
                portal.portal_contrast = Some(*level == 1);
            }
        }
        ("org.freedesktop.appearance", "reduced-motion") => {
            if let Value::U32(level) = inner {
                portal.portal_reduced_motion = Some(*level == 1);
            }
        }
        ("org.gnome.desktop.interface", "high-contrast") => {
            if let Value::Bool(on) = inner {
                portal.gnome_high_contrast = Some(*on);
            }
        }
        ("org.gnome.desktop.interface", "enable-animations") => {
            if let Value::Bool(on) = inner {
                portal.gnome_animations = Some(*on);
            }
        }
        ("org.gnome.desktop.interface", "text-scaling-factor") => {
            if let Value::F64(factor) = inner {
                portal.text_scale = portal_text_scale(*factor);
            }
        }
        _ => {}
    }
}

fn read_portal_setting(bus: &Connection, namespace: &str, key: &str) -> Option<OwnedValue> {
    let reply = bus
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &(namespace, key),
        )
        .or_else(|_| {
            bus.call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "Read",
                &(namespace, key),
            )
        })
        .ok()?;
    reply.body().deserialize::<OwnedValue>().ok()
}

fn read_portal_network(bus: &Connection) -> Option<u8> {
    let available = bus
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.NetworkMonitor"),
            "GetAvailable",
            &(),
        )
        .ok()?
        .body()
        .deserialize::<bool>()
        .ok()?;
    let connectivity = bus
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.NetworkMonitor"),
            "GetConnectivity",
            &(),
        )
        .ok()?
        .body()
        .deserialize::<u32>()
        .ok()?;
    Some(portal_connectivity(available, connectivity))
}

fn session_loop(shared: Arc<Shared>) {
    let Ok(bus) = Connection::session() else {
        tracing::debug!("no session D-Bus for portal settings or network monitor");
        return;
    };

    // Initial reads off the UI thread.
    let initial_keys = [
        ("org.freedesktop.appearance", "contrast"),
        ("org.freedesktop.appearance", "reduced-motion"),
        ("org.gnome.desktop.interface", "high-contrast"),
        ("org.gnome.desktop.interface", "enable-animations"),
        ("org.gnome.desktop.interface", "text-scaling-factor"),
    ];
    let mut initial = Vec::new();
    for (ns, key) in initial_keys {
        if let Some(value) = read_portal_setting(&bus, ns, key) {
            initial.push((ns, key, value));
        }
    }
    if !initial.is_empty() {
        shared.update_settings(|portal| {
            for (ns, key, value) in &initial {
                let val: &Value<'_> = value;
                apply_portal_key(portal, ns, key, val);
            }
        });
    }

    if let Some(net) = read_portal_network(&bus) {
        shared.portal_network.store(true, Ordering::Relaxed);
        shared.network.store(net, Ordering::Relaxed);
    }

    if let Ok(dbus) = DBusProxy::new(&bus) {
        for (iface, member) in [
            ("org.freedesktop.portal.Settings", "SettingChanged"),
            ("org.freedesktop.portal.NetworkMonitor", "changed"),
        ] {
            if let Ok(rule) = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(iface)
                .and_then(|b| b.member(member))
                .map(|b| b.build())
            {
                let _ = dbus.add_match_rule(rule);
            }
        }
    }

    let messages = MessageIterator::from(bus.clone());
    for message in messages.flatten() {
        let header = message.header();
        let iface = header.interface().map(|i| i.as_str());
        let member = header.member().map(|m| m.as_str());
        match (iface, member) {
            (Some("org.freedesktop.portal.Settings"), Some("SettingChanged")) => {
                if let Ok((ns, key, value)) =
                    message.body().deserialize::<(String, String, OwnedValue)>()
                {
                    shared.update_settings(|portal| {
                        let val: &Value<'_> = &value;
                        apply_portal_key(portal, &ns, &key, val);
                    });
                }
            }
            (Some("org.freedesktop.portal.NetworkMonitor"), Some("changed")) => {
                if let Some(net) = read_portal_network(&bus) {
                    shared.portal_network.store(true, Ordering::Relaxed);
                    shared.network_is(net);
                }
            }
            _ => {}
        }
    }
}

fn read_power_profile(bus: &Connection) -> Option<bool> {
    for (service, path) in POWER_PROFILES {
        let reply = bus.call_method(
            Some(service),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(service, "ActiveProfile"),
        );
        if let Ok(reply) = reply
            && let Ok(value) = reply.body().deserialize::<OwnedValue>()
            && let Value::Str(profile) = unwrap_variant(&value)
        {
            return Some(power_profile_saving_battery(profile.as_str()));
        }
    }
    None
}

fn read_nm_state(bus: &Connection) -> Option<u8> {
    let reply = bus
        .call_method(
            Some("org.freedesktop.NetworkManager"),
            "/org/freedesktop/NetworkManager",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.NetworkManager", "State"),
        )
        .ok()?;
    let value = reply.body().deserialize::<OwnedValue>().ok()?;
    let Value::U32(state) = unwrap_variant(&value) else {
        return None;
    };
    Some(nm_state(*state))
}

fn acquire_shutdown_inhibitor(bus: &Connection) -> Option<OwnedFd> {
    let reply = bus
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &(
                "shutdown",
                "snob",
                "Saving snob state before shutdown",
                "delay",
            ),
        )
        .ok()?;
    reply.body().deserialize::<OwnedFd>().ok()
}

fn system_loop(shared: Arc<Shared>) {
    let Ok(bus) = Connection::system() else {
        tracing::debug!("no system D-Bus for logind, power profiles, or NetworkManager");
        return;
    };

    if let Some(saving) = read_power_profile(&bus) {
        shared.update_settings(|portal| portal.saving_battery = saving);
    }

    if !shared.portal_network.load(Ordering::Relaxed)
        && let Some(net) = read_nm_state(&bus)
    {
        shared.network.store(net, Ordering::Relaxed);
    }

    *lock(&shared.inhibitor) = acquire_shutdown_inhibitor(&bus);

    if let Ok(dbus) = DBusProxy::new(&bus) {
        let rules = [
            (
                "org.freedesktop.login1.Manager",
                "PrepareForShutdown",
                "/org/freedesktop/login1",
            ),
            (
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                "/org/freedesktop/UPower/PowerProfiles",
            ),
            (
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                "/net/hadess/PowerProfiles",
            ),
            (
                "org.freedesktop.NetworkManager",
                "StateChanged",
                "/org/freedesktop/NetworkManager",
            ),
        ];
        for (iface, member, path) in rules {
            if let Ok(rule) = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(iface)
                .and_then(|b| b.member(member))
                .and_then(|b| b.path(path))
                .map(|b| b.build())
            {
                let _ = dbus.add_match_rule(rule);
            }
        }
    }

    let messages = MessageIterator::from(bus.clone());
    for message in messages.flatten() {
        let header = message.header();
        let iface = header.interface().map(|i| i.as_str());
        let member = header.member().map(|m| m.as_str());
        match (iface, member) {
            (Some("org.freedesktop.login1.Manager"), Some("PrepareForShutdown")) => {
                if let Ok(going_down) = message.body().deserialize::<bool>() {
                    if going_down {
                        shared.say(Event::ShuttingDown);
                        // Give the UI thread a brief grace window to acquire
                        // `hold_shutdown`, then hold logind's delay inhibitor
                        // until all holds release or `PATIENCE` expires.
                        let deadline = Instant::now() + PATIENCE;
                        let grace_until = Instant::now() + ACQUIRE_GRACE;
                        let mut holds = lock(&shared.holds);
                        while *holds == 0 {
                            let left = grace_until.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            let (guard, _) = shared
                                .released
                                .wait_timeout(holds, left.min(Duration::from_millis(20)))
                                .unwrap_or_else(|e| (e.into_inner().0, e.into_inner().1));
                            holds = guard;
                        }
                        while *holds > 0 {
                            let left = deadline.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                break;
                            }
                            let (guard, _) = shared
                                .released
                                .wait_timeout(holds, left)
                                .unwrap_or_else(|e| (e.into_inner().0, e.into_inner().1));
                            holds = guard;
                        }
                        drop(holds);
                        // Releasing the inhibitor FD lets logind proceed.
                        *lock(&shared.inhibitor) = None;
                    } else {
                        // Shutdown was canceled: re-arm the delay inhibitor.
                        let mut guard = lock(&shared.inhibitor);
                        if guard.is_none() {
                            *guard = acquire_shutdown_inhibitor(&bus);
                        }
                    }
                }
            }
            (Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged")) => {
                if let Ok((_changed_iface, props, _invalidated)) =
                    message
                        .body()
                        .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                    && let Some(active) = props.get("ActiveProfile")
                    && let Value::Str(profile) = unwrap_variant(active)
                {
                    let saving = power_profile_saving_battery(profile.as_str());
                    shared.update_settings(|portal| portal.saving_battery = saving);
                }
            }
            (Some("org.freedesktop.NetworkManager"), Some("StateChanged")) => {
                if !shared.portal_network.load(Ordering::Relaxed)
                    && let Ok(state) = message.body().deserialize::<u32>()
                {
                    shared.network_is(nm_state(state));
                }
            }
            _ => {}
        }
    }
}
