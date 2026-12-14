# tinybat

A tiny battery indicator for the Windows taskbar. No webview, no runtime, no background
service: one small Rust exe that sleeps almost all the time.

Supported now:
- **Pulsar wireless mice** on the 2.4 GHz dongle
- **Logitech G522 LIGHTSPEED** headset

Planned: Bluetooth devices (keyboards, headsets, phones, tablets), more headsets.

## What you see

- **Tray icon**: the lowest battery among your devices, as plain digits drawn from a
  built-in pixel font. The color shows the level: green above 50%, amber from 20% to
  50%, red below 20% (darker shades on a light taskbar, so they stay readable).
  - an underline under the digits means charging
  - digits cut out of a solid block means 15% or less
  - plain white or black `--` means no reading yet
- **Hover**: a tooltip listing every device.
- **Left-click**: a small black-and-white popup with one row per device (icon, name,
  percentage, bar). It closes when you click away or press Esc, and holds no memory
  while closed.
- **Right-click**: Refresh, Start with Windows, Quit.

## Install

Download `tinybat.exe` from the [releases page](../../releases) and run it. Turn on
"Start with Windows" from the right-click menu if you want it at login.

## Resource use

It reads the devices once a minute, on a short-lived thread, and redraws the icon only
when the number changes. The headset is read by listening, which costs no CPU while it
is quiet (see below). There are no fonts, images or UI frameworks loaded. Check it
yourself in Task Manager > Details.

## Renaming devices

tinybat shows the name the device reports, which for the Pulsar dongle is the dongle's
name rather than the mouse's. To change a name, create a text file called `tinybat.ini`
next to `tinybat.exe`:

```
# lines starting with # are ignored
Pulsar 8K Dongle = Pulsar X2 CrazyLight
```

The left side is the name tinybat currently shows, or the device id that
`tinybat --once` prints in square brackets (for example `pulsar:3710:abcd`). Case does
not matter. Restart is not needed: the file is read on every refresh. If you create the
file in Notepad, make sure the name is `tinybat.ini` and not `tinybat.ini.txt`.

## Command line

```
tinybat --once     print the readings and exit
tinybat --watch    print the readings every minute
tinybat --probe    Logitech headset probe: writes tinybat-probe.txt (see below)
```

## Pulsar notes

- The protocol is community reverse engineering, not an official spec. This project is
  not affiliated with Pulsar.
- It talks to the dongle's vendor HID interface (vendor ID `0x3710`, usage page
  `0xFF02`). Pulsar's own software may hold the interface at the same time; if a reading
  never arrives, close it and try again.
- A sleeping mouse does not answer. tinybat then shows the last reading in grey.

## Logitech G522 notes

- Logitech doesn't document this. The format was worked out from a capture of a real
  headset and matches the layout of Logitech's PRO X 2 driver in Linux. Not affiliated
  with Logitech.
- tinybat only **listens** on the dongle's vendor interface (usage page `0xFFA0`); it
  never sends anything to the headset.
- The headset reports its battery by itself, for example when it is switched on. If you
  start tinybat while the headset is already on, the reading may not appear until the
  headset next reports. Switching the headset off and on gives an immediate reading.
- When the headset is off, tinybat shows the last reading in grey.
- Not yet verified against more headsets: the exact byte for the percentage (it matched
  a headset at 30%) and the charging flag. Reports welcome as an issue.

### Headset probe

To add support for another headset we first need to see what its dongle says. Put
`probe.bat` (from the releases page) next to `tinybat.exe` and double-click it with the
headset on. It only reads from your Logitech devices, never changes a setting, and saves
`tinybat-probe.txt` (device names and IDs, no serial numbers or personal data). Attach
that file to an issue, together with the battery percentage your headset showed at the
time.

## Build

```
cargo build --release
```

Needs Rust and a Windows machine (the MSVC toolchain). `cargo test` also runs the
protocol, icon and naming tests on other platforms.

## Adding a device

A provider is one function that takes the shared HID device list and returns a list of
`Device`s (name, kind, reading). Write it in its own file, then add one line to
`scan_all()` in `src/battery.rs`. `src/pulsar.rs` (polls the device) and `src/g522.rs`
(listens) are the examples. The popup already has icons for mouse, keyboard, headset,
phone, tablet and other.

## Release

Push a tag (`git tag v0.2.0 && git push --tags`) and GitHub Actions builds the exe and
attaches it to a release.

## License

MIT
