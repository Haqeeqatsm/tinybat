# tinybat

A tiny, black-and-white battery indicator for the Windows taskbar. No webview, no
runtime, no background service: one small Rust exe that sleeps almost all the time.

Supported now: **Pulsar wireless mice** on the 2.4 GHz dongle.
Planned: Bluetooth devices (keyboards, headsets, phones, tablets), Logitech headsets.

## What you see

- **Tray icon**: the lowest battery among your devices, as plain digits. White on a dark
  taskbar, black on a light one (it follows the Windows theme).
  - an underline under the digits means charging
  - digits cut out of a solid block means 15% or less
  - `--` means no reading yet
- **Hover**: a tooltip listing every device.
- **Left-click**: a small black popup with one row per device (icon, name, percentage,
  bar). It closes when you click away or press Esc, and holds no memory while closed.
- **Right-click**: Refresh, Start with Windows, Quit.

## Install

Download `tinybat.exe` from the [releases page](../../releases) and run it. Turn on
"Start with Windows" from the right-click menu if you want it at login.

## Resource use

It reads the devices once a minute, on a short-lived thread, and redraws the icon only
when the number changes. The icon is drawn from a built-in pixel font, so there are no
fonts, images or UI frameworks loaded. Check it yourself in Task Manager > Details.

## Command line

```
tinybat --once     print the readings and exit
tinybat --watch    print the readings every minute
tinybat --probe    Logitech headset probe: writes tinybat-probe.txt (see below)
```

### Headset probe

Logitech doesn't document how its wireless headsets report battery, so to add support
for one we first need to see what its dongle says. Put `probe.bat` (from the releases
page) next to `tinybat.exe` and double-click it with the headset on. It only reads
from your Logitech devices, never changes a setting, and saves `tinybat-probe.txt`
(device names and IDs, no serial numbers or personal data). Attach that file to an issue.

## Pulsar notes

- The protocol is community reverse engineering, not an official spec. This project is
  not affiliated with Pulsar.
- It talks to the dongle's vendor HID interface (vendor ID `0x3710`, usage page
  `0xFF02`). Pulsar's own software may hold the interface at the same time; if a reading
  never arrives, close it and try again.
- A sleeping mouse does not answer. tinybat then shows the last reading in grey.

## Build

```
cargo build --release
```

Needs Rust and a Windows machine (the MSVC toolchain). `cargo test` also runs the
protocol and icon tests on other platforms.

## Adding a device

A provider is one function that returns a list of `Device`s (name, kind, reading).
Write it in its own file, then add one line to `scan_all()` in `src/battery.rs`.
`src/pulsar.rs` is the example. The popup already has icons for mouse, keyboard,
headset, phone, tablet and other.

## Release

Push a tag (`git tag v0.1.0 && git push --tags`) and GitHub Actions builds the exe and
attaches it to a release.

## License

MIT
