pub const RIPPLES: usize = 3;
pub const EVERY: f32 = 5.4;
pub const SMALLEST: f32 = 72.0;
pub const LARGEST: f32 = 640.0;
const STILL: [f32; RIPPLES] = [0.18, 0.42, 0.66];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ripple {
    pub size: f32,
    pub ink: f32,
}

fn at(through: f32) -> Ripple {
    let eased = crate::theme::motion::ease_out_quad(through);
    let fading = (1.0 - through).powi(2);
    let arriving = (through / 0.12).min(1.0);
    Ripple {
        size: SMALLEST + (LARGEST - SMALLEST) * eased,
        ink: fading * arriving,
    }
}

pub fn ripples(seconds: f32, moving: bool) -> [Ripple; RIPPLES] {
    std::array::from_fn(|n| {
        if moving {
            let offset = n as f32 / RIPPLES as f32;
            at((seconds / EVERY + offset).rem_euclid(1.0))
        } else {
            at(STILL[n])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ripple_grows_from_the_middle_and_fades_as_it_goes() {
        let born = at(0.0);
        let late = at(0.9);
        assert_eq!(born.size, SMALLEST);
        assert_eq!(born.ink, 0.0);
        assert!(late.size > at(0.5).size);
        assert!(late.ink < at(0.3).ink);
        assert!(at(0.999).ink < 0.001);
    }

    #[test]
    fn the_ripples_are_spread_over_one_beat_and_come_round_again() {
        let now = ripples(1.0, true);
        let later = ripples(1.0 + EVERY, true);
        for (a, b) in now.iter().zip(later) {
            assert!((a.size - b.size).abs() < 0.01);
        }
        assert!(now[0].size != now[1].size && now[1].size != now[2].size);
    }

    #[test]
    fn without_motion_the_ripples_stand_still() {
        assert_eq!(ripples(0.0, false), ripples(42.0, false));
        assert!(ripples(0.0, false).iter().all(|ripple| ripple.ink > 0.0));
    }
}
