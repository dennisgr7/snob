use std::time::Duration;

use snob_core::EpochMs;

pub const MARGIN: Duration = Duration::from_secs(60);

pub fn now() -> Duration {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

        let mut hundreds_of_nanoseconds = 0u64;
        // SAFETY: the pointer is to a local the call writes one value into.
        let read = unsafe { QueryUnbiasedInterruptTime(&mut hundreds_of_nanoseconds) };
        if read != 0 {
            return Duration::from_nanos(hundreds_of_nanoseconds.saturating_mul(100));
        }
        Duration::ZERO
    }
    #[cfg(not(windows))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Asleep {
    wall: EpochMs,
    awake: Duration,
}

impl Asleep {
    pub fn new(wall: EpochMs, awake: Duration) -> Self {
        Self { wall, awake }
    }

    pub fn check(&mut self, wall: EpochMs, awake: Duration) -> Option<Duration> {
        let on_the_wall = wall - self.wall;
        let awake_for = awake.saturating_sub(self.awake);
        *self = Self::new(wall, awake);
        let on_the_wall = Duration::from_millis(u64::try_from(on_the_wall).ok()?);
        on_the_wall
            .checked_sub(awake_for)
            .filter(|slept| *slept >= MARGIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_700_000_000_000;

    fn at(wall_ms: i64, awake_s: u64) -> (EpochMs, Duration) {
        (EpochMs::new(START + wall_ms), Duration::from_secs(awake_s))
    }

    #[test]
    fn a_machine_that_stayed_awake_did_not_sleep() {
        let (wall, awake) = at(0, 100);
        let mut asleep = Asleep::new(wall, awake);
        let (wall, awake) = at(3_600_000, 3_700);
        assert_eq!(asleep.check(wall, awake), None, "an hour each");
    }

    #[test]
    fn the_wall_running_ahead_is_the_time_asleep() {
        let (wall, awake) = at(0, 100);
        let mut asleep = Asleep::new(wall, awake);
        let (wall, awake) = at(8 * 3_600_000 + 10_000, 110);
        assert_eq!(
            asleep.check(wall, awake),
            Some(Duration::from_secs(8 * 3_600))
        );
        let (wall, awake) = at(8 * 3_600_000 + 20_000, 120);
        assert_eq!(asleep.check(wall, awake), None, "reported once");
    }

    #[test]
    fn a_small_correction_is_not_a_sleep() {
        let (wall, awake) = at(0, 100);
        let mut asleep = Asleep::new(wall, awake);
        let (wall, awake) = at(30_000, 100);
        assert_eq!(asleep.check(wall, awake), None, "under the margin");
    }

    #[test]
    fn a_clock_set_back_is_not_a_sleep() {
        let (wall, awake) = at(0, 100);
        let mut asleep = Asleep::new(wall, awake);
        let (wall, awake) = at(-3_600_000, 160);
        assert_eq!(asleep.check(wall, awake), None);
    }
}
