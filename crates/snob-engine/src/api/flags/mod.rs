pub mod change;
pub mod list;

pub use change::FlagChange;
pub use list::Flags;

const THE_APP_FOLLOWS_THEM: &str = "the app follows the flags (`Engine::flags`) and offers no \
                                    page of them: they are seen and changed on the command line";
