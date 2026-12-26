//! Finding and talking to a headset or its dongle through the kernel's hidraw interface.

use crate::{
    device::{Device, VENDOR},
    proto::REPORT_IN,
};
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

const CLASS: &str = "/sys/class/hidraw";
/// Start of the vendor collection (usage page ff13) in the report descriptor. The
/// interface number is no help: it is 5 with a headset connected and 0 without.
const CONTROL_COLLECTION: [u8; 5] = [0x06, 0x13, 0xff, 0x09, 0x01];

/// One control channel: reports out, and the latest report in on request.
pub trait Transport: Send {
    fn write(&mut self, report: &[u8]) -> io::Result<()>;
    /// An empty mailbox is a report whose length byte is 0, not an error.
    fn read(&mut self) -> io::Result<[u8; 64]>;
    fn device(&self) -> Device;
    /// Whether the headset may be reachable through another device as well.
    fn has_alternative(&self) -> bool {
        false
    }
}

#[derive(Debug)]
pub enum OpenError {
    NotFound,
    Denied,
    Busy,
}

pub struct Port {
    file: File,
    device: Device,
}

impl Port {
    /// Opens a dongle or a wired headset. `skip` is how many devices to pass over, for
    /// when there was no headset behind those: with a cable plugged in there are two.
    pub fn open(skip: usize) -> Result<Self, OpenError> {
        let mut found = find(Path::new(CLASS));
        if found.is_empty() {
            return Err(OpenError::NotFound);
        }
        let (path, device) = found.swap_remove(skip % found.len());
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
        Ok(Self { file, device })
    }
}

/// Every known device with a control interface, dongles first.
fn find(class: &Path) -> Vec<(PathBuf, Device)> {
    let entries = std::fs::read_dir(class).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let folder = entry.path().join("device");
            let uevent = std::fs::read_to_string(folder.join("uevent")).ok()?;
            let device = uevent.lines().find_map(identify)?;
            let descriptor = std::fs::read(folder.join("report_descriptor")).ok()?;
            descriptor
                .windows(CONTROL_COLLECTION.len())
                .any(|window| window == CONTROL_COLLECTION)
                .then(|| (Path::new("/dev").join(entry.file_name()), device))
        })
        .collect();
    found.sort_by(|(path, device), (other_path, other)| {
        (device.wired, path).cmp(&(other.wired, other_path))
    });
    found
}

/// Reads a line like `HID_ID=0003:00003329:00004BA8`: bus (3 is USB), vendor, product.
fn identify(line: &str) -> Option<Device> {
    let mut numbers = line
        .strip_prefix("HID_ID=")?
        .split(':')
        .map(|number| u32::from_str_radix(number, 16).ok());
    let (bus, vendor, product) = (numbers.next()??, numbers.next()??, numbers.next()??);
    (bus == 3 && vendor == u32::from(VENDOR))
        .then(|| Device::from_product(product.try_into().ok()?))?
}

impl Transport for Port {
    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        self.file.write_all(report)
    }

    fn device(&self) -> Device {
        self.device
    }

    fn has_alternative(&self) -> bool {
        find(Path::new(CLASS)).len() > 1
    }

    fn read(&mut self) -> io::Result<[u8; 64]> {
        const GET_INPUT: Opcode = opcode::read_write::<[u8; 64]>(b'H', 0x0a);
        let mut buffer = [0; 64];
        buffer[0] = REPORT_IN;
        // SAFETY: HIDIOCGINPUT(64) reads the report ID from the first byte and
        // writes at most the 64 bytes its opcode encodes back into the buffer.
        match unsafe { ioctl(&self.file, Updater::<GET_INPUT, _>::new(&mut buffer)) } {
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
        let found = || -> Vec<(PathBuf, u16)> {
            let found = find(&root).into_iter();
            found.map(|(path, device)| (path, device.product)).collect()
        };
        node("hidraw0", "0003:0000046D:0000C547", &control);
        node("hidraw1", "0003:00003329:00004BA8", &[0x05, 0x0c, 0xc0]);
        node("hidraw2", "0005:00003329:00004BA8", &control);
        node("hidraw3", "0003:00003329:00004BA7", &control);
        assert_eq!(found(), []);
        node("hidraw4", "0003:00003329:00004BAE", &control);
        node("hidraw5", "0003:00003329:00004BA8", &control);
        assert_eq!(
            found(),
            [
                ("/dev/hidraw5".into(), 0x4ba8),
                ("/dev/hidraw4".into(), 0x4bae)
            ],
            "a dongle comes before a cable"
        );
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found(), []);
    }
}
