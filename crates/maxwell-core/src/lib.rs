//! Control protocol for the Audeze Maxwell headsets over USB.
//!
//! The packet layouts were learned from AudezeOverlay and audezeforlinux (both MIT,
//! see `NOTICE`) and checked against the traffic of a Maxwell 2 ANC.

pub mod curve;
pub mod device;
pub mod hid;
pub mod model;
pub mod proto;
pub mod sim;
pub mod worker;

pub use device::{Device, Model};
pub use model::*;
pub use worker::{Event, Handle};
