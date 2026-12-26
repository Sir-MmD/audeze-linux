//! Packets, replies and the byte stream they arrive in. No device access here.

use crate::model::*;

pub const REPORT_OUT: u8 = 6;
pub const REPORT_IN: u8 = 7;
/// Report length on the wire, including the report ID.
pub const REPORT_LEN: usize = 62;
const PAYLOAD_MAX: usize = REPORT_LEN - 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Dongle = 0x00,
    Headset = 0x80,
}

pub fn report(route: Route, packet: &[u8]) -> [u8; REPORT_LEN] {
    assert!(packet.len() <= PAYLOAD_MAX, "packet does not fit a report");
    let mut out = [0; REPORT_LEN];
    out[0] = REPORT_OUT;
    out[1] = packet.len() as u8;
    out[2] = route as u8;
    out[3..3 + packet.len()].copy_from_slice(packet);
    out
}

fn request(payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![5, 0x5a, payload.len() as u8, 0];
    packet.extend_from_slice(payload);
    packet
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Mix,
    Sidetone,
    SidetoneLevel,
    SidetoneMax,
    Anc,
    Filter,
    MicMute,
    Battery,
    EqIndex,
    /// Custom slot 0–3.
    EqBands(u8),
    AutoOff,
    VoicePrompt,
    HeadsetFirmware,
    DongleFirmware,
}

impl Query {
    pub fn route(self) -> Route {
        match self {
            Query::DongleFirmware => Route::Dongle,
            _ => Route::Headset,
        }
    }

    pub fn packet(self) -> Vec<u8> {
        request(&match self {
            Query::Mix => vec![0x83, 0x2c, 0x0b, 0],
            Query::Sidetone => vec![0x83, 0x2c, 0x07, 0],
            Query::AutoOff => vec![0x83, 0x2c, 0x01, 0],
            Query::SidetoneLevel => vec![1, 9, 0x2c, 0],
            Query::SidetoneMax => vec![1, 9, 0x2d, 0],
            Query::Filter => vec![1, 9, 0x24, 0],
            Query::MicMute => vec![1, 9, 0x22, 0],
            Query::VoicePrompt => vec![1, 9, 0x20, 0],
            Query::Anc => vec![0x30, 0x2e, 0x02],
            Query::EqIndex => vec![0x30, 0x2e, 0x0d],
            Query::EqBands(slot) => {
                vec![
                    0x30,
                    0x2e,
                    0x32,
                    FACTORY_PRESETS + slot.min(CUSTOM_SLOTS - 1),
                    BANDS as u8,
                ]
            }
            Query::Battery => vec![0xd6, 0x0c, 0],
            Query::HeadsetFirmware | Query::DongleFirmware => vec![7, 0x1c, 0],
        })
    }

    /// Whether `update` is the answer to this query.
    pub fn answered_by(self, update: &Update) -> bool {
        matches!(
            (self, update),
            (Query::Mix, Update::Mix(_))
                | (Query::Sidetone, Update::Sidetone(_))
                | (Query::SidetoneLevel, Update::SidetoneLevel(_))
                | (Query::SidetoneMax, Update::SidetoneMax(_))
                | (Query::Anc, Update::Anc(_))
                | (Query::Filter, Update::Filter(_))
                | (Query::MicMute, Update::MicMute(_))
                | (Query::Battery, Update::Battery(_))
                | (Query::EqIndex, Update::EqIndex(_))
                | (Query::EqBands(_), Update::EqBands(_))
                | (Query::AutoOff, Update::AutoOff(_))
                | (Query::VoicePrompt, Update::VoicePrompt(_))
                | (
                    Query::HeadsetFirmware | Query::DongleFirmware,
                    Update::Firmware(_)
                )
        )
    }
}

/// The packet for a command, or `None` if its values are out of range or, for an
/// equalizer edit, the band has not been read from the headset yet.
pub fn encode(command: &Command, state: &State) -> Option<(Route, Vec<u8>)> {
    let set = |key: u8, value: u8| request(&[0, 9, key, 0, value]);
    let param = |key: u8, value: u8| request(&[0x82, 0x2c, key, 0, value]);
    let packet = match *command {
        Command::Mix(value) => param(0x0b, in_range(value, MIX_MAX)?),
        Command::Sidetone(on) => param(0x07, on.into()),
        Command::SidetoneLevel(level) => set(0x2c, in_range(level, state.sidetone_max?)?),
        Command::Filter(level) => set(0x24, level as u8),
        Command::VoicePrompt(level) => set(0x20, in_range(level, VOICE_PROMPT_MAX)?),
        Command::Anc(mode) => request(&[0x30, 0x2e, 1, mode as u8]),
        Command::EqSelect(index) => request(&[
            0x30,
            0x2e,
            0x0c,
            in_range(index, FACTORY_PRESETS + CUSTOM_SLOTS - 1)?,
        ]),
        Command::EqGain { slot, band, gain } => {
            if !(-GAIN_LIMIT..=GAIN_LIMIT).contains(&gain) {
                return None;
            }
            let band = state
                .eq_custom
                .get(slot as usize)?
                .as_ref()?
                .get(band as usize)?;
            // Writes carry gain before Q; reads carry Q before gain.
            let mut payload = vec![
                0x30,
                0x2e,
                0x0b,
                FACTORY_PRESETS + slot,
                band.id,
                PEAK_FILTER,
            ];
            payload.extend_from_slice(&band.frequency.to_le_bytes());
            payload.extend_from_slice(&f32::from(gain).to_le_bytes());
            payload.extend_from_slice(&band.q.to_le_bytes());
            request(&payload)
        }
        Command::AutoOff(seconds) => {
            let [low, high] = seconds.to_le_bytes();
            let timer = [u8::from(seconds != 0), 0, low, high];
            request(&[&[0x82, 0x2c, 1, 0][..], &timer, &timer].concat())
        }
        Command::PairDongle => return Some((Route::Dongle, request(&[1, 0x11, 0xaa, 0]))),
        Command::FactoryReset => request(&[1, 0x11, 0x95, 0]),
    };
    Some((Route::Headset, packet))
}

const PEAK_FILTER: u8 = 6;

fn in_range(value: u8, max: u8) -> Option<u8> {
    (value <= max).then_some(value)
}

/// `Some(true)` if `frame` accepts the write `packet`, `Some(false)` if it
/// refuses it, `None` if it is about something else.
pub fn acknowledges(frame: &[u8], packet: &[u8]) -> Option<bool> {
    if frame.len() < 7 || frame[1] != 0x5b || frame[4..6] != packet[4..6] {
        return None;
    }
    match (packet[4], packet[5]) {
        (0x82, 0x2c) => match frame.get(7) {
            Some(key) if *key != packet[6] => None,
            _ => Some(frame[6] == 0),
        },
        // Key first, then a status whose last byte sits at offset 8.
        _ if frame[6] != packet[6] => None,
        _ => Some(frame.get(8).is_none_or(|status| *status == 0)),
    }
}

/// Something the headset or dongle told us.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Mix(u8),
    Sidetone(bool),
    SidetoneLevel(u8),
    SidetoneMax(u8),
    Anc(Anc),
    Filter(Filter),
    MicMute(bool),
    Battery(u8),
    EqIndex(u8),
    EqBands([Band; BANDS]),
    AutoOff(u16),
    VoicePrompt(u8),
    Firmware(String),
}

/// Reads one complete frame. Unknown or implausible frames give `None`.
pub fn decode(frame: &[u8]) -> Option<Update> {
    let [5, kind @ (0x5b | 0x5d), _, _, id_low, id_high, body @ ..] = frame else {
        return None;
    };
    Some(match (*id_low, *id_high, body) {
        (0x83, 0x2c, [0, 0x0b, 0, value]) if *value <= MIX_MAX => Update::Mix(*value),
        (0x83, 0x2c, [0, 0x07, 0, value @ (0 | 1)]) => Update::Sidetone(*value == 1),
        (0x83, 0x2c, [0, 1, 0, on, 0, low, high, ..]) => {
            let seconds = u16::from_le_bytes([*low, *high]);
            Update::AutoOff(if *on == 0 { 0 } else { seconds })
        }
        (1, 9, [0x2c, 0, 0, value]) => Update::SidetoneLevel(*value),
        (1, 9, [0x2d, 0, 0, value]) if *value > 0 => Update::SidetoneMax(*value),
        (1, 9, [0x24, 0, 0, value]) => Update::Filter(Filter::from_wire(*value)?),
        (1, 9, [0x22, 0, 0, value @ (0 | 0xff)]) => Update::MicMute(*value == 0),
        (1, 9, [0x20, 0, 0, value]) if *value <= VOICE_PROMPT_MAX => Update::VoicePrompt(*value),
        (0x30, 0x2e, [0x02, 0, value]) => Update::Anc(Anc::from_wire(*value)?),
        (0x30, 0x2e, [0x0d, 0, value]) if *value < FACTORY_PRESETS + CUSTOM_SLOTS => {
            Update::EqIndex(*value)
        }
        (0x30, 0x2e, [0x32, bands @ ..]) => Update::EqBands(decode_bands(bands)?),
        (0xd6, 0x0c, [0, 0, percent]) if *kind == 0x5d && *percent <= 100 => {
            Update::Battery(*percent)
        }
        (7, 0x1c, [0, 0, len, text @ ..]) if *kind == 0x5d && text.len() == *len as usize => {
            let text = std::str::from_utf8(text).ok()?;
            let version = text.trim_start_matches(['v', 'V']);
            (!version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
                .then(|| Update::Firmware(version.to_owned()))?
        }
        _ => return None,
    })
}

fn decode_bands(bytes: &[u8]) -> Option<[Band; BANDS]> {
    const SIZE: usize = 14;
    if bytes.len() != SIZE * BANDS {
        return None;
    }
    let float = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut bands: Vec<Band> = bytes
        .as_chunks::<SIZE>()
        .0
        .iter()
        .map(|b| Band {
            id: b[0],
            kind: b[1],
            frequency: float(&b[2..]),
            q: float(&b[6..]),
            gain: float(&b[10..]),
        })
        .collect();
    bands.sort_by_key(|band| band.id);
    let complete = bands
        .iter()
        .enumerate()
        .all(|(i, band)| band.id as usize == i && band.is_valid());
    complete.then(|| bands.try_into().ok())?
}

/// Rebuilds frames from input reports, which may split or pack them.
#[derive(Default)]
pub struct Stream(Vec<u8>);

impl Stream {
    const FRAME_MAX: usize = 1024;

    /// Adds one input report. Returns false if it carried nothing.
    pub fn push(&mut self, report: &[u8]) -> bool {
        let len = match report {
            [REPORT_IN, len, _, ..] => *len as usize,
            _ => 0,
        };
        // Bytes after `len` are left over from earlier reports.
        if len == 0 || len > PAYLOAD_MAX || report.len() < 3 + len {
            return false;
        }
        self.0.extend_from_slice(&report[3..3 + len]);
        true
    }

    pub fn next_frame(&mut self) -> Option<Vec<u8>> {
        loop {
            let start = self.0.iter().position(|byte| *byte == 5);
            self.0.drain(..start.unwrap_or(self.0.len()));
            if self.0.len() < 4 {
                return None;
            }
            let len = 4 + u16::from_le_bytes([self.0[2], self.0[3]]) as usize;
            if !(0x5a..=0x5d).contains(&self.0[1]) || !(6..=Self::FRAME_MAX).contains(&len) {
                self.0.remove(0);
                continue;
            }
            if self.0.len() < len {
                return None;
            }
            return Some(self.0.drain(..len).collect());
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        text.split_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).unwrap())
            .collect()
    }

    /// Replies recorded from a real Maxwell 2 ANC through its Xbox dongle.
    #[test]
    fn recorded_replies_decode() {
        for (frame, update) in [
            ("05 5b 06 00 83 2c 00 0b 00 0a", Update::Mix(10)),
            ("05 5b 06 00 83 2c 00 07 00 00", Update::Sidetone(false)),
            ("05 5b 06 00 01 09 2c 00 00 09", Update::SidetoneLevel(9)),
            ("05 5b 06 00 01 09 2d 00 00 1f", Update::SidetoneMax(31)),
            ("05 5b 06 00 01 09 22 00 00 ff", Update::MicMute(false)),
            (
                "05 5b 06 00 01 09 24 00 00 02",
                Update::Filter(Filter::High),
            ),
            ("05 5d 05 00 d6 0c 00 00 37", Update::Battery(55)),
            (
                "05 5d 0d 00 07 1c 00 00 08 76 31 2e 30 2e 35 2e 37",
                Update::Firmware("1.0.5.7".into()),
            ),
        ] {
            assert_eq!(decode(&hex(frame)), Some(update), "{frame}");
        }
        // The first half of a battery reply carries no percentage.
        assert_eq!(decode(&hex("05 5b 03 00 d6 0c 00")), None);
    }

    #[test]
    fn frames_survive_any_split_and_leftover_bytes() {
        let wire = hex(
            "05 5b 06 00 83 2c 00 0b 00 0a 05 5d 05 00 d6 0c 00 00 37 05 5b 06 00 01 09 2c 00 00 09",
        );
        for size in 1..=wire.len() {
            let mut stream = Stream::default();
            let mut found = vec![];
            for piece in wire.chunks(size) {
                let mut report = vec![REPORT_IN, piece.len() as u8, 0x80];
                report.extend_from_slice(piece);
                report.resize(REPORT_LEN, 0x05); // stale bytes must be ignored
                assert!(stream.push(&report));
                while let Some(frame) = stream.next_frame() {
                    found.push(decode(&frame).unwrap());
                }
            }
            let expected = [
                Update::Mix(10),
                Update::Battery(55),
                Update::SidetoneLevel(9),
            ];
            assert_eq!(found, expected, "split every {size} bytes");
        }
        assert!(!Stream::default().push(&[REPORT_IN, 0, 0x80, 5, 0x5b]));
    }

    #[test]
    fn noise_before_a_frame_is_skipped() {
        let mut stream = Stream::default();
        let mut report = vec![REPORT_IN, 13, 0x80, 0xff, 5, 1];
        report.extend(hex("05 5b 06 00 83 2c 00 0b 00 03"));
        stream.push(&report);
        assert_eq!(
            stream.next_frame().and_then(|f| decode(&f)),
            Some(Update::Mix(3))
        );
    }

    fn state() -> State {
        State {
            sidetone_max: Some(31),
            eq_custom: [Some(std::array::from_fn(|i| Band {
                id: i as u8,
                kind: 6,
                frequency: BAND_FREQUENCIES[i].into(),
                q: 1.5,
                gain: 0.0,
            })); 4],
            ..State::default()
        }
    }

    #[test]
    fn commands_encode_to_the_documented_packets() {
        for (command, route, packet) in [
            (
                Command::Mix(20),
                Route::Headset,
                "05 5a 05 00 82 2c 0b 00 14",
            ),
            (
                Command::Sidetone(true),
                Route::Headset,
                "05 5a 05 00 82 2c 07 00 01",
            ),
            (
                Command::SidetoneLevel(31),
                Route::Headset,
                "05 5a 05 00 00 09 2c 00 1f",
            ),
            (
                Command::Filter(Filter::Low),
                Route::Headset,
                "05 5a 05 00 00 09 24 00 01",
            ),
            (
                Command::VoicePrompt(15),
                Route::Headset,
                "05 5a 05 00 00 09 20 00 0f",
            ),
            (
                Command::Anc(Anc::Off),
                Route::Headset,
                "05 5a 04 00 30 2e 01 02",
            ),
            (
                Command::EqSelect(9),
                Route::Headset,
                "05 5a 04 00 30 2e 0c 09",
            ),
            (
                Command::AutoOff(21600),
                Route::Headset,
                "05 5a 0c 00 82 2c 01 00 01 00 60 54 01 00 60 54",
            ),
            (
                Command::AutoOff(0),
                Route::Headset,
                "05 5a 0c 00 82 2c 01 00 00 00 00 00 00 00 00 00",
            ),
            (
                Command::PairDongle,
                Route::Dongle,
                "05 5a 04 00 01 11 aa 00",
            ),
            // 1000 Hz, -3 dB, Q 1.5: gain goes before Q when writing.
            (
                Command::EqGain {
                    slot: 1,
                    band: 5,
                    gain: -3,
                },
                Route::Headset,
                "05 5a 12 00 30 2e 0b 07 05 06 00 00 7a 44 00 00 40 c0 00 00 c0 3f",
            ),
        ] {
            assert_eq!(
                encode(&command, &state()),
                Some((route, hex(packet))),
                "{command:?}"
            );
        }
    }

    #[test]
    fn out_of_range_commands_are_refused() {
        for command in [
            Command::Mix(21),
            Command::SidetoneLevel(32),
            Command::VoicePrompt(16),
            Command::EqSelect(10),
            Command::EqGain {
                slot: 0,
                band: 0,
                gain: 13,
            },
            Command::EqGain {
                slot: 4,
                band: 0,
                gain: 0,
            },
        ] {
            assert_eq!(encode(&command, &state()), None, "{command:?}");
        }
        // Without the band's own frequency and Q an edit would be a guess.
        let edit = Command::EqGain {
            slot: 0,
            band: 0,
            gain: 1,
        };
        assert_eq!(encode(&edit, &State::default()), None);
    }

    #[test]
    fn acknowledgements_belong_to_their_own_write() {
        let mix = encode(&Command::Mix(3), &state()).unwrap().1;
        assert_eq!(
            acknowledges(&hex("05 5b 05 00 82 2c 00 0b 00"), &mix),
            Some(true)
        );
        assert_eq!(
            acknowledges(&hex("05 5b 05 00 82 2c 01 0b 00"), &mix),
            Some(false)
        );
        assert_eq!(acknowledges(&hex("05 5b 05 00 82 2c 00 07 00"), &mix), None);
        let anc = encode(&Command::Anc(Anc::On), &state()).unwrap().1;
        assert_eq!(
            acknowledges(&hex("05 5b 05 00 30 2e 01 00 00"), &anc),
            Some(true)
        );
        assert_eq!(acknowledges(&hex("05 5b 05 00 30 2e 0c 00 00"), &anc), None);
    }
}
