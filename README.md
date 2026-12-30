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

Pass `--auto-activate` before or after a command to wake a sleeping Tiny
and wait for it to report that it's awake. The camera stays awake afterward.

```sh
obsbot-tool --auto-activate preset 2
obsbot-tool zoom 50 --auto-activate
```

This works with `lock`, `unlock`, both forms of `zoom`, `gimbal reset` and
preset recall. Without the flag, these commands still require an awake
camera. `status`, `preset list` and `sleep` never wake it. An empty preset
slot also leaves a sleeping camera asleep.

### Command behavior

Center's **AI Lock/Unlock** controls whom the camera follows.
Both commands leave lens focus unchanged and require an awake camera.
While asleep, the camera can retain the old lock flag, so the CLI reports
`tracking=inactive`.

Zoom uses whole percentages of the supported range. Wake the camera before
reading or setting zoom. A sleeping Tiny can report a misleading zero.

Gimbal reset and preset recall require an awake camera. The CLI uses
Center's slot numbers 1, 2 and 3. It checks for a saved position before
recall and never creates, replaces or deletes presets. To keep a steady
frame, run `unlock` before moving the camera.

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
