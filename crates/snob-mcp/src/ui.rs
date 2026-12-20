pub(crate) use snob_engine::foundations::host::{info, warn};

macro_rules! say {
    ($($arg:tt)*) => {
        snob_engine::platform::files::say_line(format_args!($($arg)*))
    };
}
pub(crate) use say;
