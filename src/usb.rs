use std::time::Duration;

use rusb::{DeviceHandle, GlobalContext};

use crate::protocol::{Command, Framing, Preset, Report, Status};

const TINY: (u16, u16) = (0x3564, 0xfef0);
const MESSAGE_GUID: [u8; 16] = [
    0x91, 0x72, 0x1e, 0x9a, 0x43, 0x68, 0x83, 0x46, 0x6d, 0x92, 0x39, 0xbc, 0x79, 0x06, 0xee, 0x49,
];
const TIMEOUT: Duration = Duration::from_millis(750);
const ZOOM_ABSOLUTE: u16 = 0x0b00;
const PRESETS: u16 = 0x0700;

pub struct UsbCamera {
    handle: DeviceHandle<GlobalContext>,
    message_unit: u16,
    camera_terminal: u16,
    sequence: u16,
}

impl UsbCamera {
    fn devices() -> Result<Vec<rusb::Device<GlobalContext>>, String> {
        let devices = rusb::devices().map_err(|e| format!("Cannot enumerate USB devices ({e})"))?;
        Ok(devices
            .iter()
            .filter(|device| {
                device
                    .device_descriptor()
                    .is_ok_and(|desc| (desc.vendor_id(), desc.product_id()) == TINY)
            })
            .collect())
    }

    pub fn connected() -> Result<bool, String> {
        Ok(!Self::devices()?.is_empty())
    }

    pub fn open() -> Result<Self, String> {
        let mut matches = Self::devices()?.into_iter();
        let device = matches
            .next()
            .ok_or("No original OBSBOT Tiny (3564:fef0) found")?;
        if matches.next().is_some() {
            return Err("Multiple OBSBOT Tiny cameras found. Connect only one.".into());
        }
        let config = device
            .active_config_descriptor()
            .map_err(|e| format!("Cannot read the Tiny's USB configuration ({e})"))?;
        let (message_unit, camera_terminal) = config
            .interfaces()
            .flat_map(|interface| interface.descriptors())
            .filter(|desc| desc.class_code() == 0x0e && desc.sub_class_code() == 1)
            .find_map(|desc| control_indices(desc.interface_number(), desc.extra()))
            .ok_or("Missing OBSBOT message extension or camera terminal")?;
        // Endpoint zero works alongside the macOS video driver. Never detach it.
        let handle = device
            .open()
            .map_err(|e| format!("Cannot open the Tiny ({e})"))?;
        Ok(Self {
            handle,
            message_unit,
            camera_terminal,
            sequence: 0,
        })
    }

    fn read<const N: usize>(&self, request: u8, value: u16, index: u16) -> Result<[u8; N], String> {
        let mut data = [0; N];
        let size = self
            .handle
            .read_control(0xa1, request, value, index, &mut data, TIMEOUT)
            .map_err(|e| format!("Tiny read failed at {index:04x}/{value:04x} ({e})"))?;
        check_size(size, N)?;
        Ok(data)
    }

    fn write(&self, value: u16, index: u16, data: &[u8]) -> Result<(), String> {
        let size = self
            .handle
            .write_control(0x21, 0x01, value, index, data, TIMEOUT)
            .map_err(|e| format!("Tiny write failed at {index:04x}/{value:04x} ({e})"))?;
        check_size(size, data.len())
    }

    fn write_v0(&mut self, report: Report) -> Result<(), String> {
        self.write(0x0200, self.message_unit, &report)?;
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }

    fn zoom_value(&self, request: u8) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.read(
            request,
            ZOOM_ABSOLUTE,
            self.camera_terminal,
        )?))
    }
}

impl crate::Camera for UsbCamera {
    fn status(&mut self) -> Result<Status, String> {
        let report: Report = self.read(0x81, 0x0600, self.message_unit)?;
        Ok(Status::decode(&report))
    }

    fn send(&mut self, command: Command) -> Result<(), String> {
        self.write_v0(command.report(self.sequence))
    }

    fn set_framing(&mut self, mode: Framing) -> Result<(), String> {
        self.write_v0(mode.report(self.sequence))
    }

    fn reset_gimbal(&mut self) -> Result<(), String> {
        self.write_v0(crate::protocol::gimbal_reset(self.sequence))
    }

    fn presets(&mut self) -> Result<Vec<Preset>, String> {
        Preset::saved(&self.read(0x81, PRESETS, self.message_unit)?)
    }

    fn recall(&mut self, preset: Preset) -> Result<(), String> {
        self.write(PRESETS, self.message_unit, &preset.recall_report())
    }

    fn zoom(&mut self) -> Result<u16, String> {
        self.zoom_value(0x81)
    }

    fn set_zoom(&mut self, value: u16) -> Result<(), String> {
        let min = self.zoom_value(0x82)?;
        let max = self.zoom_value(0x83)?;
        let step = self.zoom_value(0x84)?;
        if !(min..=max).contains(&value) || step == 0 || !(value - min).is_multiple_of(step) {
            return Err(format!(
                "Unsupported zoom {value} (range {min}-{max}, step {step})"
            ));
        }
        self.write(ZOOM_ABSOLUTE, self.camera_terminal, &value.to_le_bytes())
    }
}

fn check_size(size: usize, expected: usize) -> Result<(), String> {
    if size != expected {
        return Err(format!(
            "Incomplete Tiny transfer ({size} of {expected} bytes)"
        ));
    }
    Ok(())
}

// Walk class-specific descriptors by bLength. The Tiny has two extension units.
fn control_indices(interface: u8, mut extra: &[u8]) -> Option<(u16, u16)> {
    let mut unit = None;
    let mut terminal = None;
    while let Some(&len) = extra.first() {
        if len < 3 {
            return None;
        }
        let (desc, rest) = extra.split_at_checked(usize::from(len))?;
        if desc[1..3] == [0x24, 0x06] && desc.get(4..20) == Some(&MESSAGE_GUID) {
            unit = Some(u16::from_be_bytes([desc[3], interface]));
        }
        // VC_INPUT_TERMINAL, wTerminalType = ITT_CAMERA (0x0201).
        if desc[1..3] == [0x24, 0x02] && desc.get(4..6) == Some(&[1, 2]) {
            terminal = Some(u16::from_be_bytes([desc[3], interface]));
        }
        extra = rest;
    }
    Some((unit?, terminal?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_message_unit_by_guid_and_preserves_interface_number() {
        let mut descriptors = vec![3, 0x24, 1, 6, 0x24, 2, 1, 1, 2, 20, 0x24, 6, 6];
        descriptors.extend([0; 16]);
        assert_eq!(control_indices(0, &descriptors), None);
        descriptors.extend([27, 0x24, 6, 2]);
        descriptors.extend(MESSAGE_GUID);
        descriptors.extend([7, 1, 6, 2, 255, 255, 0]);
        assert_eq!(control_indices(0, &descriptors), Some((0x0200, 0x0100)));
        assert_eq!(control_indices(4, &descriptors), Some((0x0204, 0x0104)));
        assert_eq!(control_indices(0, &descriptors[9..]), None);
    }

    #[test]
    fn malformed_descriptors_are_rejected() {
        for bytes in [&[][..], &[0], &[2, 0x24], &[3, 0x24, 6], &[27, 0x24, 6, 2]] {
            assert_eq!(control_indices(0, bytes), None);
        }
    }

    #[test]
    fn short_transfers_are_errors() {
        assert!(check_size(59, 60).is_err());
        assert!(check_size(60, 60).is_ok());
        assert!(check_size(1, 2).is_err());
    }
}
