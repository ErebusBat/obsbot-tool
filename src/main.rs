mod protocol;
mod usb;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use protocol::{Command, Status};
use usb::UsbCamera;

trait Camera {
    fn status(&mut self) -> Result<Status, String>;
    fn send(&mut self, command: Command) -> Result<(), String>;
}

const HELP: &str = "\
Control one original OBSBOT Tiny over USB.

Usage: obsbot-tool <command>

  status     Read power and AI tracking state
  activate   Wake the camera (alias: wake)
  sleep      Put the camera to sleep
  lock       Ask AI tracking to acquire a subject
  unlock     Release the tracking target

Lock and unlock leave optical focus alone.";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let command = match (arg.as_deref().and_then(|s| s.to_str()), args.next()) {
        (Some("-h" | "--help" | "help"), None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        (Some("status"), None) => None,
        (Some("activate" | "wake"), None) => Some(Command::Activate),
        (Some("sleep"), None) => Some(Command::Sleep),
        (Some("lock"), None) => Some(Command::Lock),
        (Some("unlock"), None) => Some(Command::Unlock),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };

    match UsbCamera::open().and_then(|mut camera| run(&mut camera, command)) {
        Ok(status) => {
            println!("{status}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("obsbot-tool: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(camera: &mut impl Camera, command: Option<Command>) -> Result<Status, String> {
    let status = camera.status()?;
    let Some(command) = command else {
        return Ok(status);
    };
    if status.matches(command) {
        return Ok(status);
    }
    if matches!(command, Command::Lock | Command::Unlock) && !status.matches(Command::Activate) {
        return Err(format!(
            "Activate the camera before changing tracking ({status})"
        ));
    }

    camera.send(command)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let status = camera
            .status()
            .map_err(|e| format!("Sent {command:?} but could not verify it. {e}"))?;
        if status.matches(command) {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let hint = if command == Command::Lock {
                " Check that a subject is in view."
            } else {
                ""
            };
            return Err(format!(
                "Camera did not confirm {command:?} ({status}).{hint}"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::REPORT_SIZE;

    #[derive(Default)]
    struct FakeCamera {
        readings: std::collections::VecDeque<Status>,
        sent: Vec<Command>,
    }

    impl Camera for FakeCamera {
        fn status(&mut self) -> Result<Status, String> {
            self.readings
                .pop_front()
                .ok_or_else(|| "disconnected".into())
        }

        fn send(&mut self, command: Command) -> Result<(), String> {
            self.sent.push(command);
            Ok(())
        }
    }

    fn reading(power: u8, tracking: u8) -> Status {
        let mut report = [0; REPORT_SIZE];
        report[0] = tracking;
        report[9] = power;
        Status::decode(&report)
    }

    #[test]
    fn status_and_repeated_requests_do_not_write() {
        let mut camera = FakeCamera::default();
        for command in [None, Some(Command::Activate), Some(Command::Lock)] {
            camera.readings.push_back(reading(1, 1));
            assert_eq!(run(&mut camera, command), Ok(reading(1, 1)));
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn tracking_never_wakes_a_sleeping_camera() {
        let mut camera = FakeCamera::default();
        for command in [Command::Lock, Command::Unlock] {
            camera.readings.push_back(reading(3, 1));
            assert!(run(&mut camera, Some(command)).is_err());
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn a_delayed_transition_does_not_resend_the_command() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 0)]);
        assert_eq!(run(&mut camera, Some(Command::Activate)), Ok(reading(1, 0)));
        assert_eq!(camera.sent, [Command::Activate]);
    }

    #[test]
    fn a_successful_transfer_without_readback_is_not_success() {
        let mut camera = FakeCamera::default();
        camera.readings.push_back(reading(1, 1));
        let error = run(&mut camera, Some(Command::Unlock)).unwrap_err();
        assert!(error.contains("could not verify"));
        assert_eq!(camera.sent, [Command::Unlock]);
    }
}
