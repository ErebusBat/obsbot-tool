# OBSBOT Tiny USB controls

The original Tiny accepts wake, sleep, AI tracking, zoom and gimbal controls on
its USB VideoControl interface. The CLI uses `nusb`. It never opens a
stream, loads OBSBOT code, or changes Center preferences. Firmware management
stays in OBSBOT Center. There is no arbitrary command or file upload interface.

## What worked on hardware

On 2026-12-30 an original Tiny (`3564:fef0`, `bcdDevice=0409`) was connected
to an Apple silicon Mac. OBSBOT Center was running with OSC disabled. The
original `rusb` build ran these commands in order. A separate libusb reader
checked the raw reports. Times are from one run and include polling.

| Step | Status byte 9 | Status byte 0 | CLI result | Elapsed |
| --- | --- | --- | --- | --- |
| Initial read | 3 | 1 | asleep, tracking inactive | |
| `activate` | 1 | 1 | awake, locked | 1.77 s |
| `unlock` | 1 | 0 | awake, unlocked | 0.12 s |
| `lock` | 1 | 1 | awake, locked | 0.11 s |
| `sleep` | 3 | 1 | asleep, tracking inactive | 0.73 s |

All 60 bytes after the test matched the initial report. No video or audio
was acquired. This confirms reported state, not optical sharpness, tracking
quality, or the identity of a subject. Byte 0 can stay set while asleep.
The CLI gates tracking operations on awake state and treats unrecognized
values as unknown. Every write above used sequence zero in a fresh process.

To repeat the test, choose a time when physical movement is OK. Start with
`status`, wake if necessary, note the awake lock state, change tracking,
restore it, and restore power last. Check `status` again. A sleeping camera
does not expose its previous tracking state in the CLI until it wakes.

### Testing the Rust USB library

We tested `nusb` 0.2.11 on the same model with OBSBOT Center running on
Apple silicon. A separate libusb reader checked the results. A clean build
with `CC` set to a nonexistent path succeeded. The CLI uses macOS IOKit
through `nusb` and has no libusb dependency.

- While the camera slept, both builds reported `power=asleep tracking=inactive`
  and `presets=1,2,3`. Both returned code 1 for `--no-auto-activate zoom`
  without waking the camera.
- A single `unlock` woke the camera and released tracking. The original
  build confirmed the change. Both readers confirmed a zoom change from
  50 to 37.
- We recalled slots 3, 1 and 2, then reset the gimbal. Independent reads
  of zoom, pan and tilt showed a change after each request. These readings
  do not establish when the camera finished moving.
- We restored zoom to 50, locked tracking and put the camera to sleep.
  The 60-byte status and preset reports each matched their initial contents.
  The gimbal reset changed the angle. We did not restore the exact angle.

We did not open a video or audio stream or test during an active call.
The code passed `cargo check` for `x86_64-unknown-linux-gnu`. We did not
test the camera on Linux. On Windows, `nusb` requires an interface claim
for control transfers. The CLI does not implement that path.

## USB transport

Find the active configuration's VideoControl interface (class `0e`,
subclass `01`). Walk its class-specific descriptors by length. Match an
extension unit (type `24`, subtype `06`) by the 16 bytes starting at offset 4,
in USB byte order.

```text
91 72 1e 9a 43 68 83 46 6d 92 39 bc 79 06 ee 49
```

Offset 3 gives the unit ID. This Tiny has two extension units. The one
with this GUID is unit 2 on interface 0. Use endpoint zero without claiming
the video interface or detaching its driver. For both requests,
`wIndex = (unit << 8) | interface`, here `0x0200`. All fields below are hex
except the byte count.

| Purpose | bmRequestType | bRequest | wValue | Data bytes |
| --- | --- | --- | --- | --- |
| Read status | a1 | 81 GET_CUR | 0600 | 60 |
| Send V0 command | 21 | 01 SET_CUR | 0200 | 60 |

Use `Device::control_in` and `Device::control_out` with `ControlType::Class`
and `Recipient::Interface`. Both use a 750 ms timeout. The CLI checks every
read for the exact length. The `nusb` write API returns success or an error
without a byte count, so the CLI cannot independently detect a short write.
Gimbal reset and preset recall have no verified completion flag.

The status response is a plain report, separate from the command format.
Read byte 9 for power (1 awake, 3 asleep) and byte 0 for AI tracking (0 off,
1 on when awake). Check the transfer length before interpreting either.
A completed SET_CUR only confirms USB delivery. For power and tracking the
CLI polls status every 100 ms for up to about three seconds to confirm the
requested change.

By default, an operation that needs an awake camera sends Activate if
byte 9 is 3. With `--no-auto-activate`, it exits with code 1 in that case
and sends no Activate command. After sending Activate, the CLI waits for
byte 9 to become 1 before continuing. The tracking check uses that fresh
report because the lock flag may change during wake-up. An unknown power
state or failed wake stops the operation.

The V0 sequence starts at zero on each open. If activation is followed by
a second V0 command, that frame uses sequence 1 with a recomputed CRC.
On the connected Tiny, `--auto-activate unlock` went from asleep to awake
and unlocked in one invocation. The original 60-byte status report matched
after restoring tracking and sleep.

### Command encoding

Each row is the complete meaningful prefix for sequence zero. Append zeros
to 60 bytes. These bytes are derived from the app and its checksum tables,
then validated by the hardware transitions above. They are also fixtures in
[the Rust encoder tests](../src/protocol.rs).

| Command | Hex bytes |
| --- | --- |
| Activate | `aa 00 0e 10 00 00 7d 9a 00 e1 13 c2 01 01` |
| Sleep | `aa 00 0e 10 00 00 bc 1b 00 e1 13 c2 01 03` |
| Lock | `aa 00 0d 10 00 00 3d 43 00 e3 30 67 00` |
| Unlock | `aa 00 0c 10 00 00 07 68 00 e3 30 66` |

| Offset | Meaning for these V0 commands |
| --- | --- |
| 0 | Marker `aa` |
| 1-2 | Big-endian length, 12-byte header plus payload |
| 3 | Asynchronous command flags `10` |
| 4-5 | Big-endian sequence. Center starts at zero and increments per message. |
| 6-7 | Big-endian CRC-16, initially zero |
| 8 | Zero for this V0 path |
| 9 | Route. High nibble `e` is the host. Low nibble 1 is camera, 3 is AI. |
| 10-11 | Big-endian command. High four bits select the set, low twelve the ID. |
| 12 onward | Power uses `01` then the desired state. Lock takes one zero byte. Unlock has no payload. |

For CRC-16 start with `ffff`, XOR each byte into the low octet and shift
right eight times, XORing `a001` when the shifted-out bit is one. Complement
the 16-bit result. Include the header with a zero checksum and the payload.
Exclude trailing USB padding. The expected checksums in the tests were
calculated separately using the two 256-byte lookup tables in libdev.

## Where the meanings come from

OBSBOT Center 2.0.13 build 597, arm64, bundle ID `com.obsbot.OBSBOT_Center`.
Paths below are relative to `/Applications/OBSBOT_Center.app/Contents`.

| Artifact | SHA-256 |
| --- | --- |
| `MacOS/OBSBOT_Main` | `5183ec50f2af4813382a2e720fbdd65706620eeae22972f9bc4059f332d0ce9c` |
| `Frameworks/libdev.dylib` | `f4a66a70a20de78664deb8c96870bc77cd091819c7449beed36431a4a7d48fc2` |

The following are unslid arm64 addresses in this build. Use symbol names
when comparing other builds. REA 7.1.0 with Ghidra 12.2 supplied library
pseudocode and table bytes. Apple `otool -tvV` supplied the main executable's
call sites and cross-checks for compiler-generated argument handling.
The [evidence index](rea-evidence.tsv) maps addresses to full REA IDs.
The local, ignored `.rea/center-2.0.13-597.json` checkpoint can be opened
with REA's `import_evidence_bundle` on the analysis machine. The findings,
packet fixtures and tests in Git are usable without that checkpoint.

| Question | Evidence and interpretation |
| --- | --- |
| Which model and frame version? | libdev `getProductTypeById` at `0x162e0` maps this VID/PID to product 0. The constructor at `0x1587c` assigns protocol 0. Center also uses V3 on other models. Do not extend the USB ID list based on branding. |
| Where is the control unit? | `openUvc` at `0x16b14` matches `kUvcExtMsgUuid` at `0x12a6e8`. `uvcExtGet` at `0x5b69c`, `txMsg` at `0x5c348` and USB helpers at `0x465c4` and `0x46648` establish the two requests. |
| How does Center wake the Tiny? | Main's `WakeSleep` handler at `0x100094d24` through `0x100094db0` maps OSC 1 to device state 1 and OSC 0 to 3. In libdev `cameraSetDevRunStatusR` at `0x2a5e4` takes the V0 two-byte payload branch. |
| What does lock mean? | `Resources/locale/en-US.ini` names `Hotkeys.AiLock` and separate image focus controls. Main's `ToggleAILock` handler at `0x100099090` through `0x100099230` passes a boolean to libdev `aiSetTargetSelectR` at `0x19104`. True and false select distinct commands. |
| How is status decoded? | `cameraGetCameraStatusU` at `0x2a6e4` reads selector 6. Main's product 0 branch in `onCameraStatusRefreshed` at `0x1002b1350` checks byte 9 at `0x1002b1398`. Byte 0 at `0x1002b1540` controls the Tap Lock / Tap Unlock labels. `sendAiTrackingInfo` also reads byte 0 at `0x100090634`. |
| How are IDs translated? | `sendMsgAsync` at `0x5b18c` calls `convFrmPacketToV0` at `0x3e600`. Map initialization at `0x43188` uses data at `0xf73a4`, `0xf740c`, `0xf7444` and `0xf746c`. Host 11 maps to 14. Camera ID 2 maps to `3c2`, AI IDs 14/15 to `066`/`067`. |
| Which checksum? | `frmHeaderProcessForSendV0` at `0x3ded8` swaps fields and calls `calc_crc16` at `0xbb91c` with seed zero. Its internal complement and tables at `0xfc380` and `0xfc480` give the algorithm above. |

## Absolute zoom

Center's `cameraSetZoomAbsoluteR` at `0x27e7c` uses `uvcZoomAbsoluteSet`
at `0x47470`. Use the VideoControl input terminal of type `0201` (camera),
here ID 1. Selector `0b` uses two little-endian bytes. For this interface
`wIndex=0100`, `wValue=0b00`. GET_MIN, GET_MAX and GET_RES (requests
`82`, `83`, `84`) returned 0, 100 and 1. The CLI checks these before a
write, sends SET_CUR and polls GET_CUR on the same control.

Verified a change from 50 to 37 on the connected Tiny. An independent
GET_CUR returned `25 00`. A sleeping Tiny returned zero for GET_CUR despite
resuming at 50, so the CLI checks power before reading zoom. On the
connected Tiny, `zoom --no-auto-activate` left the camera asleep and exited
with code 1. Plain `zoom` woke it and reported `zoom=50`. The same read
with `--no-auto-activate` then succeeded. The test restored sleep.

## Gimbal reset

Main's ResetGimbal handler at `0x10009521c` calls
`aiTrgGimbalBootPosR(false)` at `0x1b360`. For product 0, the V0 mapping
gives route `e3`, command `303a` and an empty payload. Send the following
prefix on selector 2 with zero padding to 60 bytes.

```text
aa 00 0c 10 00 00 3e 68 00 e3 30 3a
```

This recalls the camera's configured boot position. The hardware test
returned zoom from 37 to 50. A reset can move the camera, and the normal
status report has no verified completion flag for this operation. The CLI
reports USB delivery and leaves the tracking setting alone.

## Preset recall

The CLI displays slots 1-3. Center uses IDs 0-2 on the wire. In Main,
`0x1000996f8` bounds the OSC index and `0x100099b74` adds one for display.
In libdev, `aiTrgGimbalPresetR` at `0x21afc` dispatches product 0 to
`cameraTrgGimbalPresetU` at `0x287f8`.

Both operations use the OBSBOT message unit, selector 7 (`wValue=0700`,
`wIndex=0200` on this device), and 60 bytes. No V0 header is used here.

- **List** uses GET_CUR directly. On this Tiny the first byte is a count
  from 0 to 3, followed by nine-byte records. Each record starts with the
  zero-based ID. The observed order was 0, 2, 1. Check IDs for duplicates
  and range, then sort for display. Never infer a slot from record order.
- **Recall** checks that the ID exists and sends SET_CUR with
  `03 <id>` followed by 58 zero bytes. No create, overwrite or delete
  operation is needed. The command returns after USB delivery.

The list layout is derived from the connected camera. The single-preset
query in `cameraGetGimbalPresetU` at `0x28658` expects an `aa 01`
response. This unit returned the packed list instead, including while
asleep. The CLI only reads the list and rejects unknown formats.
The supplemental REA checkpoint is local at
`.rea/center-2.0.13-597-presets.json`.

With tracking unlocked, the hardware test recalled slots 3, 1 and 2 and
then reset the gimbal. Independent UVC reads of zoom and pan/tilt (camera
terminal selectors `0b` and `0d`) showed zoom values 0, 50 and 50 and
different pan/tilt readings for each preset. These are test observations,
not expected values for other users' presets. The original sleep, tracking
and zoom settings were restored. The saved preset list matched byte for
byte. The exact initial physical angle was not verified.

## Framing

The Center OSC reference lists headroom, standard and motion as 0, 1 and 2.
Main at `0x10009c708` through `0x10009c7b0` translates those values to
**1, 0 and 2** respectively for the direct device branch.
`aiSetTrackingModeR` at `0x1b61c` uses route `e3`, command `3091` and
one mode byte. The CLI sends this request without acquiring or releasing
a target.

On the original Tiny, all three USB writes succeeded with tracking both
locked and unlocked. The 60-byte status report showed no mode change.
With tracking locked, tilt increased on both switches from standard to
headroom. Subject movement could also affect these readings. The test
did not establish motion mode's tracking behavior or capture video.

## Additional controls

These are candidates for a later change. Only the reads identified below
were tested. The CLI has no commands for these writes.

| Feature | Center path and next implementation detail |
| --- | --- |
| Pan and tilt | Main's directional handlers call `aiSetGimbalSpeedCtrlR` at `0x19cd4`. V0 uses route `e3`, command `3023`, byte `03` and three little-endian floats in argument order 3, 1, 2. Establish axis signs, speed limits and a reliable stop before adding movement. |
| Mirror and idle timer | `cameraSetImageFlipHorizonU` at `0x2aea8` and `cameraSetSuspendTimeU` at `0x2af58` use extension selector 6 for writes. Prefixes are `14 01 <bool>` and `0b 02 <u16-le>`, padded to 60 bytes. Timer units and persistence need verification. |
| Lens focus | Main `0x1000a086c` calls `cameraSetFocusAbsolute` at `0x36990`, which uses `uvcFocusAbsoluteSet` at `0x470a0`. Terminal 1, selector `08` for auto (one byte) and `06` for absolute (two bytes). Reads returned auto 1 and range 0-100 in steps of 1. The camera terminal bitmap `1a 1e 00` omits the focus bits. Successful reads alone do not prove a movable lens or working focus writes. |

### Center's optional OSC interface

The app also ships zlib-compressed TouchOSC XML examples under
`Resources/touchosc`. Its OSC address strings and the
[vendor reference](https://www.obsbot.com/explore/obsbot-center/osc)
agree on the core commands. With Center running and OSC enabled,
`/OBSBOT/WebCam/General/WakeSleep` accepts 1 for wake and 0 for sleep.
`/OBSBOT/WebCam/Tiny/ToggleAILock` accepts 1 for lock and 0 for unlock.
An optional leading integer selects a zero-based device index. The current
device is the default. See rows 8, 14, 47 and 77-78 in the
[Center OSC command reference](https://resource-cdn.obsbothk.com/download/obsbot-tail-2/osc/obsbot_center_osc_definition20260508.xlsx).
OSC was left disabled and untested. The direct USB CLI has no OSC dependency.
