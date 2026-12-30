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
    // Each invocation sends at most one V0 frame, starting at sequence zero.
    // See docs/tiny.md for the derivation and USB request layout.
    pub fn report(self) -> Report {
        let (route, command, payload): (u8, u16, &[u8]) = match self {
            Self::Activate => (0xe1, 0x13c2, &[1, 1]),
            Self::Sleep => (0xe1, 0x13c2, &[1, 3]),
            Self::Lock => (0xe3, 0x3067, &[0]),
            Self::Unlock => (0xe3, 0x3066, &[]),
        };
        v0_frame(route, command, payload)
    }
}

// Center's Reset Gimbal recalls the boot position. It has no status flag.
pub fn gimbal_reset() -> Report {
    v0_frame(0xe3, 0x303a, &[])
}

fn v0_frame(route: u8, command: u16, payload: &[u8]) -> Report {
    let mut frame = [0; REPORT_SIZE];
    let len = 12 + payload.len();
    frame[0] = 0xaa;
    frame[1..3].copy_from_slice(&(len as u16).to_be_bytes());
    frame[3] = 0x10;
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
    fn reset_recalls_boot_position_with_no_payload() {
        let report = gimbal_reset();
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
            let report = command.report();
            assert_eq!(&report[..expected.len()], expected);
            assert!(report[expected.len()..].iter().all(|b| *b == 0));
        }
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
