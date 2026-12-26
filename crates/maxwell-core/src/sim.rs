//! A headset that exists only in memory, for tests and the app's demo mode.

use crate::{
    hid::Transport,
    model::*,
    proto::{REPORT_IN, Route},
};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Clone, Debug)]
pub struct Registers {
    pub plugged_in: bool,
    pub headset_on: bool,
    /// Accept writes without ever answering, like a real dongle that has hung.
    pub mute_replies: bool,
    pub mix: u8,
    pub sidetone: bool,
    pub sidetone_level: u8,
    pub sidetone_max: u8,
    pub anc: u8,
    pub filter: u8,
    pub mic_muted: bool,
    pub battery: u8,
    pub eq_index: u8,
    pub bands: [[Band; BANDS]; CUSTOM_SLOTS as usize],
    pub auto_off: u16,
    pub voice_prompt: u8,
    pub pairing_requests: u32,
    pub factory_resets: u32,
    /// Every packet that changed something, in order.
    pub writes: Vec<Vec<u8>>,
}

impl Default for Registers {
    fn default() -> Self {
        let slot = |gains: Gains| {
            std::array::from_fn(|i| Band {
                id: i as u8,
                kind: 6,
                frequency: BAND_FREQUENCIES[i].into(),
                q: 1.41,
                gain: gains[i].into(),
            })
        };
        Self {
            plugged_in: true,
            headset_on: true,
            mute_replies: false,
            mix: 10,
            sidetone: true,
            sidetone_level: 9,
            sidetone_max: 31,
            anc: 0,
            filter: 1,
            mic_muted: false,
            battery: 80,
            eq_index: 5,
            bands: [
                slot([4, 3, 1, 0, -1, 0, 1, 2, 3, 2]),
                slot([0; BANDS]),
                slot([0; BANDS]),
                slot([0; BANDS]),
            ],
            auto_off: 3600,
            voice_prompt: 7,
            pairing_requests: 0,
            factory_resets: 0,
            writes: vec![],
        }
    }
}

#[derive(Clone, Default)]
pub struct SimHeadset(Arc<Mutex<Registers>>);

impl SimHeadset {
    pub fn registers(&self) -> MutexGuard<'_, Registers> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn connect(&self) -> SimDongle {
        SimDongle {
            headset: self.clone(),
            mailbox: VecDeque::new(),
        }
    }
}

pub struct SimDongle {
    headset: SimHeadset,
    mailbox: VecDeque<u8>,
}

impl SimDongle {
    fn reply(&mut self, kind: u8, payload: &[u8]) {
        self.mailbox.extend([5, kind]);
        self.mailbox.extend((payload.len() as u16).to_le_bytes());
        self.mailbox.extend(payload);
    }

    fn firmware(&mut self, version: &[u8]) {
        self.reply(0x5b, &[7, 0x1c, 0]);
        let head = [7, 0x1c, 0, 0, version.len() as u8];
        self.reply(0x5d, &[&head[..], version].concat());
    }

    fn handle(&mut self, route: u8, packet: &[u8]) {
        let headset = self.headset.clone();
        let mut regs = headset.registers();
        let payload = &packet[4..];
        if regs.mute_replies {
            return;
        }
        if route == Route::Dongle as u8 {
            match payload {
                [7, 0x1c, 0] => self.firmware(b"v1.0.5.7"),
                [1, 0x11, 0xaa, 0] => {
                    regs.pairing_requests += 1;
                    self.reply(0x5b, &[1, 0x11, 0xaa, 0, 0]);
                }
                _ => {}
            }
            return;
        }
        if !regs.headset_on {
            return;
        }
        let is_write = matches!(
            payload,
            [0x82, 0x2c, ..] | [0, 9, ..] | [0x30, 0x2e, 1 | 0x0b | 0x0c, ..] | [1, 0x11, ..]
        );
        if is_write {
            regs.writes.push(packet.to_vec());
        }
        match *payload {
            [7, 0x1c, 0] => self.firmware(b"v1.0.5.7"),
            [0xd6, 0x0c, 0] => {
                self.reply(0x5b, &[0xd6, 0x0c, 0]);
                self.reply(0x5d, &[0xd6, 0x0c, 0, 0, regs.battery]);
            }
            [0x83, 0x2c, 1, 0] => {
                let [low, high] = regs.auto_off.to_le_bytes();
                let timer = [u8::from(regs.auto_off != 0), 0, low, high];
                self.reply(0x5b, &[&[0x83, 0x2c, 0, 1, 0][..], &timer, &timer].concat());
            }
            [0x83, 0x2c, key, 0] => {
                let value = match key {
                    0x0b => regs.mix,
                    0x07 => regs.sidetone.into(),
                    _ => return,
                };
                self.reply(0x5b, &[0x83, 0x2c, 0, key, 0, value]);
            }
            [1, 9, key, 0] => {
                let value = match key {
                    0x2c => regs.sidetone_level,
                    0x2d => regs.sidetone_max,
                    0x24 => regs.filter,
                    0x22 if regs.mic_muted => 0,
                    0x22 => 0xff,
                    0x20 => regs.voice_prompt,
                    _ => return,
                };
                self.reply(0x5b, &[1, 9, key, 0, 0, value]);
            }
            [0x30, 0x2e, 2] => self.reply(0x5b, &[0x30, 0x2e, 2, 0, regs.anc]),
            [0x30, 0x2e, 0x0d] => self.reply(0x5b, &[0x30, 0x2e, 0x0d, 0, regs.eq_index]),
            [0x30, 0x2e, 0x32, slot @ 6..=9, 10] => {
                let mut out = vec![0x30, 0x2e, 0x32];
                for band in regs.bands[slot as usize - 6] {
                    out.extend([band.id, band.kind]);
                    out.extend(band.frequency.to_le_bytes());
                    out.extend(band.q.to_le_bytes());
                    out.extend(band.gain.to_le_bytes());
                }
                self.reply(0x5b, &out);
            }
            [0x82, 0x2c, 1, 0, on, _, low, high, ..] => {
                regs.auto_off = if on == 0 {
                    0
                } else {
                    u16::from_le_bytes([low, high])
                };
                self.reply(0x5b, &[0x82, 0x2c, 0, 1, 0]);
            }
            [0x82, 0x2c, key, 0, value] => {
                match key {
                    0x0b => regs.mix = value,
                    0x07 => regs.sidetone = value != 0,
                    _ => return,
                }
                self.reply(0x5b, &[0x82, 0x2c, 0, key, 0]);
            }
            [0, 9, key, 0, value] => {
                match key {
                    0x2c => regs.sidetone_level = value,
                    0x24 => regs.filter = value,
                    0x20 => regs.voice_prompt = value,
                    _ => return,
                }
                self.reply(0x5b, &[0, 9, key, 0, 0]);
            }
            [0x30, 0x2e, 1, mode] => {
                regs.anc = mode;
                self.reply(0x5b, &[0x30, 0x2e, 1, 0, 0]);
            }
            [0x30, 0x2e, 0x0c, index] => {
                regs.eq_index = index;
                self.reply(0x5b, &[0x30, 0x2e, 0x0c, 0, 0]);
            }
            [
                0x30,
                0x2e,
                0x0b,
                slot @ 6..=9,
                id @ 0..=9,
                kind,
                ref floats @ ..,
            ] if floats.len() == 12 => {
                let float = |at: usize| {
                    f32::from_le_bytes([floats[at], floats[at + 1], floats[at + 2], floats[at + 3]])
                };
                regs.bands[slot as usize - 6][id as usize] = Band {
                    id,
                    kind,
                    frequency: float(0),
                    gain: float(4),
                    q: float(8),
                };
                self.reply(0x5b, &[0x30, 0x2e, 0x0b, 0, 0]);
            }
            [1, 0x11, 0x95, 0] => {
                let resets = regs.factory_resets + 1;
                *regs = Registers {
                    factory_resets: resets,
                    ..Registers::default()
                };
                self.reply(0x5b, &[1, 0x11, 0x95, 0, 0]);
            }
            _ => {}
        }
    }
}

impl Transport for SimDongle {
    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        if !self.headset.registers().plugged_in {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let len = report[1] as usize;
        let packet = report[3..3 + len].to_vec();
        self.handle(report[2], &packet);
        Ok(())
    }

    fn read(&mut self) -> io::Result<[u8; 64]> {
        if !self.headset.registers().plugged_in {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let mut report = [0; 64];
        let len = self.mailbox.len().min(59);
        report[0] = REPORT_IN;
        report[1] = len as u8;
        report[2] = Route::Headset as u8;
        for (slot, byte) in report[3..].iter_mut().zip(self.mailbox.drain(..len)) {
            *slot = byte;
        }
        Ok(report)
    }
}
