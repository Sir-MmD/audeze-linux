//! Finds out whether the desktop has a system tray that is ready. Slint tries only
//! once to add its icon, and at login the app may well be up before the panel is.

use std::{thread, time::Duration};
use zbus::blocking::{Connection, Proxy};

const INTERVAL: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 30;

/// Calls `report` with true as soon as there is a tray. If there is still none
/// after a while, calls it with false and keeps looking less often.
pub fn find(report: impl Fn(bool) + Send + 'static) {
    thread::spawn(move || {
        let Ok(bus) = Connection::session() else {
            return report(false);
        };
        for attempt in 1.. {
            if is_ready(&bus) {
                return report(true);
            }
            if attempt == ATTEMPTS {
                report(false);
            }
            thread::sleep(if attempt < ATTEMPTS {
                INTERVAL
            } else {
                10 * INTERVAL
            });
        }
    });
}

fn is_ready(bus: &Connection) -> bool {
    const NAME: &str = "org.kde.StatusNotifierWatcher";
    Proxy::new(bus, NAME, "/StatusNotifierWatcher", NAME)
        .and_then(|watcher| watcher.get_property("IsStatusNotifierHostRegistered"))
        .unwrap_or(false)
}
