#![allow(dead_code)]

pub(crate) const NOT_SAID: u8 = 0;
pub(crate) const ONLINE: u8 = 1;
pub(crate) const OFFLINE: u8 = 2;

pub(crate) fn online_from(state: u8) -> Option<bool> {
    match state {
        ONLINE => Some(true),
        OFFLINE => Some(false),
        _ => None,
    }
}

pub(crate) fn portal_connectivity(available: bool, connectivity: u32) -> u8 {
    if !available || connectivity == 1 {
        OFFLINE
    } else if connectivity == 3 || connectivity == 4 {
        ONLINE
    } else {
        NOT_SAID
    }
}

pub(crate) fn nm_state(state: u32) -> u8 {
    match state {
        10 | 20 => OFFLINE,
        70 => ONLINE,
        _ => NOT_SAID,
    }
}

pub(crate) fn nw_path_status(status: i32) -> u8 {
    match status {
        1 => ONLINE,
        2 => OFFLINE,
        _ => NOT_SAID,
    }
}

pub(crate) fn portal_text_scale(factor: f64) -> Option<f32> {
    if !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    Some((factor as f32).clamp(1.0, 2.25))
}

pub(crate) fn power_profile_saving_battery(profile: &str) -> bool {
    profile == "power-saver"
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
}
