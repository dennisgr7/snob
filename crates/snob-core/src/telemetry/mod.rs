mod anon;
mod closed;
mod event;
pub mod export;
pub mod keys;
mod machine;
mod names;
#[cfg(any(test, feature = "samples"))]
pub mod samples;
pub mod skeleton;
pub mod summary;
#[cfg(test)]
mod tests;

pub use anon::Anonymous;
pub use event::*;
pub use keys::{KEYS, Key};
pub use machine::*;
pub use names::*;
pub use skeleton::{Field, Kind, ShapeId, Skeleton};
pub use summary::{Summary, merge, summarize};

pub const VOCABULARY: &[(&str, &[&str])] = &[
    ("Case", Case::TOKENS),
    ("Op", Op::TOKENS),
    ("ErrorClass", ErrorClass::TOKENS),
    ("CliCommand", CliCommand::TOKENS),
    ("CliFlag", CliFlag::TOKENS),
    ("McpTool", McpTool::TOKENS),
    ("McpArg", McpArg::TOKENS),
    ("Screen", Screen::TOKENS),
    ("FlowEvent", FlowEvent::TOKENS),
    ("AppAction", AppAction::TOKENS),
    ("EventKind", EventKind::TOKENS),
    ("Grade", Grade::TOKENS),
    ("Front", Front::TOKENS),
    ("Role", Role::TOKENS),
    ("By", By::TOKENS),
    ("About", About::TOKENS),
    ("Reaction", Reaction::TOKENS),
    ("Via", Via::TOKENS),
    ("BodyKind", BodyKind::TOKENS),
    ("WaitWhy", WaitWhy::TOKENS),
    ("FetchPurpose", FetchPurpose::TOKENS),
    ("BrowserEvent", BrowserEvent::TOKENS),
    ("BrowserKind", BrowserKind::TOKENS),
    ("FfmpegEvent", FfmpegEvent::TOKENS),
    ("JobEvent", JobEvent::TOKENS),
    ("MonitorEvent", MonitorEvent::TOKENS),
    ("UpdateEvent", UpdateEvent::TOKENS),
    ("McpTransport", McpTransport::TOKENS),
    ("ToolOutcome", ToolOutcome::TOKENS),
    ("YesVia", YesVia::TOKENS),
    ("YesAnswer", YesAnswer::TOKENS),
    ("McpLimit", McpLimit::TOKENS),
    ("How", How::TOKENS),
    ("WindowEvent", WindowEvent::TOKENS),
    ("FrameLabel", FrameLabel::TOKENS),
    ("GpuVendor", GpuVendor::TOKENS),
    ("ReelEvent", ReelEvent::TOKENS),
    ("StartKind", StartKind::TOKENS),
    ("ReelEnd", ReelEnd::TOKENS),
    ("PlayerProblem", PlayerProblem::TOKENS),
    ("OfferAfter", OfferAfter::TOKENS),
    ("OfferAnswer", OfferAnswer::TOKENS),
    ("Depth", Depth::TOKENS),
    ("Os", Os::TOKENS),
    ("Distro", Distro::TOKENS),
    ("Arch", Arch::TOKENS),
    ("Seat", Seat::TOKENS),
    ("Ram", Ram::TOKENS),
    ("Kind", Kind::TOKENS),
];
