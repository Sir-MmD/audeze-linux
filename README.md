<div align="center">

<img src="assets/free/icon.png" width="96" alt="">

# Audeze Linux

**Unofficial Linux app for Audeze Maxwell headsets**

[![Release v0.1.0](https://img.shields.io/badge/release-v0.1.0-blue)](https://github.com/Sir-MmD/audeze-linux/releases/latest)
[![License GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

![The Sound page](docs/sound.png)

</div>

| Equalizer | Product settings |
| --- | --- |
| ![The Equalizer page](docs/equalizer.png) | ![The Product Settings page](docs/settings.png) |

## Features

- **Sound:** game/chat mix, sidetone, active noise cancelling and transparency, microphone noise filter
- **Equalizer:** six presets and four custom 10-band curves that you can name, save and load
- **Headset:** automatic shutdown, voice prompt volume, dongle pairing, factory reset
- **Status:** battery, microphone, connection, and a notice when there is new firmware
- **Desktop:** system tray, start at boot (hidden if you like), light and dark theme
- Follows changes you make on the headset itself, and uses the layout of Audeze's Windows app

## Supported headsets

| Headset | Connection | USB ID | Status |
| --- | --- | --- | --- |
| **Maxwell 2 ANC** | Xbox dongle | `3329:4ba8` | ✅ Tested |
| | PlayStation dongle | `3329:4ba9` | Should work |
| | USB cable (PlayStation) | `3329:4baa` | Should work |
| | USB cable (Xbox) | `3329:4bae` | Unconfirmed |
| **Maxwell 2** | Xbox dongle | `3329:4b28` | Should work |
| | PlayStation dongle | `3329:4b29` | Should work |
| | USB cable (PlayStation) | `3329:4b2a` | Unconfirmed |
| | USB cable (Xbox) | `3329:4b2e` | Should work |
| **Maxwell** | Xbox dongle | `3329:4b18` | Should work |
| | PlayStation dongle | `3329:4b19` | Should work |
| | USB cable (PlayStation) | `3329:4b1a` | Should work |
| | USB cable (Xbox) | `3329:4b1e` | Should work |

- **Tested:** every setting was changed and read back on a real headset with this app.
- **Should work:** not tested with this app yet, but other projects use the same commands on this device.
- **Unconfirmed:** expected to work like the others, but nobody has reported it.

`lsusb` shows your USB ID. If yours is not marked as tested, please
[tell us how it went](https://github.com/Sir-MmD/audeze-linux/issues). Noise cancelling is only there
on the ANC model. Bluetooth and other Audeze headsets (Mobius, Penrose and so on) are not supported.

## Install

The app is a single file for 64-bit x86. It runs on Ubuntu 22.04, Debian 12 and other
distributions from 2022 or later. Download `audeze-linux-x86_64` from the
[latest release](https://github.com/Sir-MmD/audeze-linux/releases/latest), then:

    chmod +x audeze-linux-x86_64
    sudo ./audeze-linux-x86_64 --install

**Unplug the dongle, plug it back in,** and start Audeze Linux from the menu. The installation adds the
menu entry and a USB rule that lets you open the headset without being root. To update, do the same with the
new file. To remove everything:

    sudo audeze-app --uninstall

<details>
<summary><b>Arch Linux package</b></summary>

    git clone https://github.com/Sir-MmD/audeze-linux
    cd audeze-linux/packaging && makepkg -si

</details>

<details>
<summary><b>Build from source</b></summary>

You need Rust 1.95, a C compiler, `pkg-config` and the development files of fontconfig.

    cargo build --release --locked -p audeze-app
    sudo target/release/audeze-app --install

</details>

## Good to know

- **Game and Chat** appear as two outputs. Send voice chat to Chat and everything else to Game, and
  the mix sets the balance. No sound? Check that the headset is the selected output.
- Firmware cannot be installed with this app. For the first Maxwell, it does not check for new versions either.
- At start, the app downloads public files with firmware versions and news from Audeze's servers. It sends
  nothing about you or your headset.
- `audeze-app --demo` shows the app without a headset.

## Development

`crates/maxwell-core` is the protocol, with a simulated headset. `crates/audeze-app` is the app, with its
interface in `ui/`. Run `cargo test --workspace` before you send a change. With the app closed, this tests
every setting on a real headset and restores it afterwards:

    cargo run -p maxwell-core --example check -- FOLDER

`packaging/build-release.sh` builds the file for a release, in a container.

## Credits and licence

Copyright © 2026 Sir-MmD, [GPL-3.0-or-later](LICENSE).

This would not exist without [AudezeOverlay](https://github.com/temdah/AudezeOverlay) and
[audezeforlinux](https://github.com/junaydirfan/audezeforlinux) (both MIT), whose protocol work it builds on,
and the notes in [HeadsetControl](https://github.com/Sapd/HeadsetControl). Icons are from
[Lucide](https://lucide.dev), fonts are Urbanist and Michroma, and the interface uses
[Slint](https://slint.dev). [NOTICE](NOTICE) has the details, and `audeze-app --licenses` prints every licence.

This project is not made, supported or approved by Audeze. "Audeze" and "Maxwell" are trademarks of their
owner. The repository contains no artwork, fonts or code from Audeze. Use it at your own risk.
