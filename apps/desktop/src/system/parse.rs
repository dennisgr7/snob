//! Pure cross-platform mapping and parsing for OS signals so every platform's
//! network, accessibility, power-profile, and autostart state logic is
//! compiled and unit-tested on every target.

// Each helper is called by its target platform's module and tested on all OSes.
#![allow(dead_code)]

/// Network state values shared across platform listeners.
pub(crate) const NOT_SAID: u8 = 0;
pub(crate) const ONLINE: u8 = 1;
pub(crate) const OFFLINE: u8 = 2;

/// Converts an atomic network state back into [`super::System::online`].
pub(crate) fn online_from(state: u8) -> Option<bool> {
    match state {
        ONLINE => Some(true),
        OFFLINE => Some(false),
        _ => None,
    }
}

/// Maps `org.freedesktop.portal.NetworkMonitor` `GetAvailable` +
/// `GetConnectivity` values into [`NOT_SAID`] / [`ONLINE`] / [`OFFLINE`].
///
/// Matches Windows' proxy-safe rule: only no network (`!available` or `1`
/// local-loopback only) counts as offline; `2` (limited LAN) stays `NOT_SAID`
/// so corporate proxies or VPNs that block connectivity checks are not marked
/// offline; `3` (captive portal) and `4` (full) count as online.
pub(crate) fn portal_connectivity(available: bool, connectivity: u32) -> u8 {
    if !available || connectivity == 1 {
        OFFLINE
    } else if connectivity == 3 || connectivity == 4 {
        ONLINE
    } else {
        NOT_SAID
    }
}

/// Maps `org.freedesktop.NetworkManager` `State` (`NMState`) values into
/// [`NOT_SAID`] / [`ONLINE`] / [`OFFLINE`].
///
/// `10` (`NM_STATE_ASLEEP`) and `20` (`NM_STATE_DISCONNECTED`) are offline;
/// `70` (`NM_STATE_CONNECTED_GLOBAL`) is online; `50` (local) / `60` (site)
/// and transient states remain `NOT_SAID` for proxy-safe behavior.
pub(crate) fn nm_state(state: u32) -> u8 {
    match state {
        10 | 20 => OFFLINE,
        70 => ONLINE,
        _ => NOT_SAID,
    }
}

/// Maps macOS `Network.framework` `nw_path_status_t` values into
/// [`NOT_SAID`] / [`ONLINE`] / [`OFFLINE`].
///
/// `1` (`nw_path_status_satisfied`) is online; `2` (`nw_path_status_unsatisfied`)
/// is offline; `0` (`invalid`) and `3` (`satisfiable`, e.g. on-demand VPN)
/// stay `NOT_SAID`.
pub(crate) fn nw_path_status(status: i32) -> u8 {
    match status {
        1 => ONLINE,
        2 => OFFLINE,
        _ => NOT_SAID,
    }
}

/// Clamps a GNOME/portal `text-scaling-factor` (`f64`) into the app's supported
/// range, matching Windows' `TextScaleFactor` ceiling of 2.25.
pub(crate) fn portal_text_scale(factor: f64) -> Option<f32> {
    if !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    Some((factor as f32).clamp(1.0, 2.25))
}

/// Whether a Linux `PowerProfiles` `ActiveProfile` name indicates battery saver.
pub(crate) fn power_profile_saving_battery(profile: &str) -> bool {
    profile == "power-saver"
}

/// Whether `launchctl print-disabled gui/<uid>` output marks `label` as
/// disabled (System Settings -> Login Items off).
///
/// Handles both modern macOS Ventura+ (`"label" => disabled`) and older macOS
/// (`"label" => true`).
pub(crate) fn launchd_disabled(output: &str, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    for line in output.lines() {
        let Some((lhs, rhs)) = line.split_once("=>") else {
            continue;
        };
        if lhs.trim() != quoted {
            continue;
        }
        let state = rhs.trim().trim_end_matches(',').trim();
        return state.eq_ignore_ascii_case("disabled") || state.eq_ignore_ascii_case("true");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_portal_connectivity_keeps_proxy_safe_semantics() {
        assert_eq!(portal_connectivity(false, 4), OFFLINE);
        assert_eq!(portal_connectivity(true, 1), OFFLINE);
        assert_eq!(portal_connectivity(true, 2), NOT_SAID);
        assert_eq!(portal_connectivity(true, 3), ONLINE);
        assert_eq!(portal_connectivity(true, 4), ONLINE);
        assert_eq!(portal_connectivity(true, 99), NOT_SAID);
    }

    #[test]
    fn network_manager_states_keep_proxy_safe_semantics() {
        assert_eq!(nm_state(10), OFFLINE);
        assert_eq!(nm_state(20), OFFLINE);
        assert_eq!(nm_state(50), NOT_SAID);
        assert_eq!(nm_state(60), NOT_SAID);
        assert_eq!(nm_state(70), ONLINE);
        assert_eq!(nm_state(0), NOT_SAID);
    }

    #[test]
    fn macos_nw_path_status_maps_cleanly() {
        assert_eq!(nw_path_status(0), NOT_SAID);
        assert_eq!(nw_path_status(1), ONLINE);
        assert_eq!(nw_path_status(2), OFFLINE);
        assert_eq!(nw_path_status(3), NOT_SAID);
        assert_eq!(online_from(ONLINE), Some(true));
        assert_eq!(online_from(OFFLINE), Some(false));
        assert_eq!(online_from(NOT_SAID), None);
    }

    #[test]
    fn portal_text_scale_and_power_profiles_parse_safely() {
        assert_eq!(portal_text_scale(1.25), Some(1.25));
        assert_eq!(portal_text_scale(0.5), Some(1.0));
        assert_eq!(portal_text_scale(3.0), Some(2.25));
        assert_eq!(portal_text_scale(0.0), None);
        assert_eq!(portal_text_scale(f64::NAN), None);

        assert!(power_profile_saving_battery("power-saver"));
        assert!(!power_profile_saving_battery("balanced"));
        assert!(!power_profile_saving_battery("performance"));
    }

    #[test]
    fn launchd_disabled_recognizes_modern_and_legacy_formats() {
        let modern = r#"disabled services = {
            "com.apple.Siri.agent" => disabled
            "dev.dennisgr7.snob" => disabled
        }"#;
        assert!(launchd_disabled(modern, "dev.dennisgr7.snob"));

        let enabled = r#"disabled services = {
            "dev.dennisgr7.snob" => enabled
        }"#;
        assert!(!launchd_disabled(enabled, "dev.dennisgr7.snob"));

        let legacy = r#"disabled services = {
            "dev.dennisgr7.snob" => true
        }"#;
        assert!(launchd_disabled(legacy, "dev.dennisgr7.snob"));

        let legacy_on = r#"disabled services = {
            "dev.dennisgr7.snob" => false
        }"#;
        assert!(!launchd_disabled(legacy_on, "dev.dennisgr7.snob"));

        assert!(!launchd_disabled(
            "disabled services = {}",
            "dev.dennisgr7.snob"
        ));
    }
}
