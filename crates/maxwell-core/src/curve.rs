//! Custom equalizer curves as the Maxwell and Maxwell 2 store them.
//!
//! Each of the four slots has two records: the slider positions, which programs
//! show, and the filters calculated from them, which the headset plays. The formats
//! and the calculation come from audezeforlinux (MIT, see `NOTICE`), where they were
//! compared with records of real headsets and of Audeze's own app.

use crate::model::*;
use std::f64::consts::PI;

pub const SLIDERS_LEN: usize = 185;
pub const FILTERS_LEN: usize = 844;

const SLIDERS_HEADER: usize = 5;
const SLIDER_LEN: usize = 18;
const GAIN_AT: usize = 6;

const FILTERS_HEADER: [u8; 4] = [4, 0, 0, 0];
const BLOCK_LEN: usize = 210;
const BLOCK_KIND: u16 = 0x67;
/// The sample rates there are filters for, with the number each has in the record.
const RATES: [(u16, f64); 4] = [(1, 44100.0), (2, 48000.0), (5, 88200.0), (6, 96000.0)];
const Q: f64 = 2.0;
/// The first filter is this much quieter, and the output louder again.
const HEADROOM: f64 = 1.19;

pub fn sliders_key(slot: u8) -> u16 {
    0xef00 + u16::from(slot)
}

pub fn filters_key(slot: u8) -> u16 {
    0xe42c + u16::from(slot)
}

/// The bands in a slider record, or `None` if another program stored something
/// there that ten sliders cannot show.
pub fn read_sliders(record: &[u8]) -> Option<[Band; BANDS]> {
    if record.len() != SLIDERS_LEN {
        return None;
    }
    let mut bands = [Band {
        id: 0,
        kind: 0,
        frequency: 0.0,
        q: Q as f32,
        gain: 0.0,
    }; BANDS];
    let records = record[SLIDERS_HEADER..].as_chunks::<SLIDER_LEN>().0;
    for (i, (band, bytes)) in bands.iter_mut().zip(records).enumerate() {
        let hundredths = |at: usize| {
            i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        band.id = i as u8;
        band.frequency = hundredths(2) as f32 / 100.0;
        band.gain = hundredths(GAIN_AT) as f32 / 100.0;
        if band.frequency != f32::from(BAND_FREQUENCIES[i]) || !band.is_valid() {
            return None;
        }
    }
    Some(bands)
}

/// Changes the gains in a slider record and leaves everything else as it was.
pub fn write_sliders(record: &mut [u8], gains: &Gains) {
    let records = record[SLIDERS_HEADER..].as_chunks_mut::<SLIDER_LEN>().0;
    for (bytes, gain) in records.iter_mut().zip(gains) {
        bytes[GAIN_AT..GAIN_AT + 4].copy_from_slice(&(i32::from(*gain) * 100).to_le_bytes());
    }
}

/// A slider record as it leaves the factory, with these gains.
pub fn new_sliders(gains: &Gains) -> Vec<u8> {
    let mut record = vec![1, 0, 0, 0, 0];
    for frequency in BAND_FREQUENCIES.map(i32::from) {
        record.extend(0x0201_u16.to_le_bytes());
        // Hundredths of the frequency, the gain, the bandwidth and the Q.
        for value in [frequency * 100, 0, frequency * 50, (Q * 100.0) as i32] {
            record.extend(value.to_le_bytes());
        }
    }
    write_sliders(&mut record, gains);
    record
}

/// Whether a filter record has the layout `filters` produces.
pub fn are_filters(record: &[u8]) -> bool {
    record.len() == FILTERS_LEN
        && record[..4] == FILTERS_HEADER
        && record[4..]
            .as_chunks::<BLOCK_LEN>()
            .0
            .iter()
            .zip(RATES)
            .all(|(block, (rate_id, _))| block[..6] == block_header(rate_id))
}

fn block_header(rate_id: u16) -> [u8; 6] {
    let [rate, _] = rate_id.to_le_bytes();
    [rate, 0, BLOCK_KIND as u8, 0, BANDS as u8, 0]
}

/// The filter record for these gains, the same as Audeze's app would store.
pub fn filters(gains: &Gains) -> Vec<u8> {
    // Loudest first; equal ones stay in order of frequency.
    let mut order: Vec<usize> = (0..BANDS).collect();
    order.sort_by_key(|band| -gains[*band]);

    let mut record = FILTERS_HEADER.to_vec();
    for (rate_id, rate) in RATES {
        record.extend(block_header(rate_id));
        let mut output = HEADROOM;
        for (position, band) in order.iter().enumerate() {
            let [b0, b1, b2, a1, a2] = peak(BAND_FREQUENCIES[*band].into(), rate, gains[*band]);
            // The words cannot hold strong boosts: those are scaled down here and made
            // up for in the output gain.
            let excess = b0.abs().max(b2.abs()).max(b1.abs() / 2.0).max(1.0);
            output *= excess;
            let mut scale = 1.0 / excess;
            if position == 0 {
                scale /= HEADROOM;
            }
            for (value, bits) in [
                (b0 * scale, 23),
                (b1 * scale, 22),
                (b2 * scale, 23),
                (a1, 22),
                (a2, 23),
            ] {
                record.extend(word(value, bits));
            }
        }
        record.extend(word(output, 18));
    }
    record
}

/// A peaking filter from the Audio EQ Cookbook, as b0, b1, b2, a1, a2 with a0 = 1.
fn peak(frequency: f64, rate: f64, gain: i8) -> [f64; 5] {
    let amplitude = 10_f64.powf(f64::from(gain) / 40.0);
    let omega = 2.0 * PI * frequency / rate;
    let alpha = omega.sin() / (2.0 * Q);
    let a0 = 1.0 + alpha / amplitude;
    let middle = -2.0 * omega.cos() / a0;
    [
        (1.0 + alpha * amplitude) / a0,
        middle,
        (1.0 - alpha * amplitude) / a0,
        middle,
        (1.0 - alpha / amplitude) / a0,
    ]
}

/// A signed 24-bit number with this many fractional bits, in the DSP's byte order.
fn word(value: f64, fraction_bits: u32) -> [u8; 4] {
    const LIMIT: f64 = (1 << 23) as f64;
    let scaled = (value * f64::from(1 << fraction_bits)).round_ties_even();
    let [low, middle, high, _] = (scaled.clamp(-LIMIT, LIMIT - 1.0) as i32).to_le_bytes();
    [middle, high, 0, low]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FNV-1a, enough to compare with a known record without storing 844 bytes of it.
    fn hash(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    // Checksums of the records in audezeforlinux's tests.
    const FLAT: u64 = 0x0d3d_4b75_a83e_b22b;
    const CUT: u64 = 0xa410_8042_8530_dbac;
    const APP: u64 = 0x060c_8ff7_ffd7_1d5e;
    const FLAT_SLIDERS: u64 = 0x76ff_cca5_69c6_64d5;

    const APP_GAINS: Gains = [5, 3, 1, 2, 6, 2, 1, 3, 6, 7];

    #[test]
    fn filters_match_records_of_real_headsets() {
        for (gains, expected) in [
            // The factory's flat record of a Maxwell 2 (3329:4b28).
            ([0; BANDS], FLAT),
            ([0, 0, 0, 0, 0, -12, -12, -12, -12, 0], CUT),
            // Saved by Audeze's own app on a Maxwell (3329:4b18).
            (APP_GAINS, APP),
        ] {
            let record = filters(&gains);
            assert!(are_filters(&record));
            assert_eq!(hash(&record), expected, "{gains:?}");
        }
        assert_eq!(hash(&new_sliders(&[0; BANDS])), FLAT_SLIDERS);
    }

    #[test]
    fn every_extreme_can_be_stored() {
        for gains in [
            [12; BANDS],
            [-12; BANDS],
            [12, -12, 12, -12, 12, -12, 12, -12, 12, -12],
        ] {
            assert!(are_filters(&filters(&gains)));
        }
    }

    #[test]
    fn sliders_change_only_their_gains() {
        let mut record = new_sliders(&APP_GAINS);
        assert_eq!(
            read_sliders(&record).unwrap().map(|band| band.gain_db()),
            APP_GAINS
        );
        // Something in the record that this program does not know about.
        record[1] = 7;
        write_sliders(&mut record, &[0; BANDS]);
        assert_eq!(record[1], 7);
        record[1] = 0;
        assert_eq!(record, new_sliders(&[0; BANDS]));
    }

    #[test]
    fn records_from_other_programs_are_left_alone() {
        let mut parametric = new_sliders(&[0; BANDS]);
        parametric[7..11].copy_from_slice(&4500_i32.to_le_bytes());
        assert_eq!(read_sliders(&parametric), None);
        assert_eq!(read_sliders(&parametric[..180]), None);
        let mut strange = filters(&[0; BANDS]);
        strange[4] = 9;
        assert!(!are_filters(&strange));
    }
}
