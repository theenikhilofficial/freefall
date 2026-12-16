//! Shared core of the WindowsFall (Windows) and Freefall (Linux) clients.
//!
//! Everything here is OS-neutral and runs on any machine: the wire protocol,
//! the session, the command grammar and event planning, the safety and
//! privacy rules, and fake OS backends. The `windowsfall` and
//! `freefall-linux` crates add the real capture, accessibility and input
//! backends behind the traits in [`backend`].

pub mod audio;
pub mod backend;
pub mod brain;
pub mod fakes;
pub mod lines;
pub mod media;
pub mod open;
pub mod plan;
pub mod privacy;
pub mod protocol;
pub mod ptt;
pub mod runner;
pub mod safety;
pub mod secrets;
pub mod session;
pub mod settings;
pub mod theme;
pub mod transport;
pub mod ui;

pub use session::{Client, ClientConfig};
