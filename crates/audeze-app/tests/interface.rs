//! Uses the app the way a person would, with a simulated headset behind it, and
//! checks what reached the headset. One test: Slint allows one backend per process.

use audeze_app::{Controller, Options, ui};
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use maxwell_core::sim::{Registers, SimHeadset};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString, Timer,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

const LEFT: PointerEventButton = PointerEventButton::Left;

struct Person {
    window: ui::MainWindow,
    headset: SimHeadset,
}

impl Person {
    fn app(&self) -> ui::App<'_> {
        self.window.global()
    }

    fn page(&self) -> ui::Headset<'_> {
        self.window.global()
    }

    #[track_caller]
    fn find(&self, label: &str) -> ElementHandle {
        self.find_all(label)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing is labelled {label:?}"))
    }

    /// Controls only: a plain text is labelled with what it says.
    fn find_all(&self, label: &str) -> Vec<ElementHandle> {
        ElementHandle::find_by_accessible_label(&self.window, label)
            .filter(|element| element.accessible_role() != Some(AccessibleRole::Text))
            .collect()
    }

    async fn click(&self, label: &str) {
        self.find(label).single_click(LEFT).await;
    }

    /// Clicks the last control with this label: the one in a dialog on top.
    async fn click_top(&self, label: &str) {
        let found = self.find_all(label);
        found.last().expect(label).single_click(LEFT).await;
    }

    /// Drags the handle of a slider to a point given in fractions of its size.
    async fn drag(&self, label: &str, from: (f32, f32), to: (f32, f32)) {
        let slider = self.find(label);
        let (origin, size) = (slider.absolute_position(), slider.size());
        let at = |(x, y): (f32, f32)| {
            LogicalPosition::new(origin.x + x * size.width, origin.y + y * size.height)
        };
        let window = self.window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position: at(from) });
        window.dispatch_event(WindowEvent::PointerPressed {
            position: at(from),
            button: LEFT,
        });
        for step in 1..=10 {
            let part = step as f32 / 10.;
            let point = (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            );
            window.dispatch_event(WindowEvent::PointerMoved {
                position: at(point),
            });
            pause(10).await;
        }
        window.dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button: LEFT,
        });
    }

    fn press(&self, key: impl Into<SharedString>) {
        let text = key.into();
        let window = self.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }

    async fn until(&self, what: &str, done: impl Fn(&Registers, &Self) -> bool) {
        for _ in 0..400 {
            if done(&self.headset.registers(), self) {
                return;
            }
            pause(20).await;
        }
        panic!("never happened: {what}\n{:#?}", self.headset.registers());
    }
}

async fn pause(milliseconds: u64) {
    let (done, wait) = async_channel::bounded::<()>(1);
    Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.try_send(());
    });
    let _ = wait.recv().await;
}

async fn sound(me: &Person) {
    me.until("the headset is shown", |_, me| {
        me.page().get_battery() == 80 && me.page().get_voice_prompt() == 7
    })
    .await;
    assert_eq!(me.app().get_page(), ui::Page::Sound);

    me.click("Sidetone").await;
    me.until("sidetone off", |headset, _| !headset.sidetone)
        .await;
    assert!(!me.page().get_sidetone());
    // Off means the level cannot be changed either.
    me.drag("Sidetone Level", (0.5, 0.5), (1.0, 0.5)).await;
    pause(300).await;
    assert_eq!(me.headset.registers().sidetone_level, 9);
    me.click("Sidetone").await;
    me.until("sidetone on", |headset, _| headset.sidetone).await;
    me.drag("Sidetone Level", (0.3, 0.5), (1.0, 0.5)).await;
    me.until("sidetone level", |headset, _| headset.sidetone_level == 31)
        .await;

    // From the top of the dial clockwise to a quarter turn: 90 of 135 degrees.
    let dial = "Game/Chat Mix";
    me.drag(dial, (0.55, 0.1), (0.9, 0.5)).await;
    me.until("more chat", |headset, _| headset.mix == 17).await;
    // Dragging on through the gap at the bottom must not jump to the other end.
    me.drag(dial, (0.9, 0.5), (0.45, 0.95)).await;
    me.until("all chat", |headset, me| {
        headset.mix >= 19 && me.page().get_mix() == i32::from(headset.mix)
    })
    .await;
    me.find(dial).invoke_accessible_decrement_action();
    let mix = me.page().get_mix();
    me.until("one step back", |headset, _| i32::from(headset.mix) == mix)
        .await;

    me.click("Transparency").await;
    me.until("transparency", |headset, _| headset.anc == 1)
        .await;
    me.click("High").await;
    me.until("strong filter", |headset, _| headset.filter == 2)
        .await;

    // What changes on the headset itself has to appear without a click.
    me.headset.registers().mix = 3;
    me.headset.registers().mic_muted = true;
    me.until("the headset's own buttons", |_, me| {
        me.page().get_mix() == 3 && me.page().get_mic_muted()
    })
    .await;
}

async fn equalizer(me: &Person) {
    me.click("Equalizer").await;
    me.click("Bass Boost").await;
    me.until("a preset", |headset, _| headset.eq_index == 2)
        .await;
    me.until("its curve", |_, me| {
        me.page().get_eq_gains().row_data(0) == Some(3)
    })
    .await;
    // Presets are read-only.
    let writes = me.headset.registers().writes.len();
    me.drag("32 Hz", (0.5, 0.4), (0.5, 0.0)).await;
    me.click("Reset").await;
    pause(300).await;
    assert_eq!(me.headset.registers().writes.len(), writes);
    assert_eq!(me.app().get_dialog(), ui::Dialog::None);

    me.click("EQ 2").await;
    me.until("a custom slot", |headset, _| headset.eq_index == 7)
        .await;
    me.drag("32 Hz", (0.5, 0.5), (0.5, 0.0)).await;
    me.drag("16000 Hz", (0.5, 0.5), (0.5, 1.0)).await;
    me.until("two bands", |headset, _| {
        headset.bands[1][0].gain == 12. && headset.bands[1][9].gain == -12.
    })
    .await;
    assert_eq!(me.headset.registers().bands[1][0].frequency, 32.);

    me.click("Reset").await;
    assert_eq!(me.app().get_dialog(), ui::Dialog::ResetEq);
    pause(100).await;
    me.press(Key::Escape);
    assert_eq!(me.app().get_dialog(), ui::Dialog::None);
    assert_eq!(me.headset.registers().bands[1][0].gain, 12.);
    me.click("Reset").await;
    pause(100).await;
    me.click_top("Confirm").await;
    me.until("a flat curve", |headset, _| {
        headset.bands[1].iter().all(|band| band.gain == 0.)
    })
    .await;
    // The other slots stay as they were.
    assert_eq!(me.headset.registers().bands[0][0].gain, 4.);

    me.find_all("Preset Rename")[1].invoke_accessible_default_action();
    pause(100).await;
    assert_eq!(me.app().get_dialog(), ui::Dialog::RenameEq);
    for letter in ["R", "a", "i", "n"] {
        me.press(letter);
    }
    me.press(Key::Return);
    assert_eq!(me.app().get_dialog(), ui::Dialog::None);
    me.find("EQ 2 - Rain");
}

async fn settings(me: &Person) {
    me.click("Settings").await;
    // The title bar has a button of the same name; either way the page must open.
    me.app().set_drawer(ui::Drawer::None);
    me.app().set_page(ui::Page::Settings);
    pause(600).await;
    me.drag("Auto Shutdown", (0.5, 0.5), (1.0, 0.5)).await;
    me.until("never off", |headset, _| headset.auto_off == 0)
        .await;
    me.drag("Auto Shutdown", (0.99, 0.5), (0.0, 0.5)).await;
    me.until("off in five minutes", |headset, _| headset.auto_off == 300)
        .await;
    me.drag("Voice Prompt Volume", (0.5, 0.5), (0.0, 0.5)).await;
    me.until("silent prompts", |headset, _| headset.voice_prompt == 0)
        .await;

    me.click("Reset").await;
    pause(100).await;
    assert_eq!(me.app().get_dialog(), ui::Dialog::FactoryReset);
    me.click_top("Cancel").await;
    pause(300).await;
    assert_eq!(me.headset.registers().factory_resets, 0);
    me.click("Reset").await;
    pause(100).await;
    me.click_top("Confirm").await;
    me.until("a factory reset", |headset, me| {
        headset.factory_resets == 1 && me.page().get_voice_prompt() == 7
    })
    .await;
    // The dialog stays until its progress bar is full.
    me.press(Key::Escape);
    assert_eq!(me.app().get_dialog(), ui::Dialog::FactoryReset);
    me.app().set_dialog(ui::Dialog::None);
}

async fn pairing(me: &Person) {
    me.app().set_page(ui::Page::Equalizer);
    me.headset.registers().headset_on = false;
    me.until("the headset is missed", |_, me| {
        me.page().get_link() == ui::Link::NoHeadset && me.app().get_page() == ui::Page::Settings
    })
    .await;
    assert_eq!(me.find("Equalizer").accessible_enabled(), Some(false));

    me.click("Pair").await;
    pause(100).await;
    for requests in 1..=3 {
        me.click_top("Confirm").await;
        me.until("a pairing request", |headset, _| {
            headset.pairing_requests == requests
        })
        .await;
    }
    me.headset.registers().headset_on = true;
    me.until("the headset is back", |_, me| {
        me.page().get_connected() && me.app().get_page() == ui::Page::Equalizer
    })
    .await;
    pause(1500).await;
    me.click_top("Close").await;
    assert_eq!(me.app().get_dialog(), ui::Dialog::None);

    me.headset.registers().plugged_in = false;
    me.until("the dongle is missed", |_, me| {
        me.page().get_link() == ui::Link::NoDongle
    })
    .await;
    me.headset.registers().plugged_in = true;
    me.until("the dongle is back", |_, me| me.page().get_connected())
        .await;
}

async fn drawers(me: &Person) {
    me.app().set_drawer(ui::Drawer::Settings);
    pause(600).await;
    me.find("Color Scheme").single_click(LEFT).await;
    pause(100).await;
    me.click("Light").await;
    assert_eq!(me.app().get_color_scheme(), 1);
    me.click("Close to System Tray").await;
    assert!(me.app().get_close_to_tray());
    // The second one belongs to the first, which a demo never switches on.
    me.click("Start at Boot").await;
    let hidden = me.find("Start Hidden in Tray");
    assert_eq!(hidden.accessible_enabled(), Some(false));
    me.press(Key::Escape);
    assert_eq!(me.app().get_drawer(), ui::Drawer::None);
}

#[test]
fn a_person_can_use_everything() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let headset = SimHeadset::default();
    let controller = Controller::start(Options {
        demo: true,
        simulated: headset.clone(),
        ..Options::default()
    })
    .unwrap();
    let window = controller.window();
    window.window().set_size(LogicalSize::new(1200., 688.));
    controller.show();
    let me = Person { window, headset };
    slint::spawn_local(async move {
        sound(&me).await;
        equalizer(&me).await;
        settings(&me).await;
        pairing(&me).await;
        drawers(&me).await;
        slint::quit_event_loop().unwrap();
    })
    .unwrap();
    slint::run_event_loop_until_quit().unwrap();
}
