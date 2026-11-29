//! The mail UI's parts. Each takes its data from the mail model (the engine's projections) and
//! the kit, sends events through its [`Host`](crate::host::Host), and knows nothing about which
//! layout arranges it.

pub mod accounts;
pub mod actions;
pub mod bar;
pub mod commands;
pub mod compose;
pub mod keycap;
pub mod list;
pub mod mark;
pub mod notice;
pub mod opencode;
pub mod rows;
pub mod remote;
pub mod servers;
pub mod settings;
pub mod sidebar;
pub mod thread;
