//! A headset that exists only in memory, for tests and the app's demo mode.

use crate::{
    curve,
    device::{Device, Model},
    hid::Transport,
    model::*,
    proto::{PASS_ON, REPORT_IN},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Clone, Debug)]
pub struct Registers {
    pub device: Device,
    pub plugged_in: bool,
    pub headset_on: bool,
    /// This many replies get lost, the next ones first.
    pub lost_replies: u32,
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
    /// The curves of a headset that stores them, by key.
    pub stored: BTreeMap<u16, Vec<u8>>,
    /// Refuse to store anything under this key.
    pub broken_key: Option<u16>,
    /// The filters the sound goes through, on a headset that stores curves.
    pub playing: Vec<u8>,
    pub auto_off: u16,
    pub voice_prompt: u8,
    pub pairing_requests: u32,
    pub factory_resets: u32,
    /// Every packet that changed something, in order.
    pub writes: Vec<Vec<u8>>,
}

const FIRST_CURVE: Gains = [4, 3, 1, 0, -1, 0, 1, 2, 3, 2];

impl Registers {
    /// A headset as it comes, except for a first custom curve.
    pub fn new(product: u16) -> Self {
        let device = Device::from_product(product).expect("a known product");
        let mut stored = BTreeMap::new();
        if device.model.stores_curves() {
            for slot in 0..CUSTOM_SLOTS {
                let gains = if slot == 0 { FIRST_CURVE } else { [0; BANDS] };
                stored.insert(curve::sliders_key(slot), curve::new_sliders(&gains));
                stored.insert(curve::filters_key(slot), curve::filters(&gains));
            }
        }
        Self {
            device,
            stored,
            ..Self::default()
        }
    }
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
            device: Device::from_product(0x4ba8).expect("a known product"),
            plugged_in: true,
            headset_on: true,
            lost_replies: 0,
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
                slot(FIRST_CURVE),
                slot([0; BANDS]),
                slot([0; BANDS]),
                slot([0; BANDS]),
            ],
            stored: BTreeMap::new(),
            broken_key: None,
            playing: vec![],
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
            alternative: false,
            incoming: vec![],
            mailbox: VecDeque::new(),
        }
    }
}

pub struct SimDongle {
    headset: SimHeadset,
    /// What to say when asked for another way to the headset.
    pub alternative: bool,
    /// The packet so far, if it comes in several reports.
    incoming: Vec<u8>,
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
        self.answer(&mut regs, route, packet);
        if regs.lost_replies > 0 && !self.mailbox.is_empty() {
            regs.lost_replies -= 1;
            self.mailbox.clear();
        }
    }

    fn answer(&mut self, regs: &mut Registers, route: u8, packet: &[u8]) {
        let payload = &packet[4..];
        if regs.mute_replies {
            return;
        }
        if !regs.device.wired && route != PASS_ON {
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
        if regs.device.model.stores_curves() && self.handle_curves(regs, packet) {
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
            // Everything from here on is for the Maxwell 2 ANC only.
            [0x30, 0x2e, ..] if regs.device.model.stores_curves() => {}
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
                    // The first Maxwell does not look at the value.
                    0x07 if regs.device.model == Model::Maxwell => regs.sidetone ^= true,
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
                *regs = Registers {
                    factory_resets: regs.factory_resets + 1,
                    ..Registers::new(regs.device.product)
                };
                self.reply(0x5b, &[1, 0x11, 0x95, 0, 0]);
            }
            _ => {}
        }
    }

    /// The equalizer of the Maxwell and Maxwell 2. False if the packet is something else.
    fn handle_curves(&mut self, regs: &mut Registers, packet: &[u8]) -> bool {
        match packet[4..] {
            [1, 9, 0, 0] => self.reply(0x5b, &[1, 9, 0, 0, 0, regs.eq_index + 1]),
            [0, 9, 0, 0, index @ 1..=10] => {
                // The new filters are loaded only if this changes anything.
                if regs.eq_index != index - 1 {
                    regs.eq_index = index - 1;
                    let slot = regs.eq_index.checked_sub(FACTORY_PRESETS);
                    let filters = slot.and_then(|slot| regs.stored.get(&curve::filters_key(slot)));
                    regs.playing = filters.cloned().unwrap_or_default();
                }
                regs.writes.push(packet.to_vec());
                self.reply(0x5b, &[0, 9, 0, 0, 0]);
            }
            [0x0c, 0x0a, low, high, ..] => {
                let Some(record) = regs.stored.get(&u16::from_le_bytes([low, high])) else {
                    return true;
                };
                let [len_low, len_high] = (record.len() as u16).to_le_bytes();
                let head = [0x0c, 0x0a, 0, low, high, len_low, len_high];
                self.reply(0x5b, &[&head[..], record].concat());
            }
            [3, 0x0a, ..] => self.reply(0x5b, &[3, 0x0a, 1]),
            [0x0d, 0x0a, low, high, ref record @ ..] => {
                let key = u16::from_le_bytes([low, high]);
                regs.writes.push(packet.to_vec());
                let refused = regs.broken_key == Some(key);
                if !refused {
                    regs.stored.insert(key, record.to_vec());
                }
                self.reply(0x5b, &[0x0d, 0x0a, refused.into(), low, high]);
            }
            [3, 0x0e, 0, ref filters @ ..] if regs.device.model == Model::Maxwell => {
                regs.playing = filters.to_vec();
                self.reply(0x5b, &[3, 0x0e, 0]);
            }
            _ => return false,
        }
        true
    }
}

impl Transport for SimDongle {
    fn device(&self) -> Device {
        self.headset.registers().device
    }

    fn has_alternative(&self) -> bool {
        self.alternative
    }

    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        if !self.headset.registers().plugged_in {
            return Err(io::ErrorKind::NotConnected.into());
        }
        self.incoming.extend(&report[3..3 + report[1] as usize]);
        let len = 4 + u16::from_le_bytes([self.incoming[2], self.incoming[3]]) as usize;
        if self.incoming.len() >= len {
            let packet = std::mem::take(&mut self.incoming);
            self.handle(report[2], &packet);
        }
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
        report[2] = PASS_ON;
        for (slot, byte) in report[3..].iter_mut().zip(self.mailbox.drain(..len)) {
            *slot = byte;
        }
        Ok(report)
    }
}
