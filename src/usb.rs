use std::time::Duration;

use rusb::{DeviceHandle, GlobalContext};

use crate::protocol::{Command, REPORT_SIZE, Status};

const TINY: (u16, u16) = (0x3564, 0xfef0);
const MESSAGE_GUID: [u8; 16] = [
    0x91, 0x72, 0x1e, 0x9a, 0x43, 0x68, 0x83, 0x46, 0x6d, 0x92, 0x39, 0xbc, 0x79, 0x06, 0xee, 0x49,
];
const TIMEOUT: Duration = Duration::from_millis(750);

pub struct UsbCamera {
    handle: DeviceHandle<GlobalContext>,
    index: u16,
}

impl UsbCamera {
    pub fn open() -> Result<Self, String> {
        let devices = rusb::devices().map_err(|e| format!("Cannot enumerate USB devices ({e})"))?;
        let mut matches = devices.iter().filter(|device| {
            device
                .device_descriptor()
                .is_ok_and(|desc| (desc.vendor_id(), desc.product_id()) == TINY)
        });
        let device = matches
            .next()
            .ok_or("No original OBSBOT Tiny (3564:fef0) found")?;
        if matches.next().is_some() {
            return Err("Multiple OBSBOT Tiny cameras found. Connect only one.".into());
        }
        let config = device
            .active_config_descriptor()
            .map_err(|e| format!("Cannot read the Tiny's USB configuration ({e})"))?;
        let index = config
            .interfaces()
            .flat_map(|interface| interface.descriptors())
            .filter(|desc| desc.class_code() == 0x0e && desc.sub_class_code() == 1)
            .find_map(|desc| message_index(desc.interface_number(), desc.extra()))
            .ok_or("Missing OBSBOT message extension on the VideoControl interface")?;
        // Endpoint zero works alongside the macOS video driver. Never detach it.
        let handle = device
            .open()
            .map_err(|e| format!("Cannot open the Tiny ({e})"))?;
        Ok(Self { handle, index })
    }
}

impl crate::Camera for UsbCamera {
    fn status(&mut self) -> Result<Status, String> {
        let mut report = [0; REPORT_SIZE];
        let size = self
            .handle
            .read_control(0xa1, 0x81, 0x0600, self.index, &mut report, TIMEOUT)
            .map_err(|e| format!("Cannot read Tiny status ({e})"))?;
        check_size(size)?;
        Ok(Status::decode(&report))
    }

    fn send(&mut self, command: Command) -> Result<(), String> {
        let size = self
            .handle
            .write_control(0x21, 0x01, 0x0200, self.index, &command.report(), TIMEOUT)
            .map_err(|e| format!("Cannot send {command:?} to the Tiny ({e})"))?;
        check_size(size)
    }
}

fn check_size(size: usize) -> Result<(), String> {
    if size != REPORT_SIZE {
        return Err(format!(
            "Incomplete Tiny transfer ({size} of {REPORT_SIZE} bytes)"
        ));
    }
    Ok(())
}

// Walk class-specific descriptors by bLength. The Tiny has two extension units.
fn message_index(interface: u8, mut extra: &[u8]) -> Option<u16> {
    while let Some(&len) = extra.first() {
        if len < 3 {
            return None;
        }
        let (desc, rest) = extra.split_at_checked(usize::from(len))?;
        if desc[1..3] == [0x24, 0x06] && desc.get(4..20) == Some(&MESSAGE_GUID) {
            return Some(u16::from_be_bytes([desc[3], interface]));
        }
        extra = rest;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_message_unit_by_guid_and_preserves_interface_number() {
        let mut descriptors = vec![3, 0x24, 1, 20, 0x24, 6, 6];
        descriptors.extend([0; 16]);
        assert_eq!(message_index(0, &descriptors), None);
        descriptors.extend([27, 0x24, 6, 2]);
        descriptors.extend(MESSAGE_GUID);
        descriptors.extend([7, 1, 6, 2, 255, 255, 0]);
        assert_eq!(message_index(0, &descriptors), Some(0x0200));
        assert_eq!(message_index(4, &descriptors), Some(0x0204));
    }

    #[test]
    fn malformed_descriptors_are_rejected() {
        for bytes in [&[][..], &[0], &[2, 0x24], &[3, 0x24, 6], &[27, 0x24, 6, 2]] {
            assert_eq!(message_index(0, bytes), None);
        }
    }

    #[test]
    fn short_transfers_are_errors() {
        assert!(check_size(59).is_err());
        assert!(check_size(60).is_ok());
    }
}
