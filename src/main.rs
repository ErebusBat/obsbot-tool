#![forbid(unsafe_code)]

mod protocol;
mod usb;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use protocol::{Command, Framing, Preset, Status};
use usb::UsbCamera;

trait Camera {
    fn status(&mut self) -> Result<Status, String>;
    fn send(&mut self, command: Command) -> Result<(), String>;
    fn zoom(&mut self) -> Result<u16, String>;
    fn set_zoom(&mut self, value: u16) -> Result<(), String>;
    fn set_framing(&mut self, mode: Framing) -> Result<(), String>;
    fn reset_gimbal(&mut self) -> Result<(), String>;
    fn presets(&mut self) -> Result<Vec<Preset>, String>;
    fn recall(&mut self, preset: Preset) -> Result<(), String>;
}

const HELP: &str = "\
Control one original OBSBOT Tiny over USB.

Usage: obsbot-tool [--no-auto-activate] <command> [arguments]

  --auto-activate     Wake if needed and leave the camera awake (default)
  --no-auto-activate  Fail if the command would wake the camera automatically

  connected         Silent USB check (0 connected, 3 absent, 1 USB error)
  status            Read power and AI tracking state
  activate          Wake the camera (alias: wake)
  sleep             Put the camera to sleep
  lock              Ask AI tracking to acquire a subject
  unlock            Release the tracking target
  framing MODE      Set tracking style (headroom, standard, motion)
  zoom [N]          Read zoom or set it to N percent of the range (0-100)
  gimbal reset      Return to the camera's startup position
  preset list       List saved slots without moving the camera
  preset recall N   Recall saved slot 1, 2 or 3 (also: preset N)

Lock and unlock leave optical focus alone.";

#[derive(Debug, PartialEq)]
enum Action {
    Help,
    Connected,
    Status,
    Control(Command),
    Zoom(Option<u16>),
    Framing(Framing),
    GimbalReset,
    PresetList,
    Recall(Preset),
}

#[derive(Debug, PartialEq)]
struct Cli {
    action: Action,
    auto_activate: bool,
}

fn parse<'a>(args: impl IntoIterator<Item = &'a str>) -> Result<Cli, &'static str> {
    let mut auto_activate = None;
    let mut words = Vec::new();
    for arg in args {
        match arg {
            "--auto-activate" | "--no-auto-activate" => {
                if auto_activate.is_some() {
                    return Err("Specify only one activation option.");
                }
                auto_activate = Some(arg == "--auto-activate");
            }
            _ => words.push(arg),
        }
    }
    Ok(Cli {
        action: parse_action(&words)?,
        auto_activate: auto_activate.unwrap_or(true),
    })
}

fn parse_action(args: &[&str]) -> Result<Action, &'static str> {
    match args {
        ["-h" | "--help" | "help"] => Ok(Action::Help),
        ["connected"] => Ok(Action::Connected),
        ["status"] => Ok(Action::Status),
        ["activate" | "wake"] => Ok(Action::Control(Command::Activate)),
        ["sleep"] => Ok(Action::Control(Command::Sleep)),
        ["lock"] => Ok(Action::Control(Command::Lock)),
        ["unlock"] => Ok(Action::Control(Command::Unlock)),
        ["framing", "headroom"] => Ok(Action::Framing(Framing::Headroom)),
        ["framing", "standard"] => Ok(Action::Framing(Framing::Standard)),
        ["framing", "motion"] => Ok(Action::Framing(Framing::Motion)),
        ["framing", ..] => Err("Choose framing headroom, standard or motion."),
        ["gimbal", "reset"] => Ok(Action::GimbalReset),
        ["preset", "list"] => Ok(Action::PresetList),
        ["preset", "recall", slot] | ["preset", slot] => slot
            .parse()
            .ok()
            .and_then(Preset::from_slot)
            .map(Action::Recall)
            .ok_or("Choose preset 1, 2 or 3."),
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
    let cli = match parse(args.iter().map(|arg| arg.to_str().unwrap_or(""))) {
        Ok(Cli {
            action: Action::Help,
            ..
        }) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Cli {
            action: Action::Connected,
            ..
        }) => return connection_exit(UsbCamera::connected()),
        Ok(cli) => cli,
        Err(error) => {
            eprintln!("{error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };

    match UsbCamera::open().and_then(|mut camera| run(&mut camera, cli)) {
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

fn connection_exit(result: Result<bool, String>) -> ExitCode {
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(error) => {
            eprintln!("obsbot-tool: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(camera: &mut impl Camera, cli: Cli) -> Result<String, String> {
    match cli.action {
        Action::Help | Action::Connected => unreachable!("handled before opening the camera"),
        Action::Status => Ok(camera.status()?.to_string()),
        Action::Control(command) => {
            let status = match command {
                Command::Activate | Command::Sleep => camera.status()?,
                Command::Lock | Command::Unlock => ensure_awake(camera, cli.auto_activate)?,
            };
            if status.matches(command) {
                return Ok(status.to_string());
            }
            send_and_verify(camera, command).map(|s| s.to_string())
        }
        Action::Framing(mode) => {
            ensure_awake(camera, cli.auto_activate)?;
            camera.set_framing(mode)?;
            let name = match mode {
                Framing::Headroom => "headroom",
                Framing::Standard => "standard",
                Framing::Motion => "motion",
            };
            Ok(format!("framing={name} request=sent"))
        }
        Action::GimbalReset => {
            ensure_awake(camera, cli.auto_activate)?;
            camera.reset_gimbal()?;
            Ok("gimbal=reset-requested".into())
        }
        Action::PresetList => {
            let slots: Vec<_> = camera
                .presets()?
                .into_iter()
                .map(|preset| preset.slot().to_string())
                .collect();
            if slots.is_empty() {
                return Ok("presets=none".into());
            }
            Ok(format!("presets={}", slots.join(",")))
        }
        Action::Recall(preset) => {
            let slot = preset.slot();
            if !camera.presets()?.contains(&preset) {
                return Err(format!(
                    "Preset {slot} is empty. Save it in OBSBOT Center first."
                ));
            }
            ensure_awake(camera, cli.auto_activate)?;
            camera.recall(preset)?;
            Ok(format!("preset={slot} recall=requested"))
        }
        Action::Zoom(target) => {
            // A sleeping Tiny returns zero even when it will resume zoomed in.
            ensure_awake(camera, cli.auto_activate)?;
            let current = camera.zoom()?;
            if let Some(value) = target.filter(|&n| n != current) {
                camera.set_zoom(value)?;
                wait_for("zoom", || camera.zoom(), |&n| n == value, "")?;
            }
            Ok(format!("zoom={}", target.unwrap_or(current)))
        }
    }
}

fn ensure_awake(camera: &mut impl Camera, auto_activate: bool) -> Result<Status, String> {
    let status = camera.status()?;
    if status.matches(Command::Activate) {
        return Ok(status);
    }
    if !status.matches(Command::Sleep) {
        return Err(format!("Cannot determine camera power state ({status})"));
    }
    if !auto_activate {
        return Err(format!(
            "Activate the camera first or omit --no-auto-activate ({status})"
        ));
    }
    send_and_verify(camera, Command::Activate)
}

fn send_and_verify(camera: &mut impl Camera, command: Command) -> Result<Status, String> {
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

    #[test]
    fn connected_distinguishes_absence_from_usb_errors() {
        assert_eq!(parse(["connected"]).unwrap().action, Action::Connected);
        assert!(parse(["connected", "extra"]).is_err());
        assert_eq!(connection_exit(Ok(true)), ExitCode::SUCCESS);
        assert_eq!(connection_exit(Ok(false)), ExitCode::from(3));
        assert_eq!(connection_exit(Err("USB error".into())), ExitCode::FAILURE);
    }
    use protocol::REPORT_SIZE;

    #[derive(Default)]
    struct FakeCamera {
        readings: std::collections::VecDeque<Status>,
        sent: Vec<Command>,
        zoom: u16,
        zoom_writes: Vec<u16>,
        framing: Vec<Framing>,
        resets: usize,
        saved: Vec<Preset>,
        recalls: Vec<Preset>,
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

        fn set_framing(&mut self, mode: Framing) -> Result<(), String> {
            self.framing.push(mode);
            Ok(())
        }

        fn reset_gimbal(&mut self) -> Result<(), String> {
            self.resets += 1;
            Ok(())
        }

        fn presets(&mut self) -> Result<Vec<Preset>, String> {
            Ok(self.saved.clone())
        }

        fn recall(&mut self, preset: Preset) -> Result<(), String> {
            self.recalls.push(preset);
            Ok(())
        }
    }

    fn reading(power: u8, tracking: u8) -> Status {
        let mut report = [0; REPORT_SIZE];
        report[0] = tracking;
        report[9] = power;
        Status::decode(&report)
    }

    fn invoke(camera: &mut FakeCamera, args: &[&str]) -> Result<String, String> {
        run(camera, parse(args.iter().copied()).unwrap())
    }

    #[test]
    fn status_and_repeated_requests_do_not_write() {
        let mut camera = FakeCamera::default();
        for command in ["status", "activate", "lock"] {
            camera.readings.push_back(reading(1, 1));
            assert_eq!(
                invoke(&mut camera, &[command]),
                Ok(reading(1, 1).to_string())
            );
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn framing_sends_the_selected_usb_mode_without_changing_lock() {
        let mut camera = FakeCamera::default();
        for (name, byte) in [("headroom", 1), ("standard", 0), ("motion", 2)] {
            camera.readings.push_back(reading(1, 1));
            assert_eq!(
                invoke(&mut camera, &["framing", name]),
                Ok(format!("framing={name} request=sent"))
            );
            let report = camera.framing.pop().unwrap().report(7);
            assert_eq!(report[..6], [0xaa, 0, 13, 0x10, 0, 7]);
            assert_eq!(report[9..13], [0xe3, 0x30, 0x91, byte]);
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn framing_validates_arguments_and_respects_sleep() {
        assert!(parse(["framing"]).is_err());
        assert!(parse(["framing", "unknown"]).is_err());
        assert!(parse(["framing", "standard", "motion"]).is_err());
        let mut camera = FakeCamera::default();
        camera.readings.push_back(reading(3, 0));
        assert!(invoke(&mut camera, &["--no-auto-activate", "framing", "motion"]).is_err());
        assert!(camera.sent.is_empty());
        assert!(camera.framing.is_empty());
        camera.readings.extend([reading(3, 0), reading(1, 0)]);
        invoke(&mut camera, &["framing", "motion"]).unwrap();
        assert_eq!(camera.sent, [Command::Activate]);
        assert_eq!(camera.framing, [Framing::Motion]);
    }

    #[test]
    fn tracking_respects_no_auto_activate() {
        let mut camera = FakeCamera::default();
        for command in ["lock", "unlock"] {
            camera.readings.push_back(reading(3, 1));
            assert!(
                invoke(&mut camera, &["--no-auto-activate", command])
                    .unwrap_err()
                    .contains("--no-auto-activate")
            );
        }
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn a_delayed_transition_does_not_resend_the_command() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 0)]);
        assert_eq!(
            invoke(&mut camera, &["--no-auto-activate", "activate"]),
            Ok(reading(1, 0).to_string())
        );
        assert_eq!(camera.sent, [Command::Activate]);
    }

    #[test]
    fn a_successful_transfer_without_readback_is_not_success() {
        let mut camera = FakeCamera::default();
        camera.readings.push_back(reading(1, 1));
        let error = invoke(&mut camera, &["unlock"]).unwrap_err();
        assert!(error.contains("could not verify"));
        assert_eq!(camera.sent, [Command::Unlock]);
    }

    #[test]
    fn recall_checks_empty_slots_before_waking_the_camera() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 0)]);
        let third = Preset::from_slot(3).unwrap();
        camera.saved.push(third);
        assert_eq!(
            invoke(&mut camera, &["preset", "list"]).unwrap(),
            "presets=3"
        );
        assert!(invoke(&mut camera, &["--no-auto-activate", "preset", "3"]).is_err());
        assert!(
            invoke(&mut camera, &["preset", "2"])
                .unwrap_err()
                .contains("empty")
        );
        assert!(camera.recalls.is_empty());
        assert!(camera.sent.is_empty());
        assert_eq!(parse(["preset", "3"]), parse(["preset", "recall", "3"]));
        invoke(&mut camera, &["preset", "recall", "3"]).unwrap();
        assert_eq!(camera.recalls, [third]);
        assert_eq!(camera.sent, [Command::Activate]);
        for invalid in ["0", "4", "-1", "save", "delete"] {
            assert!(parse(["preset", invalid]).is_err());
        }
    }

    #[test]
    fn reset_sends_one_request_only_when_awake() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 0)]);
        assert!(invoke(&mut camera, &["gimbal", "reset", "--no-auto-activate"]).is_err());
        assert_eq!(camera.resets, 0);
        assert!(camera.sent.is_empty());
        assert_eq!(
            invoke(&mut camera, &["gimbal", "reset"]).unwrap(),
            "gimbal=reset-requested"
        );
        assert_eq!(camera.resets, 1);
        assert_eq!(camera.sent, [Command::Activate]);
    }

    #[test]
    fn zoom_rejects_invalid_values_before_usb_access() {
        for value in ["-1", "101", "1.5", "max", "65536"] {
            assert!(parse(["zoom", value]).is_err());
        }
        assert!(parse(["zoom", "1", "2"]).is_err());
        assert_eq!(parse(["zoom", "0"]).unwrap().action, Action::Zoom(Some(0)));
        assert_eq!(
            parse(["zoom", "100"]).unwrap().action,
            Action::Zoom(Some(100))
        );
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
        let read = ["zoom", "--no-auto-activate"];
        assert!(invoke(&mut camera, &read).is_err());
        assert_eq!(invoke(&mut camera, &read).unwrap(), "zoom=0");
        assert!(invoke(&mut camera, &["zoom", "50", "--no-auto-activate"]).is_err());
        assert!(camera.sent.is_empty());
        assert!(camera.zoom_writes.is_empty());
        for _ in 0..2 {
            assert_eq!(invoke(&mut camera, &["zoom", "50"]).unwrap(), "zoom=50");
        }
        assert_eq!(camera.zoom_writes, [50]);
    }

    #[test]
    fn auto_activate_is_the_default_and_accepts_either_flag_position() {
        assert!(parse(["lock"]).unwrap().auto_activate);
        for (flag, enabled) in [("--auto-activate", true), ("--no-auto-activate", false)] {
            let args = parse([flag, "zoom", "25"]);
            assert_eq!(args, parse(["zoom", "25", flag]));
            assert_eq!(args.unwrap().auto_activate, enabled);
        }
    }

    #[test]
    fn activation_flags_reject_conflicts_duplicates_and_invalid_commands() {
        for flag in ["--auto-activate", "--no-auto-activate"] {
            assert!(parse([flag]).is_err());
            assert!(parse([flag, "lock", "--auto-activate"]).is_err());
            assert!(parse([flag, "lock", "--no-auto-activate"]).is_err());
            assert!(parse([flag, "zoom", "101"]).is_err());
        }
    }

    #[test]
    fn auto_activate_waits_for_wake_and_uses_the_new_tracking_state() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(3, 0), reading(1, 1), reading(1, 0)]);
        assert_eq!(
            invoke(&mut camera, &["unlock"]).unwrap(),
            "power=awake tracking=unlocked"
        );
        assert_eq!(camera.sent, [Command::Activate, Command::Unlock]);

        camera.sent.clear();
        camera.readings.extend([reading(3, 0), reading(1, 1)]);
        assert_eq!(
            invoke(&mut camera, &["lock"]).unwrap(),
            "power=awake tracking=locked"
        );
        assert_eq!(camera.sent, [Command::Activate]);
    }

    #[test]
    fn auto_activate_wakes_for_zoom_reads_and_writes() {
        let mut camera = FakeCamera::default();
        camera
            .readings
            .extend([reading(3, 0), reading(1, 0), reading(3, 0), reading(1, 0)]);
        assert_eq!(invoke(&mut camera, &["zoom"]).unwrap(), "zoom=0");
        assert_eq!(invoke(&mut camera, &["zoom", "25"]).unwrap(), "zoom=25");
        assert_eq!(camera.sent, [Command::Activate, Command::Activate]);
        assert_eq!(camera.zoom_writes, [25]);
    }

    #[test]
    fn auto_activate_skips_commands_that_work_asleep() {
        let mut camera = FakeCamera::default();
        camera.readings.extend([reading(3, 0), reading(3, 0)]);
        invoke(&mut camera, &["status"]).unwrap();
        invoke(&mut camera, &["preset", "list"]).unwrap();
        invoke(&mut camera, &["sleep"]).unwrap();
        assert!(camera.sent.is_empty());
    }

    #[test]
    fn unknown_power_or_failed_wake_blocks_the_requested_action() {
        let mut camera = FakeCamera::default();
        camera.readings.extend([reading(0xff, 0), reading(3, 0)]);
        let args = ["gimbal", "reset"];
        assert!(invoke(&mut camera, &args).is_err());
        assert!(camera.sent.is_empty());
        assert!(
            invoke(&mut camera, &args)
                .unwrap_err()
                .contains("could not verify")
        );
        assert_eq!(camera.sent, [Command::Activate]);
        assert_eq!(camera.resets, 0);
    }
}
