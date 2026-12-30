# obsbot-tool

Control one original OBSBOT Tiny (`3564:fef0`) directly over USB. The tool
uses no video or audio stream, background service, or OBSBOT Center settings.
Use OBSBOT Center for all firmware updates.

## Quick start

Build with Rust and a C compiler (Xcode Command Line Tools on macOS).
Cargo builds libusb from source.

```sh
cargo build --release --locked
./target/release/obsbot-tool status
```

For a command on your PATH, run `cargo install --path . --locked`.

| Command | Effect |
| --- | --- |
| `obsbot-tool status` | Read power and tracking, e.g. `power=awake tracking=locked` |
| `obsbot-tool activate` | Wake the camera. `wake` is an alias. |
| `obsbot-tool sleep` | Put the camera to sleep. |
| `obsbot-tool lock` | Acquire a subject for AI tracking. Keep the subject in view. |
| `obsbot-tool unlock` | Release the tracking target. |
| `obsbot-tool zoom` | Read the current zoom level. |
| `obsbot-tool zoom 50` | Set zoom halfway between the widest view (0) and maximum zoom (100). |
| `obsbot-tool gimbal reset` | Recall the startup position, which can also change zoom. |
| `obsbot-tool preset list` | List saved slots, even while the camera sleeps. |
| `obsbot-tool preset recall 2` | Recall Center's second saved position. `preset 2` works too. |

### Wake automatically

By default, `lock`, `unlock`, `zoom` (read or set), `gimbal reset` and preset
recall wake a sleeping Tiny and wait for it to report that it's awake.
The camera stays awake afterward. `status`, `preset list`, `sleep` and
attempts to recall an empty slot never wake it.

Pass `--no-auto-activate` before or after the command to disable automatic
wake-up for that invocation. If the command needs an awake camera and the
Tiny is asleep, the tool exits with code 1 and leaves it asleep.

```sh
obsbot-tool --no-auto-activate preset 2
obsbot-tool zoom 50 --no-auto-activate
```

Existing scripts can still pass `--auto-activate` explicitly.

### Command behavior

Center's **AI Lock/Unlock** controls whom the camera follows.
Both commands leave lens focus unchanged.
While asleep, the camera can retain the old lock flag, so the CLI reports
`tracking=inactive`.

Zoom uses whole percentages of the supported range. The tool checks that
the camera is awake because a sleeping Tiny can report a misleading zero.

The CLI uses Center's slot numbers 1, 2 and 3. It checks for a saved
position before recall and never creates, replaces or deletes presets.
To keep a steady frame, run `unlock` before moving the camera.

Power, tracking and zoom commands skip redundant writes and check the
reported state for up to about three seconds. For gimbal reset and preset
recall, exit code 0 means the camera accepted the USB request. Movement can
continue after the command exits. Code 1 means a device or verification
error and code 2 means invalid usage. If verification fails, check `status`
or `zoom` before retrying. The command may have taken effect.

## Verification

Tested power, tracking, zoom, gimbal reset and all three preset slots on an
original Tiny with OBSBOT Center running on Apple silicon. The saved preset
data was unchanged. Other models are excluded, and the tool refuses to
choose between multiple Tiny cameras.

Run `cargo test --locked` without hardware. See the [protocol notes](docs/tiny.md)
for the REA findings, additional controls and hardware test results.
