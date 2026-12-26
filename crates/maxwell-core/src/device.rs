//! The headsets this program knows and how their control channels differ.
//!
//! The product IDs come from AudezeOverlay, audezeforlinux and HeadsetControl.

pub const VENDOR: u16 = 0x3329;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Maxwell,
    Maxwell2,
    Maxwell2Anc,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Model::Maxwell => "Maxwell",
            Model::Maxwell2 => "Maxwell 2",
            Model::Maxwell2Anc => "Maxwell 2 ANC",
        }
    }

    pub fn has_anc(self) -> bool {
        self == Model::Maxwell2Anc
    }

    /// Whether custom equalizer curves are records in the headset's storage (see
    /// `curve`). The Maxwell 2 ANC has commands to change single bands instead.
    pub fn stores_curves(self) -> bool {
        self != Model::Maxwell2Anc
    }
}

/// Something on USB that a headset can be controlled through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub product: u16,
    pub model: Model,
    /// The headset itself on a USB cable, rather than its dongle.
    pub wired: bool,
}

const fn device(product: u16, model: Model, wired: bool) -> Device {
    Device {
        product,
        model,
        wired,
    }
}

pub const DEVICES: [Device; 12] = [
    device(0x4b18, Model::Maxwell, false),
    device(0x4b19, Model::Maxwell, false),
    device(0x4b1a, Model::Maxwell, true),
    device(0x4b1e, Model::Maxwell, true),
    device(0x4b28, Model::Maxwell2, false),
    device(0x4b29, Model::Maxwell2, false),
    device(0x4b2a, Model::Maxwell2, true),
    device(0x4b2e, Model::Maxwell2, true),
    device(0x4ba8, Model::Maxwell2Anc, false),
    device(0x4ba9, Model::Maxwell2Anc, false),
    device(0x4baa, Model::Maxwell2Anc, true),
    device(0x4bae, Model::Maxwell2Anc, true),
];

impl Device {
    pub fn from_product(product: u16) -> Option<Self> {
        DEVICES.into_iter().find(|device| device.product == product)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the rule nobody could open the headset, and an extra ID in it would
    /// promise support that is not there.
    #[test]
    fn the_usb_rules_name_exactly_these_devices() {
        let rules = include_str!("../../../packaging/70-audeze-app.rules");
        let listed = |subsystem: &str| -> Vec<u16> {
            let line = rules
                .lines()
                .find(|line| line.contains(&format!("SUBSYSTEM==\"{subsystem}\"")))
                .unwrap();
            assert!(line.contains(&format!("ATTRS{{idVendor}}==\"{VENDOR:04x}\"")));
            let ids = line.split("ATTRS{idProduct}==\"").nth(1).unwrap();
            let ids = ids.split('"').next().unwrap().split('|');
            ids.map(|id| u16::from_str_radix(id, 16).unwrap()).collect()
        };
        let all = DEVICES.map(|device| device.product);
        assert_eq!(listed("hidraw"), all);
        let dongles = DEVICES.iter().filter(|device| !device.wired);
        let dongles: Vec<u16> = dongles.map(|device| device.product).collect();
        assert_eq!(listed("sound"), dongles);
    }
}
