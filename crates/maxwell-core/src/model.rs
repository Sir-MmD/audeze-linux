//! What the headset can report and be told.

use crate::device::Device;

pub const MIX_MAX: u8 = 20;
pub const VOICE_PROMPT_MAX: u8 = 15;
pub const GAIN_LIMIT: i8 = 12;
pub const BANDS: usize = 10;
/// Presets built into the headset; the custom slots follow them.
pub const FACTORY_PRESETS: u8 = 6;
pub const CUSTOM_SLOTS: u8 = 4;

pub const BAND_FREQUENCIES: [u16; BANDS] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

pub type Gains = [i8; BANDS];

/// Name and curve of each built-in preset, in the headset's own order.
pub const PRESETS: [(&str, Gains); FACTORY_PRESETS as usize] = [
    ("Audeze", [0; BANDS]),
    ("Treble Boost", [0, 0, 0, 0, 0, 0, 0, 1, 2, 1]),
    ("Bass Boost", [3, 2, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("Immersive", [3, 2, 0, 0, 0, 0, 0, 1, 2, 1]),
    ("Competition", [-5, -5, -4, -2, 0, 0, 0, 4, -3, 2]),
    ("Footsteps", [-1, -1, 3, 0, 0, 1, 4, 3, 0, 2]),
];

/// Auto shutdown choices in seconds; 0 is "Never".
pub const AUTO_OFF_CHOICES: [u16; 11] =
    [300, 600, 900, 1800, 2700, 3600, 5400, 7200, 14400, 21600, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anc {
    On,
    Transparency,
    Off,
}

impl Anc {
    pub fn from_wire(value: u8) -> Option<Self> {
        [Self::On, Self::Transparency, Self::Off]
            .get(value as usize)
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Off,
    Low,
    High,
}

impl Filter {
    pub fn from_wire(value: u8) -> Option<Self> {
        [Self::Off, Self::Low, Self::High]
            .get(value as usize)
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub id: u8,
    pub kind: u8,
    pub frequency: f32,
    pub q: f32,
    pub gain: f32,
}

impl Band {
    /// Anything outside these limits is not a band this headset reports.
    pub fn is_valid(&self) -> bool {
        (self.id as usize) < BANDS
            && self.kind <= 8
            && (10.0..=24000.0).contains(&self.frequency)
            && (0.01..=100.0).contains(&self.q)
            && (-24.0..=24.0).contains(&self.gain)
    }

    pub fn gain_db(&self) -> i8 {
        (self.gain.round() as i8).clamp(-GAIN_LIMIT, GAIN_LIMIT)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// No dongle is plugged in.
    #[default]
    NoDongle,
    /// A dongle is there, but this user may not open it.
    NoPermission,
    /// Another program holds the dongle.
    Busy,
    /// The dongle is there, but no headset answers through it.
    NoHeadset,
    /// The dongle accepts commands and never answers; replugging it helps.
    Stuck,
    Connected,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub link: Link,
    /// What the link goes through.
    pub device: Option<Device>,
    pub battery: Option<u8>,
    pub mic_muted: Option<bool>,
    /// 0 is all game, 20 is all chat.
    pub mix: Option<u8>,
    pub sidetone: Option<bool>,
    pub sidetone_level: Option<u8>,
    pub sidetone_max: Option<u8>,
    pub anc: Option<Anc>,
    pub filter: Option<Filter>,
    /// 0–5 are the built-in presets, 6–9 the custom slots.
    pub eq_index: Option<u8>,
    pub eq_custom: [Option<[Band; BANDS]>; CUSTOM_SLOTS as usize],
    /// Seconds; 0 is "Never".
    pub auto_off: Option<u16>,
    pub voice_prompt: Option<u8>,
    pub headset_fw: Option<String>,
    pub dongle_fw: Option<String>,
}

impl State {
    /// Curve of a preset or custom slot, if it is known yet.
    pub fn gains(&self, index: u8) -> Option<Gains> {
        if let Some((_, gains)) = PRESETS.get(index as usize) {
            return Some(*gains);
        }
        let slot = index.checked_sub(FACTORY_PRESETS)? as usize;
        let bands = self.eq_custom.get(slot)?.as_ref()?;
        Some(bands.map(|band| band.gain_db()))
    }

    /// Forgets everything that belongs to the headset, keeping the dongle's data.
    pub fn without_headset(&self, link: Link) -> Self {
        Self {
            link,
            device: self.device,
            dongle_fw: self.dongle_fw.clone(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Mix(u8),
    Sidetone(bool),
    SidetoneLevel(u8),
    Anc(Anc),
    Filter(Filter),
    EqSelect(u8),
    /// `slot` is the custom slot, 0–3.
    EqGain {
        slot: u8,
        band: u8,
        gain: i8,
    },
    AutoOff(u16),
    VoicePrompt(u8),
    /// Puts the dongle into pairing mode. Goes to the dongle, not the headset.
    PairDongle,
    FactoryReset,
}

impl Command {
    /// A newer command makes a queued one pointless when both set the same thing.
    pub fn replaces(&self, older: &Command) -> bool {
        use Command::*;
        match (self, older) {
            (
                EqGain { slot, band, .. },
                EqGain {
                    slot: old_slot,
                    band: old_band,
                    ..
                },
            ) => slot == old_slot && band == old_band,
            _ => std::mem::discriminant(self) == std::mem::discriminant(older),
        }
    }

    /// Shows the effect of the command before the headset has confirmed it.
    pub fn preview(&self, state: &mut State) {
        match *self {
            Command::Mix(value) => state.mix = Some(value),
            Command::Sidetone(on) => state.sidetone = Some(on),
            Command::SidetoneLevel(level) => state.sidetone_level = Some(level),
            Command::Anc(mode) => state.anc = Some(mode),
            Command::Filter(level) => state.filter = Some(level),
            Command::EqSelect(index) => state.eq_index = Some(index),
            Command::EqGain { slot, band, gain } => {
                if let Some(bands) = state
                    .eq_custom
                    .get_mut(slot as usize)
                    .and_then(Option::as_mut)
                    && let Some(band) = bands.get_mut(band as usize)
                {
                    band.gain = gain.into();
                }
            }
            Command::AutoOff(seconds) => state.auto_off = Some(seconds),
            Command::VoicePrompt(level) => state.voice_prompt = Some(level),
            Command::PairDongle | Command::FactoryReset => {}
        }
    }
}

/// Audeze's preset file: ten signed gains in dB, one byte each.
pub mod pnreq {
    use super::{BANDS, GAIN_LIMIT, Gains};

    pub fn encode(gains: &Gains) -> [u8; BANDS] {
        gains.map(|gain| gain as u8)
    }

    pub fn decode(bytes: &[u8]) -> Option<Gains> {
        let bytes: [u8; BANDS] = bytes.try_into().ok()?;
        let gains = bytes.map(|byte| byte as i8);
        gains
            .iter()
            .all(|gain| (-GAIN_LIMIT..=GAIN_LIMIT).contains(gain))
            .then_some(gains)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_files_round_trip_and_reject_damage() {
        let gains = PRESETS[4].1;
        let bytes = pnreq::encode(&gains);
        assert_eq!(bytes[..4], [0xfb, 0xfb, 0xfc, 0xfe]);
        assert_eq!(pnreq::decode(&bytes), Some(gains));
        assert_eq!(pnreq::decode(&bytes[..9]), None);
        assert_eq!(pnreq::decode(&[13; 10]), None);
    }

    #[test]
    fn only_edits_of_the_same_band_replace_each_other() {
        let edit = |slot, band| Command::EqGain {
            slot,
            band,
            gain: 1,
        };
        assert!(edit(0, 1).replaces(&edit(0, 1)));
        assert!(!edit(0, 1).replaces(&edit(0, 2)));
        assert!(!edit(0, 1).replaces(&edit(1, 1)));
        assert!(Command::Mix(3).replaces(&Command::Mix(9)));
        assert!(!Command::Mix(3).replaces(&Command::SidetoneLevel(3)));
    }
}
