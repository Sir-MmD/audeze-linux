//! Control protocol for the Audeze Maxwell 2 ANC headset over its USB dongle.
//!
//! The packet layouts were learned from AudezeOverlay (MIT, see `NOTICE`) and
//! checked against the traffic of the headset itself.

pub mod hid;
pub mod model;
pub mod proto;
pub mod sim;
pub mod worker;

pub use model::*;
pub use worker::{Event, Handle};
