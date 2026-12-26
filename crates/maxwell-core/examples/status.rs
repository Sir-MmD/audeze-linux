//! Prints what the headset reports, without changing anything on it.
//! `cargo run --example status [seconds]`

use maxwell_core::{Event, Handle};
use std::{sync::mpsc::channel, time::Duration};

fn main() {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|text| text.parse().ok())
        .unwrap_or(8);
    let (tx, rx) = channel();
    let _handle = Handle::start(move |event| {
        let _ = tx.send(event);
    });
    let mut last = None;
    let end = std::time::Instant::now() + Duration::from_secs(seconds);
    while let Ok(event) = rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
    {
        if let Event::State(state) = event {
            if last
                .as_ref()
                .is_none_or(|old: &maxwell_core::State| old.link != state.link)
            {
                println!("{:?}", state.link);
            }
            last = Some(*state);
        }
    }
    println!("{last:#?}");
}
