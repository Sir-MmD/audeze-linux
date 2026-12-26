//! The thread that owns the dongle: it keeps `State` current and carries out
//! commands, one request at a time, because replies carry no request number.

use crate::{
    hid::{Dongle, OpenError, Transport},
    model::*,
    proto::{self, Query, Route, Stream, Update},
};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

const FIRST_READ: Duration = Duration::from_millis(25);
const NEXT_READ: Duration = Duration::from_millis(15);
const REPLY_TIMEOUT: Duration = Duration::from_millis(500);
const RETRY_DONGLE: Duration = Duration::from_secs(1);
const RETRY_HEADSET: Duration = Duration::from_millis(1500);
/// Unanswered polls in a row before the headset counts as gone.
const MISSES_ALLOWED: u32 = 4;

#[derive(Clone, Debug)]
pub enum Event {
    State(Box<State>),
    /// The headset refused the command or never confirmed it.
    Failed(Command),
}

#[derive(Default)]
struct Inbox {
    commands: VecDeque<Command>,
    relaxed: bool,
    stop: bool,
    /// Set whenever something above changes, to end the worker's sleep.
    woken: bool,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    wake: Condvar,
}

impl Shared {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn change(&self, change: impl FnOnce(&mut Inbox)) {
        let mut inbox = self.inbox();
        change(&mut inbox);
        inbox.woken = true;
        self.wake.notify_one();
    }

    /// Sleeps until `duration` has passed or the inbox changes.
    fn sleep(&self, duration: Duration) {
        let guard = self.inbox();
        let (mut guard, _) = self
            .wake
            .wait_timeout_while(guard, duration, |inbox| !inbox.woken)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.woken = false;
    }
}

/// Controls the device thread, which stops when the handle is dropped.
pub struct Handle {
    shared: Arc<Shared>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Handle {
    /// Drives the real dongle.
    pub fn start(on_event: impl FnMut(Event) + Send + 'static) -> Self {
        Self::with_opener(Dongle::open, on_event)
    }

    pub fn with_opener<T: Transport + 'static>(
        mut open: impl FnMut() -> Result<T, OpenError> + Send + 'static,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("headset".into())
            .spawn(move || {
                let mut shown = None;
                while !worker.inbox().stop {
                    let link = match open() {
                        Ok(device) => {
                            let mut session = Session::new(device, &worker, &mut on_event);
                            session.shown = shown.take();
                            let _ = session.run();
                            shown = session.shown.take();
                            // The dongle re-appears within a second or two when a
                            // headset connects, so look again before saying so.
                            worker.sleep(Duration::from_millis(300));
                            continue;
                        }
                        Err(OpenError::NotFound) => Link::NoDongle,
                        Err(OpenError::Denied) => Link::NoPermission,
                        Err(OpenError::Busy) => Link::Busy,
                    };
                    worker.inbox().commands.clear();
                    let state = State {
                        link,
                        ..State::default()
                    };
                    if shown.as_ref() != Some(&state) {
                        shown = Some(state.clone());
                        on_event(Event::State(Box::new(state)));
                    }
                    worker.sleep(RETRY_DONGLE);
                }
            })
            .expect("the system can start a thread");
        Self {
            shared,
            thread: Some(thread),
        }
    }

    pub fn send(&self, command: Command) {
        self.shared.change(|inbox| {
            inbox.commands.retain(|queued| !command.replaces(queued));
            inbox.commands.push_back(command);
        });
    }

    /// Polls less often while nobody is looking at the window.
    pub fn set_relaxed(&self, relaxed: bool) {
        self.shared.change(|inbox| inbox.relaxed = relaxed);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.change(|inbox| inbox.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Poll {
    query: Query,
    every: Duration,
    relaxed: Duration,
    due: Instant,
}

struct Session<'a, T, F> {
    device: T,
    shared: &'a Shared,
    on_event: F,
    stream: Stream,
    state: State,
    shown: Option<State>,
    polls: Vec<Poll>,
    /// Fields that are not polled, to be read once after a write.
    checks: Vec<(Query, Instant)>,
    /// Fields written a moment ago: a reply may still carry the old value.
    held: Vec<(Query, Instant)>,
    misses: u32,
}

impl<'a, T: Transport, F: FnMut(Event)> Session<'a, T, F> {
    fn new(device: T, shared: &'a Shared, on_event: F) -> Self {
        let now = Instant::now();
        let poll = |query, every, relaxed| Poll {
            query,
            every: Duration::from_millis(every),
            relaxed: Duration::from_millis(relaxed),
            due: now,
        };
        Self {
            device,
            shared,
            on_event,
            stream: Stream::default(),
            state: State {
                link: Link::NoHeadset,
                ..State::default()
            },
            shown: None,
            polls: vec![
                poll(Query::Mix, 80, 2000),
                poll(Query::MicMute, 500, 5000),
                poll(Query::Anc, 700, 5000),
                poll(Query::Filter, 1000, 5000),
                poll(Query::Sidetone, 1000, 5000),
                poll(Query::SidetoneLevel, 1000, 5000),
                poll(Query::EqIndex, 1000, 5000),
                poll(Query::Battery, 30_000, 60_000),
            ],
            checks: vec![],
            held: vec![],
            misses: 0,
        }
    }

    /// Returns when asked to stop, or with the error that ended the connection.
    fn run(&mut self) -> io::Result<()> {
        self.drain()?;
        let mut silent = 0;
        while !self.stopping() {
            if self.state.link != Link::Connected {
                self.without_headset()?;
                if self.state.dongle_fw.is_none() && !self.ask(Query::DongleFirmware)? {
                    silent += 1;
                }
                if self.ask(Query::HeadsetFirmware)? {
                    self.load()?;
                    continue;
                }
                let stuck = self.state.dongle_fw.is_none() && silent >= 3;
                self.state =
                    self.state
                        .without_headset(if stuck { Link::Stuck } else { Link::NoHeadset });
                self.publish();
                self.shared.sleep(RETRY_HEADSET);
                continue;
            }
            let command = self.shared.inbox().commands.pop_front();
            if let Some(command) = command {
                self.execute(command)?;
                self.publish();
                continue;
            }
            self.poll()?;
        }
        Ok(())
    }

    fn stopping(&self) -> bool {
        self.shared.inbox().stop
    }

    /// Only pairing makes sense without a headset; anything else is dropped.
    fn without_headset(&mut self) -> io::Result<()> {
        let commands = std::mem::take(&mut self.shared.inbox().commands);
        if commands.contains(&Command::PairDongle) {
            self.execute(Command::PairDongle)?;
        }
        Ok(())
    }

    /// Throws away replies to whoever used the dongle before us.
    fn drain(&mut self) -> io::Result<()> {
        let mut empty = 0;
        for _ in 0..250 {
            if self.device.read()?[1] == 0 {
                empty += 1;
                if empty == 5 {
                    break;
                }
            } else {
                empty = 0;
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.stream.clear();
        Ok(())
    }

    /// Reads everything that is shown but not polled, then what is polled.
    fn load(&mut self) -> io::Result<()> {
        self.state.link = Link::Connected;
        self.misses = 0;
        let fixed = [
            Query::SidetoneMax,
            Query::AutoOff,
            Query::VoicePrompt,
            Query::EqBands(0),
            Query::EqBands(1),
            Query::EqBands(2),
            Query::EqBands(3),
        ];
        let polled: Vec<Query> = self.polls.iter().map(|poll| poll.query).collect();
        for query in polled.into_iter().chain(fixed) {
            if self.stopping() {
                return Ok(());
            }
            if !self.ask(query)? {
                self.ask(query)?;
            }
            self.publish();
        }
        Ok(())
    }

    /// Asks for whatever is due, or sleeps until something is.
    fn poll(&mut self) -> io::Result<()> {
        let now = Instant::now();
        let query = if let Some(at) = self.checks.iter().position(|(_, due)| *due <= now) {
            self.checks.swap_remove(at).0
        } else if let Some(poll) = self
            .polls
            .iter_mut()
            .filter(|poll| poll.due <= now)
            .min_by_key(|poll| poll.due)
        {
            let relaxed = self.shared.inbox().relaxed;
            poll.due = now + if relaxed { poll.relaxed } else { poll.every };
            poll.query
        } else {
            let polls = self.polls.iter().map(|poll| poll.due);
            let next = polls.chain(self.checks.iter().map(|(_, due)| *due)).min();
            self.shared
                .sleep(next.map_or(RETRY_DONGLE, |due| due.saturating_duration_since(now)));
            return Ok(());
        };
        if self.ask(query)? {
            self.misses = 0;
        } else {
            self.misses += 1;
            if self.misses >= MISSES_ALLOWED {
                self.state = self.state.without_headset(Link::NoHeadset);
            }
        }
        self.publish();
        Ok(())
    }

    /// Sends a query and waits for its answer. False if none came in time.
    fn ask(&mut self, query: Query) -> io::Result<bool> {
        let packet = query.packet();
        self.device.write(&proto::report(query.route(), &packet))?;
        let (_, update) = self.receive(|_, update| {
            update
                .is_some_and(|update| query.answered_by(update))
                .then_some(())
        })?;
        let answered = update.is_some();
        if let Some(update) = update {
            self.apply(query, update);
        }
        Ok(answered)
    }

    /// Reads until `wanted` accepts a frame, and returns its verdict together with
    /// what the frame says. Both are `None` if no such frame came in time.
    /// Self-describing updates that arrive in between are applied on the way.
    fn receive<R>(
        &mut self,
        mut wanted: impl FnMut(&[u8], Option<&Update>) -> Option<R>,
    ) -> io::Result<(Option<R>, Option<Update>)> {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        thread::sleep(FIRST_READ);
        loop {
            let report = self.device.read()?;
            self.stream.push(&report);
            while let Some(frame) = self.stream.next_frame() {
                let update = proto::decode(&frame);
                if let Some(result) = wanted(&frame, update.as_ref()) {
                    return Ok((Some(result), update));
                }
                if let Some(update) = update {
                    self.apply_unasked(update);
                }
            }
            if Instant::now() >= deadline {
                return Ok((None, None));
            }
            thread::sleep(NEXT_READ);
        }
    }

    fn apply_unasked(&mut self, update: Update) {
        let query = match update {
            Update::Mix(_) => Query::Mix,
            Update::Sidetone(_) => Query::Sidetone,
            Update::SidetoneLevel(_) => Query::SidetoneLevel,
            Update::Anc(_) => Query::Anc,
            Update::Filter(_) => Query::Filter,
            Update::MicMute(_) => Query::MicMute,
            Update::Battery(_) => Query::Battery,
            Update::EqIndex(_) => Query::EqIndex,
            // Bands do not name their slot, firmware does not name its device.
            _ => return,
        };
        self.apply(query, update);
    }

    fn apply(&mut self, query: Query, update: Update) {
        let now = Instant::now();
        self.held.retain(|(_, until)| *until > now);
        if self.held.iter().any(|(held, _)| *held == query) {
            return;
        }
        let state = &mut self.state;
        match update {
            Update::Mix(value) => state.mix = Some(value),
            Update::Sidetone(on) => state.sidetone = Some(on),
            Update::SidetoneLevel(level) => state.sidetone_level = Some(level),
            Update::SidetoneMax(max) => state.sidetone_max = Some(max),
            Update::Anc(mode) => state.anc = Some(mode),
            Update::Filter(level) => state.filter = Some(level),
            Update::MicMute(muted) => state.mic_muted = Some(muted),
            Update::Battery(percent) => state.battery = Some(percent),
            Update::EqIndex(index) => state.eq_index = Some(index),
            Update::EqBands(bands) => {
                if let Query::EqBands(slot) = query {
                    state.eq_custom[slot as usize] = Some(bands);
                }
            }
            Update::AutoOff(seconds) => state.auto_off = Some(seconds),
            Update::VoicePrompt(level) => state.voice_prompt = Some(level),
            Update::Firmware(version) => match query.route() {
                Route::Dongle => state.dongle_fw = Some(version),
                Route::Headset => state.headset_fw = Some(version),
            },
        }
    }

    fn execute(&mut self, command: Command) -> io::Result<()> {
        // Switching sidetone to the state it is already in makes it click.
        if matches!(command, Command::Sidetone(on) if self.state.sidetone == Some(on)) {
            return Ok(());
        }
        if let Command::EqGain { slot, .. } = command
            && self.state.eq_custom.get(slot as usize) == Some(&None)
        {
            self.ask(Query::EqBands(slot))?;
        }
        let Some((route, packet)) = proto::encode(&command, &self.state) else {
            (self.on_event)(Event::Failed(command));
            return Ok(());
        };
        let mut accepted = None;
        for _ in 0..2 {
            self.device.write(&proto::report(route, &packet))?;
            accepted = self
                .receive(|frame, _| proto::acknowledges(frame, &packet))?
                .0;
            // Repeating these could do the work twice.
            if accepted.is_some() || matches!(command, Command::PairDongle | Command::FactoryReset)
            {
                break;
            }
        }
        if accepted != Some(true) {
            (self.on_event)(Event::Failed(command));
            return Ok(());
        }
        command.preview(&mut self.state);
        if command == Command::FactoryReset {
            return self.load();
        }
        if let Some((query, settle)) = readback(&command) {
            let until = Instant::now() + settle;
            self.held.retain(|(held, _)| *held != query);
            self.held.push((query, until));
            match self.polls.iter_mut().find(|poll| poll.query == query) {
                Some(poll) => poll.due = until,
                None => {
                    self.checks.retain(|(check, _)| *check != query);
                    self.checks.push((query, until));
                }
            }
        }
        Ok(())
    }

    /// Reports the state, with commands that are still queued already applied so
    /// that a slider being dragged does not jump back.
    fn publish(&mut self) {
        let mut state = self.state.clone();
        for command in &self.shared.inbox().commands {
            command.preview(&mut state);
        }
        if self.shown.as_ref() != Some(&state) {
            self.shown = Some(state.clone());
            (self.on_event)(Event::State(Box::new(state)));
        }
    }
}

/// Which query confirms a command, and how long the old value may linger.
fn readback(command: &Command) -> Option<(Query, Duration)> {
    let (query, millis) = match command {
        Command::Mix(_) => (Query::Mix, 300),
        Command::Sidetone(_) => (Query::Sidetone, 2000),
        Command::SidetoneLevel(_) => (Query::SidetoneLevel, 400),
        Command::Anc(_) => (Query::Anc, 900),
        Command::Filter(_) => (Query::Filter, 400),
        Command::EqSelect(_) => (Query::EqIndex, 500),
        Command::EqGain { slot, .. } => (Query::EqBands(*slot), 700),
        Command::AutoOff(_) => (Query::AutoOff, 500),
        Command::VoicePrompt(_) => (Query::VoicePrompt, 400),
        Command::PairDongle | Command::FactoryReset => return None,
    };
    Some((query, Duration::from_millis(millis)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimHeadset;
    use std::sync::mpsc::{Receiver, channel};

    struct Rig {
        headset: SimHeadset,
        handle: Handle,
        events: Receiver<Event>,
        state: State,
        failed: Vec<Command>,
    }

    fn rig(setup: impl FnOnce(&SimHeadset)) -> Rig {
        let headset = SimHeadset::default();
        setup(&headset);
        let (tx, events) = channel();
        let port = headset.clone();
        let handle = Handle::with_opener(
            move || {
                if port.registers().plugged_in {
                    Ok(port.connect())
                } else {
                    Err(OpenError::NotFound)
                }
            },
            move |event| {
                let _ = tx.send(event);
            },
        );
        Rig {
            headset,
            handle,
            events,
            state: State::default(),
            failed: vec![],
        }
    }

    impl Rig {
        fn until(&mut self, what: &str, done: impl Fn(&State) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(12);
            while !done(&self.state) {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.events.recv_timeout(left) {
                    Ok(Event::State(state)) => self.state = *state,
                    Ok(Event::Failed(command)) => self.failed.push(command),
                    Err(_) => panic!("never saw: {what}\n{:#?}", self.state),
                }
            }
        }

        fn loaded(&mut self) {
            self.until("everything loaded", |state| {
                state.eq_custom.iter().all(Option::is_some)
            });
        }
    }

    #[test]
    fn everything_the_headset_knows_is_loaded() {
        let mut rig = rig(|_| {});
        rig.loaded();
        let state = &rig.state;
        assert_eq!(state.link, Link::Connected);
        assert_eq!(
            (state.battery, state.mix, state.mic_muted),
            (Some(80), Some(10), Some(false))
        );
        assert_eq!(
            (state.sidetone, state.sidetone_level, state.sidetone_max),
            (Some(true), Some(9), Some(31))
        );
        assert_eq!(
            (state.anc, state.filter),
            (Some(Anc::On), Some(Filter::Low))
        );
        assert_eq!((state.auto_off, state.voice_prompt), (Some(3600), Some(7)));
        assert_eq!(state.dongle_fw.as_deref(), Some("1.0.5.7"));
        assert_eq!(state.headset_fw.as_deref(), Some("1.0.5.7"));
        assert_eq!(state.gains(6), Some([4, 3, 1, 0, -1, 0, 1, 2, 3, 2]));
        assert!(
            rig.headset.registers().writes.is_empty(),
            "loading must not change anything"
        );
    }

    #[test]
    fn commands_reach_the_headset_and_are_reported_back() {
        let mut rig = rig(|_| {});
        rig.loaded();
        for command in [
            Command::Mix(17),
            Command::Sidetone(false),
            Command::SidetoneLevel(20),
            Command::Anc(Anc::Transparency),
            Command::Filter(Filter::High),
            Command::EqSelect(7),
            Command::EqGain {
                slot: 1,
                band: 9,
                gain: -12,
            },
            Command::AutoOff(0),
            Command::VoicePrompt(3),
        ] {
            rig.handle.send(command);
        }
        rig.until("all changes", |state| state.voice_prompt == Some(3));
        thread::sleep(Duration::from_millis(1500));
        let regs = rig.headset.registers().clone();
        assert_eq!(
            (regs.mix, regs.sidetone, regs.sidetone_level),
            (17, false, 20)
        );
        assert_eq!((regs.anc, regs.filter, regs.eq_index), (1, 2, 7));
        assert_eq!((regs.auto_off, regs.voice_prompt), (0, 3));
        let edited = regs.bands[1][9];
        assert_eq!(
            (edited.gain, edited.frequency, edited.q),
            (-12.0, 16000.0, 1.41)
        );
        while let Ok(Event::State(state)) = rig.events.try_recv() {
            rig.state = *state;
        }
        assert_eq!((rig.state.mix, rig.state.eq_index), (Some(17), Some(7)));
        assert_eq!(rig.state.gains(7).unwrap()[9], -12);
        assert!(rig.failed.is_empty());
    }

    #[test]
    fn a_fast_drag_sends_the_last_value_and_never_jumps_back() {
        let mut rig = rig(|_| {});
        rig.loaded();
        for value in 0..=20 {
            rig.handle.send(Command::Mix(value));
            thread::sleep(Duration::from_millis(4));
        }
        let mut seen = vec![];
        let deadline = Instant::now() + Duration::from_millis(900);
        while let Ok(event) = rig
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if let Event::State(state) = event {
                seen.extend(state.mix);
            }
        }
        assert_eq!(seen.last(), Some(&20));
        let moved = seen.iter().skip_while(|value| **value == 10);
        assert!(moved.is_sorted(), "went backwards: {seen:?}");
        assert!(
            rig.headset.registers().writes.len() < 21,
            "a drag must not queue every step"
        );
    }

    #[test]
    fn the_wheel_on_the_headset_is_followed() {
        let mut rig = rig(|_| {});
        rig.loaded();
        rig.headset.registers().mix = 4;
        rig.headset.registers().mic_muted = true;
        rig.until("outside changes", |state| {
            state.mix == Some(4) && state.mic_muted == Some(true)
        });
    }

    #[test]
    fn a_missing_headset_or_dongle_is_reported_and_recovers() {
        let mut rig = rig(|headset| headset.registers().headset_on = false);
        rig.until("dongle only", |state| {
            state.link == Link::NoHeadset && state.dongle_fw.is_some()
        });
        rig.handle.send(Command::Mix(3));
        rig.handle.send(Command::PairDongle);
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(rig.headset.registers().pairing_requests, 1);
        rig.headset.registers().headset_on = true;
        rig.loaded();
        assert!(
            rig.headset.registers().writes.is_empty(),
            "a command for an absent headset must not arrive later"
        );
        rig.headset.registers().plugged_in = false;
        rig.until("unplugged", |state| *state == State::default());
        rig.headset.registers().plugged_in = true;
        rig.loaded();
        rig.headset.registers().headset_on = false;
        rig.until("headset off", |state| state.link == Link::NoHeadset);
        assert_eq!(rig.state.battery, None);
    }

    #[test]
    fn a_dongle_that_never_answers_is_called_stuck() {
        let mut rig = rig(|headset| headset.registers().mute_replies = true);
        rig.until("stuck", |state| state.link == Link::Stuck);
    }

    #[test]
    fn a_refused_command_is_reported() {
        let mut rig = rig(|_| {});
        rig.loaded();
        rig.handle.send(Command::SidetoneLevel(200));
        rig.handle.send(Command::Mix(11));
        while rig.failed.is_empty() {
            match rig.events.recv_timeout(Duration::from_secs(3)).unwrap() {
                Event::Failed(command) => rig.failed.push(command),
                Event::State(state) => rig.state = *state,
            }
        }
        assert_eq!(rig.failed, [Command::SidetoneLevel(200)]);
        rig.until("the real level is shown again", |state| {
            state.sidetone_level == Some(9) && state.mix == Some(11)
        });
    }
}
