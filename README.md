# Audeze Linux

An unofficial Linux app for the settings of the **Audeze Maxwell 2 ANC** headset, written in
Rust with [Slint](https://slint.dev). It follows the layout of Audeze's Windows app.

> This project is not made, supported or approved by Audeze. "Audeze" and "Maxwell" are
> trademarks of their owner. Use it at your own risk.

![The Sound page](docs/sound.png)

| | |
| --- | --- |
| ![The Equalizer page](docs/equalizer.png) | ![The Product Settings page](docs/settings.png) |

## What it does

- **Sound:** game/chat mix, sidetone, noise cancelling and the microphone's noise filter
- **Equalizer:** the built-in presets and four custom ones, which can be named, saved to a
  file and loaded again
- **Product settings:** automatic shutdown, volume of the voice prompts, firmware versions,
  factory reset
- Battery, microphone and connection status, also when you change something on the headset
- System tray, start at boot (hidden in the tray if you like), light and dark theme

## Supported hardware

Only the **Maxwell 2 ANC with the Xbox USB dongle** (USB ID `3329:4ba8`). Other Maxwell
models speak a different protocol or are untested. Run `lsusb` to see which dongle you have.

## Install

### Arch Linux

    git clone https://github.com/Sir-MmD/audeze-linux
    cd audeze-linux/packaging
    makepkg -si

### Other distributions

You need Rust 1.95 or newer, a C compiler, `pkg-config` and the development files of
fontconfig. The app was only tested on Arch Linux with KDE Plasma.

    git clone https://github.com/Sir-MmD/audeze-linux
    cd audeze-linux
    cargo build --release --locked -p audeze-app
    sudo install -Dm755 target/release/audeze-app -t /usr/local/bin
    sudo install -Dm644 packaging/audeze-app.desktop -t /usr/local/share/applications
    sudo install -Dm644 assets/free/icon.png /usr/local/share/icons/hicolor/256x256/apps/audeze-app.png
    sudo install -Dm644 packaging/70-audeze-app.rules -t /etc/udev/rules.d
    sudo udevadm control --reload

**After installing, unplug the dongle and plug it back in.** The USB rules give you access to
the headset's settings, and they only apply to a newly connected dongle.

## Two outputs: Game and Chat

With the USB rules and PipeWire, the headset shows up as two outputs. Send games and music to
**Game** and voice chat to **Chat**, and the Game/Chat Mix sets the balance between them. If you
do not need that, use Game for everything and leave the mix in the middle.

If you hear nothing, first check that the headset is the selected output in your sound settings.

## Good to know

- Firmware cannot be installed with this app. It only tells you if there is a newer version.
- When it starts, the app downloads two public files from Audeze's servers: the newest
  firmware version and the news for this headset. It sends nothing about you or your headset.
- Only one program at a time can control the headset.
- Settings are in `~/.config/audeze-linux/settings.json`. "Start at Boot" creates
  `~/.config/autostart/audeze-app.desktop`.
- `audeze-app --demo` shows the app with a simulated headset.

## Development

    cargo run -p audeze-app -- --demo
    cargo test --workspace

| Path | What |
| --- | --- |
| `crates/maxwell-core` | The headset's protocol, the USB connection and a simulated headset |
| `crates/audeze-app` | The app: `ui/` is the interface, `src/controller.rs` connects it to the headset |
| `assets/free` | Icons, pictures and fonts |
| `packaging` | USB rules, launcher and Arch package |

- `cargo run -p maxwell-core --example status` prints what the headset reports and changes nothing.
- `cargo run -p maxwell-core --example check -- FOLDER` changes every setting a little, reads it
  back, and restores what was there. The old settings are kept in `FOLDER/before.txt`.
- `cargo run -p audeze-app --example shots -- FOLDER` saves a picture of every screen.

Close the app before you use `status` or `check`.

## Licence and credits

Copyright © 2026 Sir-MmD. Licensed under the [GNU General Public License](LICENSE), version 3
or later.

- The packet layouts were learned from [AudezeOverlay](https://github.com/temdah/AudezeOverlay)
  (MIT).
- Icons are from [Lucide](https://lucide.dev) (ISC and MIT). The fonts are Urbanist and Michroma
  (SIL Open Font License).
- The interface is made with [Slint](https://slint.dev) (GPLv3).

[NOTICE](NOTICE) has the details. The repository contains no artwork, fonts or code from Audeze.
