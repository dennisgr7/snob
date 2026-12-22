use std::time::{Duration, Instant};

pub const PACED: Duration = Duration::from_millis(33);

pub fn delay(every: Duration, refresh: Option<Duration>) -> Duration {
    match refresh {
        Some(refresh) if !refresh.is_zero() && refresh < every => {
            every.saturating_sub(refresh / 2).max(refresh)
        }
        _ => every,
    }
}

const LOST: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ambient {
    Still,
    Paced,
    Full,
}

pub fn ambient(seen: bool, saving: bool, plugged_in: bool) -> Ambient {
    match (seen && !saving, plugged_in) {
        (false, _) => Ambient::Still,
        (true, false) => Ambient::Paced,
        (true, true) => Ambient::Full,
    }
}

#[derive(Debug, Default)]
pub struct Paced {
    pending: Vec<(u64, Instant)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fired {
    Draw,
    Wait(Duration),
    Gone,
}

impl Paced {
    pub fn ask(&mut self, window: u64, at: Instant) -> bool {
        match self.pending.iter_mut().find(|(each, _)| *each == window) {
            Some((_, asked)) => {
                let lost = at.saturating_duration_since(*asked) >= LOST;
                *asked = (*asked).max(at);
                lost
            }
            None => {
                self.pending.push((window, at));
                true
            }
        }
    }

    pub fn fired(&mut self, window: u64, at: Instant, delay: Duration) -> Fired {
        let Some(found) = self.pending.iter().position(|(each, _)| *each == window) else {
            return Fired::Gone;
        };
        let due = self.pending[found].1 + delay;
        if at >= due {
            self.pending.swap_remove(found);
            Fired::Draw
        } else {
            Fired::Wait(due - at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn what_moves_by_itself_stops_unseen_or_saving_and_takes_every_refresh_only_plugged_in() {
        assert_eq!(ambient(false, false, true), Ambient::Still);
        assert_eq!(ambient(true, true, true), Ambient::Still);
        assert_eq!(ambient(true, false, false), Ambient::Paced);
        assert_eq!(ambient(true, false, true), Ambient::Full);
    }

    #[test]
    fn a_paced_frame_lands_on_the_refresh_nearest_its_interval() {
        assert_eq!(delay(PACED, None), PACED);
        let at_60 = Duration::from_secs_f64(1.0 / 60.0);
        let wait = delay(PACED, Some(at_60));
        assert!(wait > MS(24) && wait < MS(25), "{wait:?}");
        assert_eq!((wait.as_secs_f64() / at_60.as_secs_f64()).ceil(), 2.0);
        let at_164 = Duration::from_secs_f64(1.0 / 164.0);
        let wait = delay(PACED, Some(at_164));
        assert!(wait > MS(29) && wait < MS(31), "{wait:?}");
        for slow in [Duration::from_secs_f64(1.0 / 30.0), MS(50)] {
            assert_eq!(delay(PACED, Some(slow)), PACED);
        }
        assert_eq!(delay(PACED, Some(Duration::ZERO)), PACED);
    }

    #[test]
    fn a_second_ask_while_one_is_pending_looks_at_no_more_refreshes() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(!paced.ask(1, start + MS(5)));
        assert_eq!(paced.fired(1, start + MS(40), PACED), Fired::Draw);
        assert_eq!(paced.fired(1, start + MS(41), PACED), Fired::Gone);
        assert!(paced.ask(1, start + MS(41)), "drawn, it is asked anew");
    }

    #[test]
    fn a_frame_never_looked_at_again_is_asked_anew() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(!paced.ask(1, start + MS(900)));
        assert!(paced.ask(1, start + MS(1900)));
    }

    #[test]
    fn at_60_hz_every_second_refresh_draws() {
        let refresh = Duration::from_secs_f64(1.0 / 60.0);
        let wait = delay(PACED, Some(refresh));
        let mut paced = Paced::default();
        let start = Instant::now();
        let mut drawn = Vec::new();
        paced.ask(1, start);
        for at in 1..=60 {
            let now = start + refresh * at;
            if paced.fired(1, now, wait) == Fired::Draw {
                drawn.push(at);
                paced.ask(1, now);
            }
        }
        assert_eq!(drawn, (1..=30).map(|at| at * 2).collect::<Vec<_>>());
    }

    #[test]
    fn a_frame_drawn_meanwhile_pushes_the_paced_one_back() {
        let mut paced = Paced::default();
        let start = Instant::now();
        paced.ask(1, start);
        paced.ask(1, start + MS(20));
        assert_eq!(paced.fired(1, start + MS(33), PACED), Fired::Wait(MS(20)));
        assert_eq!(paced.fired(1, start + MS(53), PACED), Fired::Draw);
        paced.ask(1, start + MS(60));
        paced.ask(1, start + MS(55));
        assert_eq!(paced.fired(1, start + MS(93), PACED), Fired::Draw);
    }

    #[test]
    fn each_window_has_its_own_pending_frame() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(paced.ask(2, start + MS(10)));
        assert_eq!(paced.fired(1, start + MS(33), PACED), Fired::Draw);
        assert_eq!(paced.fired(2, start + MS(33), PACED), Fired::Wait(MS(10)));
        assert!(paced.ask(1, start + MS(34)));
        assert!(!paced.ask(2, start + MS(34)));
    }
}
