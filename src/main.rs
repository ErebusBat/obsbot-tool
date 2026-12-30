mod protocol;
mod usb;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use protocol::{Command, Status};
use usb::UsbCamera;

trait Camera {
    fn status(&mut self) -> Result<Status, String>;
    fn send(&mut self, command: Command) -> Result<(), String>;
    fn zoom(&mut self) -> Result<u16, String>;
    fn set_zoom(&mut self, value: u16) -> Result<(), String>;
    fn reset_gimbal(&mut self) -> Result<(), String>;
}

const HELP: &str = "\
Control one original OBSBOT Tiny over USB.

Usage: obsbot-tool <command> [value]

  status     Read power and AI tracking state
  activate   Wake the camera (alias: wake)
  sleep      Put the camera to sleep
  lock       Ask AI tracking to acquire a subject
  unlock     Release the tracking target
  zoom [N]   Read zoom or set it to N percent of the range (0-100)
  gimbal reset  Return to the camera's startup position

Lock and unlock leave optical focus alone.";

#[derive(Debug, PartialEq)]
enum Action {
    Help,
    Status,
    Control(Command),
    Zoom(Option<u16>),
    GimbalReset,
}

fn parse(args: &[&str]) -> Result<Action, &'static str> {
    match args {
        ["-h" | "--help" | "help"] => Ok(Action::Help),
        ["status"] => Ok(Action::Status),
        ["activate" | "wake"] => Ok(Action::Control(Command::Activate)),
        ["sleep"] => Ok(Action::Control(Command::Sleep)),
        ["lock"] => Ok(Action::Control(Command::Lock)),
        ["unlock"] => Ok(Action::Control(Command::Unlock)),
        ["gimbal", "reset"] => Ok(Action::GimbalReset),
        ["zoom"] => Ok(Action::Zoom(None)),
        ["zoom", value] => value
            .parse::<u16>()
            .ok()
            .filter(|n| *n <= 100)
            .map(|n| Action::Zoom(Some(n)))
            .ok_or("Zoom must be an integer from 0 to 100."),
        _ => Err("Expected a command with the arguments shown below."),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    let action = match parse(&words) {
        Ok(Action::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(action) => action,
        Err(error) => {
            eprintln!("{error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };

    match UsbCamera::open().and_then(|mut camera| run(&mut camera, action)) {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("obsbot-tool: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(camera: &mut impl Camera, action: Action) -> Result<String, String> {
    match action {
        Action::Help => Ok(HELP.into()),
        Action::Status => Ok(camera.status()?.to_string()),
        Action::Control(command) => control(camera, command).map(|s| s.to_string()),
        Action::GimbalReset => {
            require_awake(camera.status()?)?;
            camera.reset_gimbal()?;
            Ok("gimbal=reset-requested".into())
        }
        Action::Zoom(target) => {
            // A sleeping Tiny returns zero even when it will resume zoomed in.
            require_awake(camera.status()?)?;
            let current = camera.zoom()?;
            if let Some(value) = target.filter(|&n| n != current) {
                camera.set_zoom(value)?;
                wait_for("zoom", || camera.zoom(), |&n| n == value, "")?;
            }
            Ok(format!("zoom={}", target.unwrap_or(current)))
        }
    }
}

fn require_awake(status: Status) -> Result<(), String> {
    if !status.matches(Command::Activate) {
        return Err(format!("Activate the camera first ({status})"));
    }
    Ok(())
}

fn control(camera: &mut impl Camera, command: Command) -> Result<Status, String> {
    let status = camera.status()?;
    if status.matches(command) {
        return Ok(status);
    }
    if matches!(command, Command::Lock | Command::Unlock) {
        require_awake(status)?;
    }
    camera.send(command)?;
    let hint = if command == Command::Lock {
        " Check that a subject is in view."
    } else {
        ""
    };
    wait_for(
        &format!("{command:?}"),
        || camera.status(),
        |s| s.matches(command),
        hint,
    )
}

fn wait_for<T: std::fmt::Display>(
    name: &str,
    mut read: impl FnMut() -> Result<T, String>,
    matches: impl Fn(&T) -> bool,
    hint: &str,
) -> Result<T, String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let status = read().map_err(|e| format!("Sent {name} but could not verify it. {e}"))?;
        if matches(&status) {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(format!("Camera did not confirm {name} ({status}).{hint}"));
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
        zoom: u16,
        zoom_writes: Vec<u16>,
        resets: usize,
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

        fn zoom(&mut self) -> Result<u16, String> {
            Ok(self.zoom)
        }

        fn set_zoom(&mut self, value: u16) -> Result<(), String> {
            self.zoom_writes.push(value);
            self.zoom = value;
            Ok(())
        }

        fn reset_gimbal(&mut self) -> Result<(), String> {
            self.resets += 1;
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
        for action in [
            Action::Status,
            Action::Control(Command::Activate),
            Action::Control(Command::Lock),
        ] {
            camera.readings.push_back(reading(1, 1));
            assert_eq!(run(&mut camera, action), Ok(reading(1, 1).to_string()));
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn tracking_never_wakes_a_sleeping_camera() {
        let mut camera = FakeCamera::default();
        for command in [Command::Lock, Command::Unlock] {
            camera.readings.push_back(reading(3, 1));
            assert!(control(&mut camera, command).is_err());
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn a_delayed_transition_does_not_resend_the_command() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 0)]);
        assert_eq!(control(&mut camera, Command::Activate), Ok(reading(1, 0)));
        assert_eq!(camera.sent, [Command::Activate]);
    }

    #[test]
    fn a_successful_transfer_without_readback_is_not_success() {
        let mut camera = FakeCamera::default();
        camera.readings.push_back(reading(1, 1));
        let error = control(&mut camera, Command::Unlock).unwrap_err();
        assert!(error.contains("could not verify"));
        assert_eq!(camera.sent, [Command::Unlock]);
    }

    #[test]
    fn reset_sends_one_request_only_when_awake() {
        let mut camera = FakeCamera::default();
        camera.readings.extend([reading(3, 0), reading(1, 0)]);
        assert!(run(&mut camera, Action::GimbalReset).is_err());
        assert_eq!(camera.resets, 0);
        let reset = parse(&["gimbal", "reset"]).unwrap();
        assert_eq!(run(&mut camera, reset).unwrap(), "gimbal=reset-requested");
        assert_eq!(camera.resets, 1);
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn zoom_rejects_invalid_values_before_usb_access() {
        for value in ["-1", "101", "1.5", "max", "65536"] {
            assert!(parse(&["zoom", value]).is_err());
        }
        assert!(parse(&["zoom", "1", "2"]).is_err());
        assert_eq!(parse(&["zoom", "0"]), Ok(Action::Zoom(Some(0))));
        assert_eq!(parse(&["zoom", "100"]), Ok(Action::Zoom(Some(100))));
    }

    #[test]
    fn zoom_reads_skips_duplicates_and_checks_power_before_writing() {
        let mut camera = FakeCamera::default();
        camera.readings.extend([
            reading(3, 0),
            reading(1, 0),
            reading(3, 0),
            reading(1, 0),
            reading(1, 0),
        ]);
        assert!(run(&mut camera, Action::Zoom(None)).is_err());
        assert_eq!(run(&mut camera, Action::Zoom(None)).unwrap(), "zoom=0");
        assert!(run(&mut camera, Action::Zoom(Some(50))).is_err());
        assert!(camera.zoom_writes.is_empty());
        for _ in 0..2 {
            assert_eq!(run(&mut camera, Action::Zoom(Some(50))).unwrap(), "zoom=50");
        }
        assert_eq!(camera.zoom_writes, [50]);
    }
}
