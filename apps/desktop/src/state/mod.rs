//! What the app knows, apart from how it draws it: which screen is shown and
//! why ([`flow`]), the frame's shape and its way between them ([`frame`]),
//! what the top band says ([`status`]), what a pasted session ID is
//! ([`paste`]), what the command palette offers ([`commands`]), what the
//! settings hold and which of it a search shows ([`settings`]), what they
//! say of what is kept ([`storage`]), of a newer version ([`updates`]) and
//! of snob and whose work it carries ([`about`]), what is remembered between runs
//! ([`prefs`]), when the app rests ([`rest`]), the automations section:
//! its introduction, its list and its editor's canvas ([`automations`]),
//! the automation the editor holds ([`editing`]), its panel of steps
//! ([`shelf`]), what its dialogs turn what is typed into ([`steps`]) and a
//! schedule as its dialog chooses it ([`schedule`]),
//! how a profile page is laid out and what it reads without asking
//! ([`profile`]), what a list of followers asks for and copies
//! ([`people`]), a scan's button, question, progress and end ([`scan`]),
//! the filters of its results ([`filters`]) and its row on Home
//! ([`home`]), how wide a panel at a view's right is ([`panel`]), how
//! often the window is drawn while something moves ([`frames`]), how slow
//! decoration is paced ([`pace`]), how a
//! control answers the pointer ([`touch`]), what the band shows of the
//! pictures that go under it ([`glow`]) and the glass of a dialog of those
//! under it ([`frost`]), the story viewer's cards, time and
//! carousel ([`stories`]), the post viewer's item, comments and layout
//! ([`post`]), what the recorder is told of it
//! ([`telemetry`]), and what the system's notifications tell of the
//! automations' runs ([`notices`]).
//! No window, no clock and no network in any of it.

pub mod about;
pub mod automations;
pub mod away;
pub mod commands;
pub mod comments;
pub mod editing;
pub mod filters;
pub mod flow;
pub mod frame;
pub mod frames;
pub mod frost;
pub mod glow;
pub mod greeting;
pub mod home;
pub mod notices;
pub mod pace;
pub mod panel;
pub mod paste;
pub mod people;
pub mod pictures;
pub mod post;
pub mod prefs;
pub mod profile;
pub mod reels;
pub mod rest;
pub mod scan;
pub mod schedule;
pub mod settings;
pub mod shelf;
pub mod status;
pub mod steps;
pub mod storage;
pub mod stories;
pub mod telemetry;
pub mod touch;
pub mod updates;
