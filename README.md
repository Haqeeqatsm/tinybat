# tinybat

A tiny battery indicator for the Windows taskbar. No webview, no runtime, no background
service: one small Rust exe that sleeps almost all the time.

Supported now (status in brackets):
- **Pulsar wireless mice** on the 2.4 GHz dongle (tested)
- **Logitech G522 LIGHTSPEED** headset (tested by a friend; passive reading)
- **Logitech mice and keyboards** over a Lightspeed/Unifying receiver, via the standard
  HID++ 2.0 battery features (written to the public spec, not yet tested on hardware)
- **Razer wireless mice** (written from OpenRazer's documented protocol, **untested**)
- **HyperX Cloud Alpha Wireless, Cloud II Wireless** and **Moondrop GM01 Pro**
  (written from HeadsetControl's documented protocol, **untested**)
- **Any Bluetooth device that reports a battery level to Windows**: this is how
  Keychron keyboards, Moondrop headsets, Bluetooth mice, headphones and some phones
  show up, with no protocol work

Not supported yet: Razer and Turtle Beach headsets (no usable protocol notes found),
iPhone and Android phones (they need a pairing/ADB-style link, far heavier than this app
should be; a phone appears only if Windows already reports its battery over Bluetooth).

"Untested" means: if yours does not show up, run **Run device probe...** (below) and send
the file in an issue.

## What you see

- **The bar** (default): one block per shown device, sitting inside the taskbar just left of
  the tray area: a picture of the device that fills like a gauge, the percentage in the
  level color (green above 50%, amber 20% to 50%, red below 20%), and the device name
  under it. Long names scroll. A bolt on the picture means charging. Click it for the
  popup, right-click it for the menu.
  - It is a child window of the taskbar itself, not a floating overlay, so it moves and
    hides with the taskbar and takes no screen space beyond the taskbar strip.
  - Right-click > Display > **Bar theme**: *Dark* (dark strip, white name, black outline)
    or *Light* (light strip, black name, white outline).
  - One small tray icon (the lowest battery) stays as the app's anchor.
  - **Honest caveat:** Windows has no official way to add widgets to the taskbar, so this
    uses the same trick as other taskbar monitors. It may sit slightly differently on some
    Windows 11 builds, or not show at all with the taskbar on the left or right edge; in
    that case tinybat falls back to tray icons automatically. Display > Tray icons
    switches manually.
- **Tray icons mode**: one static square icon per device, drawn at the real tray size so it
  stays sharp: a rounded outline, the device glyph (mouse, headset, keyboard, phone, tablet,
  other), the short device name and the battery number, big. A bolt next to the glyph means
  charging. The outline and text are white on a dark taskbar and black on a light one, and
  the whole icon turns red below 20% (not while charging). It only redraws when the reading,
  charging state or taskbar theme changes: no flipping, no timer.
  - Windows only gives a tray icon 16 to 32 pixels (100% to 200% display scaling). The name
    needs about 32 px to be readable, so on smaller sizes (100% to 150% scaling) the name is
    left out and the glyph and number get the room; the full name is always in the tooltip.
  - **Windows 11** hides new tray icons in the overflow (^) menu: switch tinybat on under
    Settings > Personalization > Taskbar > Other system tray icons.
- **Hover**: a tooltip for that device.
- **Left-click**: a small black-and-white popup with one row per device (icon, name,
  percentage, bar). Names too long to fit slowly scroll across so you can read them
  in full. It closes when you click away or press Esc, and holds no memory
  while closed.
  - The small **x** on a row hides that device everywhere (tray, popup, alerts).
    To bring it back: right-click > **Devices** and tick it. That menu is the main place
    to choose which devices are shown. The choice is remembered.
- **Low battery notice**: when a shown device reaches 20% (and again at 10%) a small
  black card pops up above the taskbar for a few seconds. It does not steal focus; click
  it to dismiss. Not shown while charging, and it re-arms once the battery is above 25%.
- **Right-click**: Refresh, Devices, Display, Start with Windows, Low battery alerts, Run device probe...,
  About tinybat, Quit.

## Install

Download `tinybat.exe` from the [releases page](../../releases) and run it. The first
run installs itself to `%LOCALAPPDATA%\tinybat`. To update, just run the new `tinybat.exe`:
it closes the running copy, replaces the installed exe, points "Start with Windows" at
the new one (if you had it on), deletes the old exe you ran or autostarted before, keeps
your `tinybat.ini`, and starts the new version. Use `tinybat.exe --portable` to run
without installing. Turn on "Start with Windows" from the right-click menu if you want
it at login.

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
tinybat --probe    device probe: writes tinybat-probe.txt (same as the menu item)
tinybat --portable run without installing to %LOCALAPPDATA%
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

### Device probe

Right-click the tray icon > **Run device probe...** (or `probe.bat` / `tinybat --probe`).
It lists what tinybat's readers see, every vendor-specific HID interface, and the
Logitech HID++ answers, then listens for 15 seconds, and saves `tinybat-probe.txt`
(Explorer opens with the file selected). It only reads, never changes a setting. It
holds device names, IDs and battery readings, no serial numbers. Bluetooth device names
can contain your name, so skim the file before attaching it to an issue, together with
the battery percentage the device showed at the time.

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
(listens) are the examples; `src/headsets.rs` is a table you can add a headset to. The popup already has icons for mouse, keyboard, headset,
phone, tablet and other.

## Release

Push a tag (`git tag v0.3.0 && git push --tags`) and GitHub Actions builds the exe and
attaches it to a release.

## Credits and licenses

tinybat is MIT. The Razer, HyperX and Moondrop request layouts were read from the
protocol documentation in [OpenRazer](https://github.com/openrazer/openrazer) (GPL-2.0)
and [HeadsetControl](https://github.com/Sapd/HeadsetControl) (GPL-3.0). No code was
copied; the readers here are written from scratch from those facts. Thanks to both
projects.

## License

MIT

The tray icon text uses the Inter font (SIL Open Font License 1.1, subset to ASCII, see `assets/Inter-LICENSE.txt`).
