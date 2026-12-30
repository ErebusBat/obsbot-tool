# obsbot-tool

We built `obsbot-tool` so you can get your OBSBOT Tiny ready for a meeting
without opening OBSBOT Center.

Say you saved your usual desk view as preset 2. Before you join the call,
run this command in your terminal.

```sh
obsbot-tool preset 2
```

The camera wakes if necessary and moves to your saved position.
When the call ends, put the camera to sleep with `obsbot-tool sleep`.

## Choose a branch

The default branch (`main`) uses `nusb`. The camera commands are the same
on all three branches.

| Branch | USB library | Build requirements |
| --- | --- | --- |
| [`nusb`](https://github.com/ErebusBat/obsbot-tool/tree/nusb) | `nusb` uses Rust to access USB without `libusb`. | Rust and Cargo |
| [`libusb`](https://github.com/ErebusBat/obsbot-tool/tree/libusb) | `rusb` calls the C library `libusb`. | Rust, Cargo and a C compiler |

On macOS, the Xcode Command Line Tools provide the linker and C compiler.
Cargo builds the bundled C library only on the `libusb` branch.

For the default build, stay on `main`. To use the C library, run
`git switch libusb` in the project folder before you install the tool.

## Camera requirements

Connect one **original OBSBOT Tiny** (USB ID `3564:fef0`). The tool supports
only this model. Commands that open the camera stop if they find more than one Tiny.

The tool talks directly to the camera over USB without a background service.
It never captures video or audio. Your OBSBOT Center settings stay the same.
Use OBSBOT Center for firmware updates.

## Install and check the camera

Run these commands from the project folder.

```sh
cargo install --path . --locked
obsbot-tool status
```

The `status` command checks the camera without waking it. If the camera
is asleep, you see this result.

```text
power=asleep tracking=inactive
```

The camera can remember its last tracking setting while it sleeps.
Once it wakes, `status` can show that setting again, for example
`power=awake tracking=locked`.

To try the tool without installing it, run these commands instead.

```sh
cargo build --release --locked
./target/release/obsbot-tool status
```

## Camera controls

| What you want to do | Command |
| --- | --- |
| Check USB connection | `obsbot-tool connected` |
| Check power and tracking | `obsbot-tool status` |
| Wake the camera | `obsbot-tool wake` or `obsbot-tool activate` |
| Put the camera to sleep | `obsbot-tool sleep` |
| Ask the camera to follow you | `obsbot-tool lock` |
| Stop tracking | `obsbot-tool unlock` |
| Choose tracking style | `obsbot-tool framing headroom`, `framing standard` or `framing motion` |
| Check the zoom level | `obsbot-tool zoom` |
| Set zoom to the middle of the range | `obsbot-tool zoom 50` |
| Return the camera to its startup position | `obsbot-tool gimbal reset` |
| List your saved presets | `obsbot-tool preset list` |
| Recall preset 2 | `obsbot-tool preset 2` or `obsbot-tool preset recall 2` |

### How do I keep the camera still?

Run `obsbot-tool unlock` before you recall a preset. This stops the camera
from following you as you move. To resume AI tracking, run
`obsbot-tool lock` while you are in view. Neither command changes the lens
focus.

### How do I change framing?

Run `obsbot-tool framing headroom`, `obsbot-tool framing standard` or
`obsbot-tool framing motion`. The command leaves subject selection alone.
If tracking is off, run `obsbot-tool lock` to start following a subject.

The tool reports USB delivery (for example, `framing=motion request=sent`).
It cannot read back the active framing mode.

### How do I save a preset?

Use OBSBOT Center to save a camera position in slot 1, 2 or 3.
Run `obsbot-tool preset list` to see which slots contain presets.
The tool never creates, replaces or deletes a preset.

### What do the zoom numbers mean?

Use a whole number from 0 (widest view) to 100 (maximum zoom).
A gimbal reset can also change the zoom level.

## When does the camera wake?

By default, `lock`, `unlock`, `framing`, `zoom`, `gimbal reset` and preset recall wake
the camera if necessary. The tool waits until the camera reports that it
is awake. **The camera stays awake after the command ends.**

The commands `status`, `preset list` and `sleep` never wake the camera.
If you select an empty preset slot, the tool reports an error without
waking the camera.

Even a zoom check can wake the camera. A sleeping Tiny can report zero
regardless of its actual zoom level. To check zoom only if the camera
is already awake, run this command.

```sh
obsbot-tool --no-auto-activate zoom
```

You can put `--no-auto-activate` before or after the command. With this
option, the tool exits with code 1 if it would otherwise wake the camera
automatically. Existing scripts can still use `--auto-activate`.

## If you use scripts

`obsbot-tool connected` silently exits with code 0 if USB lists at least
one original Tiny, even if asleep, or 3 if none are present. It never opens
or wakes the camera. If USB enumeration fails, it prints an error to stderr
and exits with code 1.

```sh
if obsbot-tool connected; then
    obsbot-tool preset 2
fi
```

| Exit code | Meaning |
| --- | --- |
| `0` | The command succeeded. |
| `1` | The tool could not complete the command or check the result. |
| `2` | The command or its arguments were invalid. |
| `3` | `connected` found no original OBSBOT Tiny. |

For preset recall and gimbal reset, success means the camera accepted
the request. The camera may still move after the command ends.

For power, lock, unlock and zoom, the tool sends a command only if the setting
needs to change. It checks the result for up to about three seconds.
The camera may apply the change even if the check fails.
Check `status` or `zoom` before you try again.

## Tests and USB details

We tested power, tracking, zoom, gimbal reset and all three presets on an
original Tiny. OBSBOT Center ran on an Apple silicon Mac during the tests.
The tests left the saved presets intact.

We also checked that the code compiles for Linux on x86-64. We only tested
the camera on macOS. This version does not support Windows.

Run `cargo test --locked` to test the code without a camera.
The [USB protocol notes](docs/tiny.md) explain how we identified the
commands, which ones we tested and what else the camera can do.
