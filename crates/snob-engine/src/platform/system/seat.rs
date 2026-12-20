#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ssh {
    pub server: Option<(String, u16)>,
    pub user: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Seen,
    Elsewhere,
    Nowhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub ssh: Option<Ssh>,
    pub window: Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Unix,
    Desktop,
}

impl System {
    pub fn here() -> Self {
        if cfg!(any(target_os = "macos", windows)) {
            Self::Desktop
        } else {
            Self::Unix
        }
    }
}

impl Seat {
    pub fn from_env(var: impl Fn(&str) -> Option<String>, system: System) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.trim().is_empty());
        let ssh = (set("SSH_CONNECTION").is_some()
            || set("SSH_CLIENT").is_some()
            || set("SSH_TTY").is_some())
        .then(|| Ssh {
            server: set("SSH_CONNECTION").as_deref().and_then(server_end),
            user: set("USER")
                .or_else(|| set("LOGNAME"))
                .or_else(|| set("USERNAME")),
        });
        let window = match system {
            System::Unix if set("DISPLAY").is_some() || set("WAYLAND_DISPLAY").is_some() => {
                Window::Seen
            }
            System::Unix => Window::Nowhere,
            System::Desktop if ssh.is_some() => Window::Elsewhere,
            System::Desktop => Window::Seen,
        };
        Self { ssh, window }
    }

    pub fn here() -> &'static Self {
        static HERE: std::sync::OnceLock<Seat> = std::sync::OnceLock::new();
        HERE.get_or_init(|| Self::from_env(|name| std::env::var(name).ok(), System::here()))
    }

    pub fn prefers_remote(&self) -> bool {
        self.window != Window::Seen
    }
}

fn server_end(connection: &str) -> Option<(String, u16)> {
    let parts: Vec<&str> = connection.split_whitespace().collect();
    let [_, _, address, port] = parts.as_slice() else {
        return None;
    };
    Some((address.to_string(), port.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seat(vars: &[(&str, &str)], system: System) -> Seat {
        Seat::from_env(
            |name| {
                vars.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| v.to_string())
            },
            system,
        )
    }

    #[test]
    fn ssh_to_a_machine_with_no_display() {
        let found = seat(
            &[
                ("SSH_CONNECTION", "192.168.1.20 52344 192.168.1.50 22"),
                ("SSH_TTY", "/dev/pts/0"),
                ("USER", "someone"),
            ],
            System::Unix,
        );
        assert_eq!(found.window, Window::Nowhere);
        assert!(found.prefers_remote());
        let ssh = found.ssh.expect("an SSH session");
        assert_eq!(ssh.server, Some(("192.168.1.50".to_string(), 22)));
        assert_eq!(ssh.user.as_deref(), Some("someone"));
    }

    #[test]
    fn forwarded_x11_is_a_window_that_is_seen() {
        let found = seat(
            &[
                ("SSH_CONNECTION", "10.0.0.2 40000 10.0.0.1 2222"),
                ("DISPLAY", "localhost:10.0"),
            ],
            System::Unix,
        );
        assert_eq!(found.window, Window::Seen);
        assert!(!found.prefers_remote());
        assert_eq!(
            found.ssh.and_then(|s| s.server),
            Some(("10.0.0.1".to_string(), 2222))
        );
    }

    #[test]
    fn a_desktop_session_is_not_remote() {
        let found = seat(&[("WAYLAND_DISPLAY", "wayland-0")], System::Unix);
        assert_eq!(found.ssh, None);
        assert_eq!(found.window, Window::Seen);
        assert_eq!(seat(&[], System::Desktop).window, Window::Seen);
    }

    #[test]
    fn a_console_with_no_display_has_nowhere_for_a_window() {
        let found = seat(&[("DISPLAY", "  ")], System::Unix);
        assert_eq!(found.ssh, None);
        assert_eq!(found.window, Window::Nowhere);
    }

    #[test]
    fn a_desktop_reached_over_ssh_shows_the_window_elsewhere() {
        let found = seat(
            &[("SSH_CLIENT", "fe80::1 50000 22"), ("USERNAME", "someone")],
            System::Desktop,
        );
        assert_eq!(found.window, Window::Elsewhere);
        assert!(found.prefers_remote());
        let ssh = found.ssh.expect("an SSH session");
        assert_eq!(ssh.server, None, "SSH_CLIENT does not name the server");
        assert_eq!(ssh.user.as_deref(), Some("someone"));
    }

    #[test]
    fn the_server_end_is_read_whatever_the_address() {
        assert_eq!(
            server_end("2001:db8::2 50000 2001:db8::1 22"),
            Some(("2001:db8::1".to_string(), 22))
        );
        assert_eq!(server_end("only three parts"), None);
        assert_eq!(server_end("a 1 b not-a-port"), None);
    }
}
