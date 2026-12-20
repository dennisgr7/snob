use gpui_kit::App;
#[cfg(feature = "testing")]
use gpui_kit::Global;
use jiff::civil::DateTime;
use snob_core::Epoch;

pub fn of(cx: &App) -> Epoch {
    #[cfg(feature = "testing")]
    if let Some(fixed) = cx.try_global::<FixedNow>() {
        return fixed.0;
    }
    let _ = cx;
    snob_core::clock::now()
}

pub fn steady(cx: &App) -> Epoch {
    #[cfg(feature = "testing")]
    if !is_fixed(cx) {
        return Epoch::new(1_790_000_000);
    }
    of(cx)
}

pub fn on_the_clock(at: Epoch) -> DateTime {
    let Ok(at) = jiff::Timestamp::from_second(at.get()) else {
        return jiff::civil::date(1970, 1, 1).to_datetime(jiff::civil::Time::midnight());
    };
    #[cfg(feature = "testing")]
    let zone = jiff::tz::TimeZone::UTC;
    #[cfg(not(feature = "testing"))]
    let zone = jiff::tz::TimeZone::system();
    zone.to_datetime(at)
}

pub fn is_fixed(cx: &App) -> bool {
    #[cfg(feature = "testing")]
    if cx.has_global::<FixedNow>() {
        return true;
    }
    let _ = cx;
    false
}

#[cfg(feature = "testing")]
struct FixedNow(Epoch);

#[cfg(feature = "testing")]
impl Global for FixedNow {}

#[cfg(feature = "testing")]
pub fn fix_now(at: Epoch, cx: &mut App) {
    cx.set_global(FixedNow(at));
}
