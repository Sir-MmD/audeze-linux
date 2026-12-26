//! Finding and talking to the dongle through the kernel's hidraw interface.

use crate::proto::REPORT_IN;
use rustix::{
    fs::{FlockOperation, flock},
    io::Errno,
    ioctl::{Opcode, Updater, ioctl, opcode},
};
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// `HID_ID` of the Maxwell 2 ANC's Xbox dongle: USB, vendor 3329, product 4ba8.
const HID_ID: &str = "0003:00003329:00004BA8";
/// Start of the vendor collection (usage page ff13) in the report descriptor. The
/// interface number is no help: it is 5 with a headset connected and 0 without.
const CONTROL_COLLECTION: [u8; 5] = [0x06, 0x13, 0xff, 0x09, 0x01];

/// One control channel: reports out, and the latest report in on request.
pub trait Transport: Send {
    fn write(&mut self, report: &[u8]) -> io::Result<()>;
    /// An empty mailbox is a report whose length byte is 0, not an error.
    fn read(&mut self) -> io::Result<[u8; 64]>;
}

#[derive(Debug)]
pub enum OpenError {
    NotFound,
    Denied,
    Busy,
}

pub struct Dongle(File);

impl Dongle {
    pub fn open() -> Result<Self, OpenError> {
        let path = find(Path::new("/sys/class/hidraw")).ok_or(OpenError::NotFound)?;
        let file =
            File::options()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|error| match error.kind() {
                    io::ErrorKind::PermissionDenied => OpenError::Denied,
                    _ => OpenError::NotFound,
                })?;
        // Replies carry no request number, so two programs would steal each
        // other's answers.
        flock(&file, FlockOperation::NonBlockingLockExclusive).map_err(|_| OpenError::Busy)?;
        Ok(Self(file))
    }
}

fn find(class: &Path) -> Option<PathBuf> {
    let mut names: Vec<_> = std::fs::read_dir(class)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|name| {
            let device = class.join(name).join("device");
            let is_dongle = std::fs::read_to_string(device.join("uevent"))
                .is_ok_and(|text| text.lines().any(|line| line == format!("HID_ID={HID_ID}")));
            is_dongle
                && std::fs::read(device.join("report_descriptor")).is_ok_and(|descriptor| {
                    descriptor
                        .windows(CONTROL_COLLECTION.len())
                        .any(|window| window == CONTROL_COLLECTION)
                })
        })
        .map(|name| Path::new("/dev").join(name))
}

impl Transport for Dongle {
    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        self.0.write_all(report)
    }

    fn read(&mut self) -> io::Result<[u8; 64]> {
        const GET_INPUT: Opcode = opcode::read_write::<[u8; 64]>(b'H', 0x0a);
        let mut buffer = [0; 64];
        buffer[0] = REPORT_IN;
        // SAFETY: HIDIOCGINPUT(64) reads the report ID from the first byte and
        // writes at most the 64 bytes its opcode encodes back into the buffer.
        match unsafe { ioctl(&self.0, Updater::<GET_INPUT, _>::new(&mut buffer)) } {
            Ok(()) => Ok(buffer),
            Err(Errno::INTR) => Ok([0; 64]),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_interface_is_found_by_its_descriptor() {
        let root = std::env::temp_dir().join(format!("maxwell-core-{}", std::process::id()));
        let node = |name: &str, id: &str, descriptor: &[u8]| {
            let device = root.join(name).join("device");
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(device.join("uevent"), format!("X=1\nHID_ID={id}\n")).unwrap();
            std::fs::write(device.join("report_descriptor"), descriptor).unwrap();
        };
        let control = [&[0x05, 0x0c, 0xc0][..], &CONTROL_COLLECTION].concat();
        node("hidraw0", "0003:0000046D:0000C547", &control);
        node("hidraw1", HID_ID, &[0x05, 0x0c, 0xc0]);
        assert_eq!(find(&root), None);
        node("hidraw2", HID_ID, &control);
        assert_eq!(find(&root), Some("/dev/hidraw2".into()));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(find(&root), None);
    }
}
