//! Connects the interface to the headset. Everything here runs on the interface
//! thread; other threads report back through one channel of `Message`s.

use crate::{
    autostart, date, install, instance,
    journal::{self, Journal},
    online::{self, Findings, News},
    settings::{self, ColorScheme, Settings},
    tray, ui,
};
use async_channel::Sender;
use maxwell_core::{hid::OpenError, sim::SimHeadset, *};
use slint::{CloseRequestResponse, ComponentHandle, Model as _, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    fs,
    os::unix::net::UnixListener,
    path::PathBuf,
    rc::{Rc, Weak},
    thread,
    time::{Duration, Instant},
};

/// How long the interface shows a change before the headset has to confirm it.
const TRUST: Duration = Duration::from_millis(1500);
/// ANC modes in the order the page lists them.
const ANC_ORDER: [Anc; 3] = [Anc::On, Anc::Off, Anc::Transparency];
const FILTER_ORDER: [Filter; 3] = [Filter::Off, Filter::Low, Filter::High];
const AUTO_OFF_NAMES: [&str; AUTO_OFF_CHOICES.len()] = [
    "5 min", "10 min", "15 min", "30 min", "45 min", "1 hr", "1.5 hr", "2 hr", "4 hr", "6 hr",
    "Never",
];

#[derive(Default)]
pub struct Options {
    /// Simulate a headset, touch no files and stay offline.
    pub demo: bool,
    /// Start in the system tray. The window opens anyway if there is no tray.
    pub hidden: bool,
    /// Where later starts of the app ask for the window.
    pub listener: Option<UnixListener>,
    /// The headset to simulate in a demo, if the caller wants to control it.
    pub simulated: SimHeadset,
}

enum Message {
    Headset(Event),
    Online(Findings),
    Show,
    /// Whether the desktop turned out to have a system tray.
    TrayFound(bool),
    EqSaved(Result<PathBuf, String>),
    EqLoaded {
        slot: u8,
        gains: Result<Gains, String>,
    },
    LogsSaved(Result<PathBuf, String>),
}

struct Models {
    gains: Rc<VecModel<i32>>,
    names: Rc<VecModel<SharedString>>,
}

struct Inner {
    this: Weak<RefCell<Inner>>,
    window: ui::MainWindow,
    tray: ui::Tray,
    headset: Handle,
    inbox: Sender<Message>,
    models: Models,
    settings: Settings,
    settings_path: Option<PathBuf>,
    /// The file that makes the desktop start the app.
    autostart_path: Option<PathBuf>,
    /// The desktop has a system tray that is ready for the icon.
    has_tray: bool,
    /// Started in the tray, and the window has not been opened yet.
    waiting_hidden: bool,
    started_hidden: bool,
    journal: Journal,
    /// The headset as last reported.
    state: State,
    /// Changes the headset has not confirmed yet, shown on top of `state`.
    pending: Vec<(Command, Instant)>,
    /// The page to go back to when the headset returns.
    interrupted: Option<ui::Page>,
    news: Vec<News>,
    newest_firmware: Vec<(Model, String)>,
}

#[derive(Clone)]
pub struct Controller(Rc<RefCell<Inner>>);

impl Controller {
    pub fn start(options: Options) -> Result<Self, slint::PlatformError> {
        let window = ui::MainWindow::new()?;
        let tray = ui::Tray::new()?;
        let (inbox, messages) = async_channel::unbounded();

        let mut journal = Journal::default();
        journal.note(format!("Audeze Linux {}", env!("CARGO_PKG_VERSION")));
        let mut settings_path = if options.demo { None } else { settings::path() };
        let settings = match settings_path.as_deref().map(Settings::load) {
            Some(Ok(settings)) => settings,
            Some(Err(error)) => {
                // Leave the file alone: the user may want to repair it.
                journal.note(format!(
                    "Settings not read, changes won't be saved: {error}"
                ));
                settings_path = None;
                Settings::default()
            }
            None => Settings::default(),
        };

        let autostart_path = if options.demo {
            None
        } else {
            autostart::path()
        };
        let sender = inbox.clone();
        tray::find(move |found| {
            let _ = sender.try_send(Message::TrayFound(found));
        });

        let sender = inbox.clone();
        let report = move |event| {
            let _ = sender.try_send(Message::Headset(event));
        };
        let headset = if options.demo {
            let simulated = options.simulated;
            let open = move |_| match simulated.registers().plugged_in {
                true => Ok(simulated.connect()),
                false => Err(OpenError::NotFound),
            };
            Handle::with_opener(open, report)
        } else {
            Handle::start(report)
        };
        if let Some(listener) = options.listener {
            let sender = inbox.clone();
            instance::listen(listener, move || {
                let _ = sender.try_send(Message::Show);
            });
        }
        if !options.demo {
            let sender = inbox.clone();
            thread::spawn(move || {
                let _ = sender.try_send(Message::Online(online::look()));
            });
        }

        let models = Models {
            gains: Rc::new(VecModel::from(vec![0; BANDS])),
            names: Rc::new(VecModel::from_iter(
                settings.eq_names.iter().map(SharedString::from),
            )),
        };
        let this = Self(Rc::new_cyclic(|this| {
            RefCell::new(Inner {
                this: this.clone(),
                window,
                tray,
                headset,
                inbox,
                models,
                settings,
                settings_path,
                autostart_path,
                has_tray: false,
                waiting_hidden: options.hidden,
                started_hidden: options.hidden,
                journal,
                state: State::default(),
                pending: vec![],
                interrupted: None,
                news: vec![],
                newest_firmware: vec![],
            })
        }));
        this.fill_constants();
        this.connect_headset_page();
        this.connect_app();
        this.0.borrow().render();
        this.0.borrow().render_settings();
        this.0.borrow().headset.set_relaxed(options.hidden);

        let weak = Rc::downgrade(&this.0);
        slint::spawn_local(async move {
            while let Ok(message) = messages.recv().await {
                let Some(inner) = weak.upgrade() else { break };
                Self(inner).receive(message);
            }
        })
        .map_err(|error| error.to_string())?;
        Ok(this)
    }

    pub fn window(&self) -> ui::MainWindow {
        self.0.borrow().window.clone_strong()
    }

    pub fn show(&self) {
        let mut inner = self.0.borrow_mut();
        inner.waiting_hidden = false;
        inner.headset.set_relaxed(false);
        // Wayland offers no way to raise a window, but a newly shown one is on top.
        if inner.window.window().is_visible() {
            let _ = inner.window.hide();
        }
        let _ = inner.window.show();
    }

    fn fill_constants(&self) {
        let inner = self.0.borrow();
        let headset = inner.window.global::<ui::Headset>();
        let strings = |names: &[&str]| -> ModelRc<SharedString> {
            ModelRc::new(VecModel::from_iter(names.iter().map(|name| (*name).into())))
        };
        headset.set_eq_gains(inner.models.gains.clone().into());
        headset.set_eq_names(inner.models.names.clone().into());
        headset.set_eq_presets(strings(&PRESETS.map(|(name, _)| name)));
        headset.set_eq_frequencies(ModelRc::new(VecModel::from_iter(
            BAND_FREQUENCIES.map(i32::from),
        )));
        headset.set_auto_off_names(strings(&AUTO_OFF_NAMES));
        let app = inner.window.global::<ui::App>();
        app.set_version(env!("CARGO_PKG_VERSION").into());
        app.set_install_command(install::command().unwrap_or_default().into());
    }

    /// A closure that runs `act` on the controller for as long as it exists.
    fn hook<A: 'static>(&self, act: impl Fn(&mut Inner, A) + 'static) -> impl Fn(A) + 'static {
        let weak = Rc::downgrade(&self.0);
        move |argument| {
            if let Some(inner) = weak.upgrade() {
                act(&mut inner.borrow_mut(), argument);
            }
        }
    }

    /// The same for callbacks without an argument.
    fn trigger(&self, act: impl Fn(&mut Inner) + 'static) -> impl Fn() + 'static {
        let hook = self.hook(move |inner, ()| act(inner));
        move || hook(())
    }

    fn connect_headset_page(&self) {
        let window = self.window();
        let headset = window.global::<ui::Headset>();
        headset.on_set_mix(self.hook(|inner, value| inner.send(Command::Mix(value as u8))));
        headset.on_set_sidetone(self.hook(|inner, on| inner.send(Command::Sidetone(on))));
        headset.on_set_sidetone_level(
            self.hook(|inner, level| inner.send(Command::SidetoneLevel(level as u8))),
        );
        headset.on_set_anc(self.hook(|inner, index: i32| {
            if let Some(mode) = ANC_ORDER.get(index as usize) {
                inner.send(Command::Anc(*mode));
            }
        }));
        headset.on_set_filter(self.hook(|inner, index: i32| {
            if let Some(level) = FILTER_ORDER.get(index as usize) {
                inner.send(Command::Filter(*level));
            }
        }));
        headset.on_select_eq(self.hook(|inner, index| inner.send(Command::EqSelect(index as u8))));
        let gain = self.hook(|inner, (band, gain): (i32, i32)| {
            if let Some(slot) = inner.custom_slot() {
                inner.send(Command::EqGain {
                    slot,
                    band: band as u8,
                    gain: gain as i8,
                });
            }
        });
        headset.on_set_eq_gain(move |band, value| gain((band, value)));
        headset.on_reset_eq(self.trigger(|inner| {
            if let Some(slot) = inner.custom_slot() {
                inner.set_gains(slot, [0; BANDS]);
            }
        }));
        headset.on_load_eq(self.trigger(Inner::load_eq));
        headset.on_save_eq(self.trigger(Inner::save_eq));
        let rename = self.hook(|inner, (slot, name): (i32, SharedString)| {
            let slot = slot as usize;
            if let Some(saved) = inner.settings.eq_names.get_mut(slot) {
                *saved = name.trim().to_owned();
                inner.models.names.set_row_data(slot, saved.as_str().into());
                inner.save_settings();
            }
        });
        headset.on_rename_eq(move |slot, name| rename((slot, name)));
        headset.on_set_auto_off(self.hook(|inner, index: i32| {
            if let Some(seconds) = AUTO_OFF_CHOICES.get(index as usize) {
                inner.send(Command::AutoOff(*seconds));
            }
        }));
        headset.on_set_voice_prompt(
            self.hook(|inner, level| inner.send(Command::VoicePrompt(level as u8))),
        );
        headset.on_pair_dongle(self.trigger(|inner| inner.send(Command::PairDongle)));
        headset.on_factory_reset(self.trigger(|inner| inner.send(Command::FactoryReset)));
    }

    fn connect_app(&self) {
        let window = self.window();
        let app = window.global::<ui::App>();
        app.on_set_color_scheme(self.hook(|inner, index: i32| {
            if let Some(scheme) = ColorScheme::ALL.get(index as usize) {
                inner.settings.color_scheme = *scheme;
                inner.save_settings();
                inner.render_settings();
            }
        }));
        app.on_set_close_to_tray(self.hook(|inner, on| {
            inner.settings.close_to_tray = on;
            inner.save_settings();
            inner.render_settings();
        }));
        app.on_set_start_at_boot(self.hook(|inner, on| inner.set_autostart(on)));
        app.on_set_start_hidden(self.hook(|inner, hidden| {
            inner.settings.start_hidden = hidden;
            inner.save_settings();
            inner.set_autostart(true);
        }));
        app.on_save_logs(self.trigger(Inner::save_logs));
        app.on_hide_notice(self.hook(|inner, id: SharedString| {
            remember(&mut inner.settings.hidden_notices, id.into());
            inner.save_settings();
            inner.render_notices();
        }));
        app.on_notices_seen(self.trigger(|inner| {
            for notice in inner.notices() {
                remember(&mut inner.settings.seen_notices, notice.id.into());
            }
            inner.save_settings();
            inner.render_notices();
        }));
        app.on_close_window(self.trigger(Inner::close));

        let close = self.trigger(Inner::close);
        window.window().on_close_requested(move || {
            close();
            CloseRequestResponse::KeepWindowShown
        });

        let tray = self.0.borrow().tray.clone_strong();
        tray.on_quit(|| {
            let _ = slint::quit_event_loop();
        });
        let weak = Rc::downgrade(&self.0);
        tray.on_open(move || {
            if let Some(inner) = weak.upgrade() {
                Self(inner).show();
            }
        });
    }

    fn receive(&self, message: Message) {
        match message {
            Message::Show => self.show(),
            Message::TrayFound(found) => {
                let mut inner = self.0.borrow_mut();
                inner.has_tray = found;
                inner.render_settings();
                // Nobody could reach the app without a tray.
                let stranded = !found && inner.waiting_hidden;
                drop(inner);
                if stranded {
                    self.show();
                }
            }
            message => self.0.borrow_mut().receive(message),
        }
    }
}

/// Adds to a short list of notification ids, dropping the oldest ones.
fn remember(list: &mut Vec<String>, id: String) {
    if !list.contains(&id) {
        list.push(id);
        if list.len() > 100 {
            list.remove(0);
        }
    }
}

impl Inner {
    fn send(&mut self, command: Command) {
        self.pending.retain(|(older, _)| !command.replaces(older));
        self.pending.push((command, Instant::now()));
        self.headset.send(command);
        self.render();
        // Without news from the headset, stop showing what it never confirmed.
        let this = self.this.clone();
        slint::Timer::single_shot(TRUST, move || {
            if let Some(inner) = this.upgrade() {
                let mut inner = inner.borrow_mut();
                if inner.expire() {
                    inner.render();
                }
            }
        });
    }

    /// Drops changes the headset had time to confirm. True if there were any.
    fn expire(&mut self) -> bool {
        let before = self.pending.len();
        self.pending.retain(|(_, sent)| sent.elapsed() < TRUST);
        self.pending.len() != before
    }

    fn close(&mut self) {
        if self.settings.close_to_tray && self.has_tray {
            self.headset.set_relaxed(true);
            let _ = self.window.hide();
        } else {
            let _ = slint::quit_event_loop();
        }
    }

    /// The headset as the user should see it.
    fn shown(&self) -> State {
        let mut state = self.state.clone();
        if state.link == Link::Connected {
            for (command, _) in &self.pending {
                command.preview(&mut state);
            }
        }
        state
    }

    /// The custom slot being shown, 0–3, or `None` while a preset is active.
    fn custom_slot(&self) -> Option<u8> {
        self.shown().eq_index?.checked_sub(FACTORY_PRESETS)
    }

    fn set_gains(&mut self, slot: u8, gains: Gains) {
        let old = self.shown().gains(FACTORY_PRESETS + slot);
        for (band, gain) in gains.into_iter().enumerate() {
            if old.is_none_or(|old| old[band] != gain) {
                self.send(Command::EqGain {
                    slot,
                    band: band as u8,
                    gain,
                });
            }
        }
    }

    fn receive(&mut self, message: Message) {
        match message {
            Message::Headset(Event::State(state)) => {
                self.note_changes(&state);
                self.state = *state;
                self.expire();
                if self.state.link != Link::Connected {
                    self.pending.clear();
                }
                self.choose_page();
                self.render();
            }
            Message::Headset(Event::Failed(command)) => {
                self.journal.note(format!("Not confirmed: {command:?}"));
                self.pending.retain(|(pending, _)| *pending != command);
                self.render();
                if command == Command::FactoryReset {
                    self.tell(
                        ui::Outcome::Error,
                        "Factory Reset Failed",
                        "The headset did not confirm the reset.",
                    );
                } else if matches!(command, Command::EqGain { .. })
                    && self.model().is_some_and(Model::stores_curves)
                {
                    self.tell(
                        ui::Outcome::Error,
                        "Saving Failed",
                        "The headset did not store the curve.",
                    );
                }
            }
            Message::Online(findings) => {
                for error in &findings.errors {
                    self.journal.note(error);
                }
                self.newest_firmware = findings.firmware;
                self.news = findings.news;
                self.render();
            }
            Message::EqSaved(result) => match result {
                Ok(_) => self.tell(
                    ui::Outcome::Success,
                    "Saving Complete",
                    "File successfully saved.",
                ),
                Err(error) => {
                    self.journal.note(format!("Preset not saved: {error}"));
                    self.tell(ui::Outcome::Error, "Saving Failed", "Failed to save file.");
                }
            },
            Message::EqLoaded { slot, gains } => match gains {
                Ok(gains) => {
                    self.set_gains(slot, gains);
                    self.tell(
                        ui::Outcome::Success,
                        "Load Complete",
                        "File successfully loaded.",
                    );
                }
                Err(error) => {
                    self.journal.note(format!("Preset not loaded: {error}"));
                    self.tell(ui::Outcome::Warning, "Load Failed", "Failed to load file.");
                }
            },
            Message::LogsSaved(result) => match result {
                Ok(_) => {}
                Err(error) => {
                    self.journal.note(format!("Log not saved: {error}"));
                    self.tell(ui::Outcome::Error, "Saving Failed", "Failed to save file.");
                }
            },
            Message::Show | Message::TrayFound(_) => {}
        }
    }

    fn note_changes(&mut self, new: &State) {
        if new.link != self.state.link {
            self.journal.note(format!("Connection: {:?}", new.link));
        }
        if let Some(device) = new.device.filter(|_| new.device != self.state.device) {
            let (name, port) = (
                device.model.name(),
                if device.wired { "cable" } else { "dongle" },
            );
            self.journal
                .note(format!("{name} {port} ({:04x})", device.product));
        }
        for (name, old, new) in [
            ("Headset", &self.state.headset_fw, &new.headset_fw),
            ("Dongle", &self.state.dongle_fw, &new.dongle_fw),
        ] {
            if let Some(version) = new.as_ref().filter(|_| new != old) {
                self.journal.note(format!("{name} firmware {version}"));
            }
        }
    }

    /// Without a headset only the settings page works, so show that one until it returns.
    fn choose_page(&mut self) {
        let app = self.window.global::<ui::App>();
        if self.state.link == Link::Connected {
            if let Some(page) = self.interrupted.take()
                && app.get_page() == ui::Page::Settings
            {
                app.set_page(page);
            }
        } else if app.get_page() != ui::Page::Settings {
            self.interrupted = Some(app.get_page());
            app.set_page(ui::Page::Settings);
        }
    }

    fn render(&self) {
        let state = self.shown();
        let headset = self.window.global::<ui::Headset>();
        headset.set_link(match state.link {
            Link::NoDongle => ui::Link::NoDongle,
            Link::NoPermission => ui::Link::NoPermission,
            Link::Busy => ui::Link::Busy,
            Link::NoHeadset => ui::Link::NoHeadset,
            Link::Stuck => ui::Link::Stuck,
            Link::Connected => ui::Link::Connected,
        });
        let model = self.model();
        let name = model.map(Model::name).unwrap_or_default();
        headset.set_name(name.into());
        headset.set_wired(state.device.is_some_and(|device| device.wired));
        headset.set_has_anc(model.is_none_or(Model::has_anc));
        headset.set_change_logs(
            match model {
                Some(Model::Maxwell) => "https://www.audeze.com/pages/maxwell-patch-notes",
                Some(Model::Maxwell2) => {
                    "https://www.audeze.com/pages/maxwell2-firmware-changelogs"
                }
                Some(Model::Maxwell2Anc) | None => {
                    "https://www.audeze.com/pages/maxwell-2-anc-firmware-changelogs"
                }
            }
            .into(),
        );
        let index = |position: Option<usize>| position.map_or(-1, |index| index as i32);
        headset.set_battery(state.battery.map_or(-1, i32::from));
        headset.set_mic_known(state.mic_muted.is_some());
        headset.set_mic_muted(state.mic_muted == Some(true));
        headset.set_mix(state.mix.unwrap_or(MIX_MAX / 2).into());
        headset.set_sidetone(state.sidetone == Some(true));
        headset.set_sidetone_level(state.sidetone_level.unwrap_or(0).into());
        headset.set_sidetone_max(state.sidetone_max.unwrap_or(31).into());
        headset.set_anc(index(
            state
                .anc
                .and_then(|anc| ANC_ORDER.iter().position(|mode| *mode == anc)),
        ));
        headset.set_filter(index(
            state
                .filter
                .and_then(|filter| FILTER_ORDER.iter().position(|level| *level == filter)),
        ));
        headset.set_eq_index(state.eq_index.map_or(-1, i32::from));
        let gains = state.eq_index.and_then(|index| state.gains(index));
        for (band, gain) in gains.unwrap_or_default().into_iter().enumerate() {
            if self.models.gains.row_data(band) != Some(gain.into()) {
                self.models.gains.set_row_data(band, gain.into());
            }
        }
        let auto_off = AUTO_OFF_CHOICES
            .iter()
            .position(|choice| Some(*choice) == state.auto_off);
        headset.set_auto_off(auto_off.unwrap_or(AUTO_OFF_CHOICES.len() - 1) as i32);
        headset.set_voice_prompt(state.voice_prompt.unwrap_or(0).into());
        headset.set_headset_firmware(state.headset_fw.as_deref().unwrap_or_default().into());
        headset.set_dongle_firmware(state.dongle_fw.as_deref().unwrap_or_default().into());
        headset.set_new_firmware(self.new_firmware().unwrap_or_default().into());
        self.render_notices();
        self.tray.set_status(
            match (state.link, state.battery) {
                (Link::Connected, Some(battery)) => format!("{name}, {battery}%"),
                (Link::Connected, None) => name.into(),
                _ => "No headset connected".into(),
            }
            .into(),
        );
    }

    fn render_settings(&self) {
        let app = self.window.global::<ui::App>();
        app.set_color_scheme(self.settings.color_scheme as i32);
        app.set_close_to_tray(self.settings.close_to_tray);
        app.set_start_at_boot(self.autostart_path.as_deref().is_some_and(autostart::is_on));
        app.set_start_hidden(self.settings.start_hidden);
        let wanted = self.settings.close_to_tray || self.started_hidden;
        let _ = if wanted && self.has_tray {
            self.tray.show()
        } else {
            self.tray.hide()
        };
    }

    fn set_autostart(&mut self, on: bool) {
        if let Some(path) = &self.autostart_path {
            let result = match on {
                true => autostart::enable(path, self.settings.start_hidden),
                false => autostart::disable(path),
            };
            if let Err(error) = result {
                self.journal
                    .note(format!("Start at boot not changed: {error}"));
                self.tell(
                    ui::Outcome::Error,
                    "Saving Failed",
                    "Failed to change Start at Boot.",
                );
            }
        }
        self.render_settings();
    }

    fn render_notices(&self) {
        let notices = self.notices();
        let app = self.window.global::<ui::App>();
        app.set_new_notices(notices.iter().filter(|notice| notice.new).count() as i32);
        if !app.get_notices().iter().eq(notices.iter().cloned()) {
            app.set_notices(ModelRc::new(VecModel::from(notices)));
        }
    }

    fn model(&self) -> Option<Model> {
        self.state.device.map(|device| device.model)
    }

    /// The newest firmware, if the headset or the dongle does not have it yet.
    fn new_firmware(&self) -> Option<&str> {
        let model = self.model()?;
        let mut newest = self.newest_firmware.iter();
        let (_, newest) = newest.find(|(for_model, _)| *for_model == model)?;
        [&self.state.headset_fw, &self.state.dongle_fw]
            .into_iter()
            .flatten()
            .any(|installed| online::is_newer(newest, installed))
            .then_some(newest)
    }

    fn notices(&self) -> Vec<ui::Notice> {
        let firmware = self.new_firmware().map(|version| News {
            id: format!("firmware-{version}"),
            text: format!(
                "Firmware {version} is available. Install it with Audeze's own app on Windows or macOS."
            ),
            date: date::pretty(&date::today()).unwrap_or_default(),
            link: String::new(),
            models: None,
        });
        // Until a headset has been seen, only what concerns everyone.
        let news = self.news.iter().filter(|news| match self.model() {
            Some(model) => news.is_for(model),
            None => news.models.is_none(),
        });
        firmware
            .into_iter()
            .chain(news.cloned())
            .filter(|news| !self.settings.hidden_notices.contains(&news.id))
            .map(|news| ui::Notice {
                new: !self.settings.seen_notices.contains(&news.id),
                id: news.id.into(),
                text: news.text.into(),
                date: news.date.into(),
                link: news.link.into(),
            })
            .collect()
    }

    fn save_settings(&mut self) {
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.journal.note(format!("Settings not saved: {error}"));
        }
    }

    fn tell(&self, outcome: ui::Outcome, title: &str, text: &str) {
        let app = self.window.global::<ui::App>();
        app.set_message_outcome(outcome);
        app.set_message_title(title.into());
        app.set_message_text(text.into());
        app.set_dialog(ui::Dialog::Message);
    }

    fn save_eq(&mut self) {
        let Some(slot) = self.custom_slot() else {
            return;
        };
        let Some(gains) = self.shown().gains(FACTORY_PRESETS + slot) else {
            return;
        };
        let name = match self.settings.eq_names[slot as usize].as_str() {
            "" => format!("EQ {}", slot + 1),
            // A slash would point into another folder.
            name => name.replace('/', "-"),
        };
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new()
                .set_title("Save as")
                .add_filter("Maxwell eq files", &["pnreq"])
                .set_file_name(format!("{name}.pnreq"));
            if let Some(path) = dialog.save_file() {
                let result = fs::write(&path, pnreq::encode(&gains));
                let result = result.map(|()| path).map_err(|error| error.to_string());
                let _ = inbox.try_send(Message::EqSaved(result));
            }
        });
    }

    fn load_eq(&mut self) {
        let Some(slot) = self.custom_slot() else {
            return;
        };
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new()
                .set_title("Please choose a file")
                .add_filter("Maxwell eq files", &["pnreq"]);
            if let Some(path) = dialog.pick_file() {
                let gains = match fs::read(&path) {
                    Ok(bytes) => pnreq::decode(&bytes).ok_or("not a Maxwell preset".to_owned()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = inbox.try_send(Message::EqLoaded { slot, gains });
            }
        });
    }

    fn save_logs(&mut self) {
        let text = self.journal.text();
        let inbox = self.inbox.clone();
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new()
                .set_title("Save as")
                .add_filter("Log files", &["log"])
                .set_file_name("audeze-app.log");
            if let Some(path) = dialog.save_file() {
                let result = journal::save(&path, &text);
                let result = result.map(|()| path).map_err(|error| error.to_string());
                let _ = inbox.try_send(Message::LogsSaved(result));
            }
        });
    }
}
