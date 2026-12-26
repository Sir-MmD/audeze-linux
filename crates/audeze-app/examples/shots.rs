//! Saves a picture of every page and dialog, with a simulated headset.
//! `cargo run -p audeze-app --example shots -- FOLDER [WIDTH HEIGHT]`

use audeze_app::{Controller, Options, ui};
use maxwell_core::sim::{Registers, SimHeadset};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Timer,
    platform::{PointerEventButton, WindowEvent},
};
use std::{fs::File, path::PathBuf, time::Duration};

struct Shot {
    name: &'static str,
    /// Where to click before taking the picture, if anywhere.
    click: Option<(f32, f32)>,
    setup: fn(&SimHeadset, &ui::App, &ui::Headset),
}

const SHOTS: &[Shot] = &[
    Shot {
        name: "sound",
        click: None,
        setup: |sim, app, _| {
            let mut registers = sim.registers();
            registers.sidetone = false;
            registers.battery = 86;
            app.set_page(ui::Page::Sound);
        },
    },
    Shot {
        name: "sidebar",
        click: Some((40., 140.)),
        setup: |_, _, _| {},
    },
    Shot {
        name: "sidebar-closed",
        click: Some((40., 140.)),
        setup: |_, _, _| {},
    },
    Shot {
        name: "sound-changed",
        click: None,
        setup: |_, _, headset| {
            headset.invoke_set_mix(5);
            headset.invoke_set_sidetone(true);
            headset.invoke_set_anc(2);
        },
    },
    Shot {
        name: "equalizer",
        click: None,
        setup: |_, app, _| app.set_page(ui::Page::Equalizer),
    },
    Shot {
        name: "equalizer-custom",
        click: None,
        setup: |_, _, headset| headset.invoke_select_eq(6),
    },
    Shot {
        name: "rename",
        click: None,
        setup: |_, app, _| app.set_dialog(ui::Dialog::RenameEq),
    },
    Shot {
        name: "reset-eq",
        click: None,
        setup: |_, app, _| app.set_dialog(ui::Dialog::ResetEq),
    },
    Shot {
        name: "message",
        click: None,
        setup: |_, app, _| {
            app.set_message_outcome(ui::Outcome::Success);
            app.set_message_title("Saving Complete".into());
            app.set_message_text("File successfully saved.".into());
            app.set_dialog(ui::Dialog::Message);
        },
    },
    Shot {
        name: "factory-reset",
        click: None,
        setup: |_, app, _| app.set_dialog(ui::Dialog::FactoryReset),
    },
    Shot {
        name: "settings",
        click: None,
        setup: |_, app, _| {
            app.set_dialog(ui::Dialog::None);
            app.set_page(ui::Page::Settings);
        },
    },
    Shot {
        name: "drawer-settings",
        click: None,
        setup: |_, app, _| app.set_drawer(ui::Drawer::Settings),
    },
    Shot {
        name: "drawer-schemes",
        click: Some((1060., 113.)),
        setup: |_, _, _| {},
    },
    Shot {
        name: "drawer-tray",
        click: Some((1165., 247.)),
        setup: |_, _, _| {},
    },
    Shot {
        name: "drawer-notifications",
        click: None,
        setup: |_, app, _| {
            app.set_drawer(ui::Drawer::Notifications);
        },
    },
    Shot {
        name: "drawer-notices",
        click: None,
        setup: |_, app, _| {
            let notice = |id: &str, text: &str, link: &str, new| ui::Notice {
                id: id.into(),
                text: text.into(),
                date: "26 Dec 2026".into(),
                link: link.into(),
                new,
            };
            app.set_notices(slint::ModelRc::new(slint::VecModel::from(vec![
                notice("a", "Firmware 1.0.6.0 is available. Install it with Audeze's own app on Windows or macOS.", "", true),
                notice("b", "Happy holidays from your friends at Audeze.", "https://www.audeze.com/", false),
            ])));
            app.set_new_notices(1);
        },
    },
    Shot {
        name: "licenses",
        click: None,
        setup: |_, app, _| {
            app.set_drawer(ui::Drawer::None);
            app.set_dialog(ui::Dialog::Licenses);
        },
    },
    Shot {
        name: "light-settings",
        click: None,
        setup: |_, app, _| {
            app.set_dialog(ui::Dialog::None);
            app.invoke_set_color_scheme(1);
        },
    },
    Shot {
        name: "light-sound",
        click: None,
        setup: |_, app, _| app.set_page(ui::Page::Sound),
    },
    Shot {
        name: "light-equalizer",
        click: None,
        setup: |_, app, _| app.set_page(ui::Page::Equalizer),
    },
    Shot {
        name: "no-headset",
        click: None,
        setup: |sim, app, _| {
            app.invoke_set_color_scheme(2);
            sim.registers().headset_on = false;
        },
    },
    Shot {
        name: "pair",
        click: None,
        setup: |_, app, _| app.set_dialog(ui::Dialog::PairDongle),
    },
    Shot {
        name: "no-device",
        click: None,
        setup: |sim, app, _| {
            app.set_dialog(ui::Dialog::None);
            sim.registers().plugged_in = false;
        },
    },
    Shot {
        name: "no-permission",
        click: None,
        setup: |_, app, headset| {
            app.set_install_command("sudo ./audeze-linux-x86_64 --install".into());
            headset.set_link(ui::Link::NoPermission);
        },
    },
    Shot {
        // After "no-device", since a session keeps to the device it began with.
        name: "no-anc",
        click: None,
        setup: |sim, app, _| {
            *sim.registers() = Registers::new(0x4b2e);
            app.set_page(ui::Page::Sound);
        },
    },
    Shot {
        name: "no-dongle",
        click: None,
        setup: |_, app, _| app.set_page(ui::Page::Settings),
    },
];

fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("a folder to write to"));
    let mut number = |fallback| {
        let text = arguments.next();
        text.map_or(fallback, |text| text.parse().expect("a number"))
    };
    let (width, height) = (number(1200.), number(688.));

    let simulated = SimHeadset::default();
    let controller = Controller::start(Options {
        demo: true,
        simulated: simulated.clone(),
        ..Options::default()
    })
    .expect("the window opens");
    let window = controller.window();
    window.global::<ui::App>().invoke_set_color_scheme(2);
    window.window().set_size(LogicalSize::new(width, height));
    controller.show();

    slint::spawn_local(async move {
        for shot in SHOTS {
            sleep(300).await;
            (shot.setup)(
                &simulated,
                &window.global::<ui::App>(),
                &window.global::<ui::Headset>(),
            );
            if let Some((x, y)) = shot.click {
                let position = LogicalPosition::new(x, y);
                let button = PointerEventButton::Left;
                for event in [
                    WindowEvent::PointerMoved { position },
                    WindowEvent::PointerPressed { position, button },
                    WindowEvent::PointerReleased { position, button },
                ] {
                    window.window().dispatch_event(event);
                }
            }
            // Long enough for a headset to be noticed missing.
            sleep(if shot.name.starts_with("no-") {
                5000
            } else {
                1800
            })
            .await;
            let picture = window.window().take_snapshot().expect("a snapshot");
            let file = File::create(folder.join(shot.name).with_extension("png")).unwrap();
            let mut encoder = png::Encoder::new(file, picture.width(), picture.height());
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(picture.as_bytes()).unwrap();
            println!("{} {}x{}", shot.name, picture.width(), picture.height());
        }
        slint::quit_event_loop().unwrap();
    })
    .unwrap();
    slint::run_event_loop_until_quit().unwrap();
}

async fn sleep(milliseconds: u64) {
    let (done, wait) = async_channel::bounded::<()>(1);
    Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.try_send(());
    });
    let _ = wait.recv().await;
}
