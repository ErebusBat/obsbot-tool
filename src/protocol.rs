use std::fmt;

pub const REPORT_SIZE: usize = 60;
pub type Report = [u8; REPORT_SIZE];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Activate,
    Sleep,
    Lock,
    Unlock,
}

impl Command {
    // See docs/tiny.md for the derivation and USB request layout.
    pub fn report(self, sequence: u16) -> Report {
        let (route, command, payload): (u8, u16, &[u8]) = match self {
            Self::Activate => (0xe1, 0x13c2, &[1, 1]),
            Self::Sleep => (0xe1, 0x13c2, &[1, 3]),
            Self::Lock => (0xe3, 0x3067, &[0]),
            Self::Unlock => (0xe3, 0x3066, &[]),
        };
        v0_frame(sequence, route, command, payload)
    }
}

// The Tiny's USB values differ from Center's OSC numbering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Framing {
    Standard = 0,
    Headroom = 1,
    Motion = 2,
}

impl Framing {
    pub fn report(self, sequence: u16) -> Report {
        v0_frame(sequence, 0xe3, 0x3091, &[self as u8])
    }
}

// Center's Reset Gimbal recalls the boot position. It has no status flag.
pub fn gimbal_reset(sequence: u16) -> Report {
    v0_frame(sequence, 0xe3, 0x303a, &[])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Preset(u8);

impl Preset {
    pub fn from_slot(slot: u8) -> Option<Self> {
        match slot {
            1..=3 => Some(Self(slot - 1)),
            _ => None,
        }
    }

    pub fn slot(self) -> u8 {
        self.0 + 1
    }

    // The original Tiny returns a count and nine-byte records, in storage
    // order. The first byte of each record identifies the slot.
    pub fn saved(report: &Report) -> Result<Vec<Self>, String> {
        let count = usize::from(report[0]);
        if count > 3 {
            return Err("Unrecognized Tiny preset list".into());
        }
        let mut saved = Vec::with_capacity(count);
        for record in report[1..].chunks_exact(9).take(count) {
            let id = record[0];
            if id > 2 || saved.contains(&Self(id)) {
                return Err("Invalid or duplicate Tiny preset ID".into());
            }
            saved.push(Self(id));
        }
        saved.sort_unstable();
        Ok(saved)
    }

    pub fn recall_report(self) -> Report {
        let mut report = [0; REPORT_SIZE];
        report[..2].copy_from_slice(&[0x03, self.0]);
        report
    }
}

fn v0_frame(sequence: u16, route: u8, command: u16, payload: &[u8]) -> Report {
    let mut frame = [0; REPORT_SIZE];
    let len = 12 + payload.len();
    frame[0] = 0xaa;
    frame[1..3].copy_from_slice(&(len as u16).to_be_bytes());
    frame[3] = 0x10;
    frame[4..6].copy_from_slice(&sequence.to_be_bytes());
    frame[9] = route;
    frame[10..12].copy_from_slice(&command.to_be_bytes());
    frame[12..len].copy_from_slice(payload);
    // Both checksum bytes are still zero. USB padding is outside the frame.
    let checksum = crc16(&frame[..len]);
    frame[6..8].copy_from_slice(&checksum.to_be_bytes());
    frame
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    power: u8,
    tracking: u8,
}

impl Status {
    pub fn decode(report: &Report) -> Self {
        Self {
            power: report[9],
            tracking: report[0],
        }
    }

    pub fn matches(self, command: Command) -> bool {
        match command {
            Command::Activate => self.power == 1,
            Command::Sleep => self.power == 3,
            Command::Lock => self.power == 1 && self.tracking == 1,
            Command::Unlock => self.power == 1 && self.tracking == 0,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.power {
            1 => write!(f, "power=awake")?,
            // The camera can retain the previous tracking flag in sleep.
            3 => return write!(f, "power=asleep tracking=inactive"),
            value => write!(f, "power=unknown({value})")?,
        }
        match self.tracking {
            0 => write!(f, " tracking=unlocked"),
            1 => write!(f, " tracking=locked"),
            value => write!(f, " tracking=unknown({value})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_slots_are_one_based_and_independent_of_storage_order() {
        let mut report = [0; REPORT_SIZE];
        report[0] = 2;
        report[1] = 2;
        report[10] = 0;
        let saved = Preset::saved(&report).unwrap();
        assert_eq!(saved, [Preset(0), Preset(2)]);
        for slot in 1..=3 {
            let preset = Preset::from_slot(slot).unwrap();
            assert_eq!(preset.slot(), slot);
            let data = preset.recall_report();
            assert_eq!(data[..2], [3, slot - 1]);
            assert_eq!(data[2..], [0; 58]);
        }
        assert_eq!(Preset::from_slot(0), None);
        assert_eq!(Preset::from_slot(4), None);
    }

    #[test]
    fn malformed_preset_lists_are_rejected() {
        let mut report = [0; REPORT_SIZE];
        assert!(Preset::saved(&report).unwrap().is_empty());
        report[0] = 2;
        assert!(Preset::saved(&report).is_err());
        report[10] = 3;
        assert!(Preset::saved(&report).is_err());
        report[0] = 0xaa;
        assert!(Preset::saved(&report).is_err());
    }

    #[test]
    fn reset_recalls_boot_position_with_no_payload() {
        let report = gimbal_reset(0);
        assert_eq!(
            &report[..12],
            &[0xaa, 0, 12, 0x10, 0, 0, 0x3e, 0x68, 0, 0xe3, 0x30, 0x3a]
        );
        assert_eq!(report[12..], [0; 48]);
    }

    #[test]
    fn frames_match_independent_table_based_checksums_and_zero_padding() {
        let cases: &[(Command, &[u8])] = &[
            (
                Command::Activate,
                &[
                    0xaa, 0, 14, 0x10, 0, 0, 0x7d, 0x9a, 0, 0xe1, 0x13, 0xc2, 1, 1,
                ],
            ),
            (
                Command::Sleep,
                &[
                    0xaa, 0, 14, 0x10, 0, 0, 0xbc, 0x1b, 0, 0xe1, 0x13, 0xc2, 1, 3,
                ],
            ),
            (
                Command::Lock,
                &[0xaa, 0, 13, 0x10, 0, 0, 0x3d, 0x43, 0, 0xe3, 0x30, 0x67, 0],
            ),
            (
                Command::Unlock,
                &[0xaa, 0, 12, 0x10, 0, 0, 0x07, 0x68, 0, 0xe3, 0x30, 0x66],
            ),
        ];
        for &(command, expected) in cases {
            let report = command.report(0);
            assert_eq!(&report[..expected.len()], expected);
            assert!(report[expected.len()..].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn second_frame_includes_the_sequence_in_its_checksum() {
        assert_eq!(Command::Unlock.report(1)[4..8], [0, 1, 0xc7, 0x78]);
        assert_eq!(gimbal_reset(1)[4..8], [0, 1, 0xfe, 0x78]);
    }

    #[test]
    fn power_and_tracking_are_separate_fields() {
        let mut report = [0; REPORT_SIZE];
        report[9] = 1;
        let awake = Status::decode(&report);
        assert!(awake.matches(Command::Activate));
        assert!(awake.matches(Command::Unlock));
        assert!(!awake.matches(Command::Lock));
        report[0] = 1;
        let locked = Status::decode(&report);
        assert!(locked.matches(Command::Lock));
        assert_eq!(locked.to_string(), "power=awake tracking=locked");
        report[9] = 3;
        let asleep = Status::decode(&report);
        assert!(asleep.matches(Command::Sleep));
        assert!(!asleep.matches(Command::Lock));
        assert_eq!(asleep.to_string(), "power=asleep tracking=inactive");
    }

    #[test]
    fn unexpected_values_do_not_confirm_a_command() {
        let status = Status::decode(&[0xff; REPORT_SIZE]);
        assert_eq!(
            status.to_string(),
            "power=unknown(255) tracking=unknown(255)"
        );
        for command in [
            Command::Activate,
            Command::Sleep,
            Command::Lock,
            Command::Unlock,
        ] {
            assert!(!status.matches(command));
        }
    }
}
