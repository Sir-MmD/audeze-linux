//! Checks every setting on a real headset: notes them all, changes each one a
//! little, reconnects to read them back, then restores and verifies the originals.
//! `cargo run -p maxwell-core --example check -- FOLDER [--simulated [PRODUCT]]`
//!
//! FOLDER gets `before.txt`, which tells how to restore by hand if this is cut short.
//! Pairing and factory reset are left alone.

use maxwell_core::{
    sim::{Registers, SimHeadset},
    *,
};
use std::{
    fs,
    path::PathBuf,
    process::ExitCode,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

struct Session {
    handle: Handle,
    events: Receiver<Event>,
}

impl Session {
    fn open(simulated: Option<&SimHeadset>) -> Self {
        let (tx, events) = channel();
        let report = move |event| {
            let _ = tx.send(event);
        };
        let handle = match simulated.cloned() {
            Some(headset) => Handle::with_opener(move |_| Ok(headset.connect()), report),
            None => Handle::start(report),
        };
        Self { handle, events }
    }

    /// Listens for a while. Returns the last state and any refused commands.
    fn listen(&self, time: Duration) -> (Option<State>, Vec<Command>) {
        let end = Instant::now() + time;
        let (mut last, mut refused) = (None, vec![]);
        while let Ok(event) = self
            .events
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            match event {
                Event::State(state) => last = Some(*state),
                Event::Failed(command) => refused.push(command),
            }
        }
        (last, refused)
    }

    /// Sends one command at a time and leaves the headset time to settle.
    fn send(&self, commands: &[Command]) -> bool {
        // Commands from before the headset has answered are dropped on purpose.
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            match self
                .events
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(Event::State(state)) if state.link == Link::Connected => break,
                Ok(_) => {}
                Err(_) => {
                    println!("  The headset does not answer.");
                    return false;
                }
            }
        }
        let mut fine = true;
        for command in commands {
            self.handle.send(*command);
            let (_, refused) = self.listen(Duration::from_millis(1500));
            fine &= refused.is_empty();
            let answer = if refused.is_empty() {
                "sent"
            } else {
                "REFUSED"
            };
            println!("  {answer}  {command:?}");
        }
        fine
    }
}

/// Reads everything over a new connection, so that nothing remembered counts.
fn read(simulated: Option<&SimHeadset>) -> Option<State> {
    let (state, _) = Session::open(simulated).listen(Duration::from_secs(8));
    state.filter(|state| {
        let anc = state.device.is_some_and(|device| device.model.has_anc());
        state.link == Link::Connected
            && settings(state)
                .iter()
                .all(|(name, value)| value != "None" || (name == "noise cancelling" && !anc))
    })
}

fn settings(state: &State) -> Vec<(String, String)> {
    let mut list = vec![
        ("mix".into(), format!("{:?}", state.mix)),
        ("sidetone".into(), format!("{:?}", state.sidetone)),
        (
            "sidetone level".into(),
            format!("{:?}", state.sidetone_level),
        ),
        ("noise cancelling".into(), format!("{:?}", state.anc)),
        ("microphone filter".into(), format!("{:?}", state.filter)),
        ("equalizer".into(), format!("{:?}", state.eq_index)),
        ("auto shutdown".into(), format!("{:?}", state.auto_off)),
        ("voice prompts".into(), format!("{:?}", state.voice_prompt)),
    ];
    for (slot, bands) in state.eq_custom.iter().enumerate() {
        let value = match bands {
            Some(bands) => format!(
                "{:?}",
                bands.map(|band| (band.frequency, band.q, band.gain))
            ),
            None => "None".into(),
        };
        list.push((format!("custom EQ {}", slot + 1), value));
    }
    list
}

/// One step away from a value, staying inside `0..=max`.
fn nudge(value: u8, max: u8) -> u8 {
    if value < max { value + 1 } else { value - 1 }
}

/// The changes to make, and the ones that undo them.
fn plan(before: &State) -> Option<(Vec<Command>, Vec<Command>)> {
    let (sidetone, level) = (before.sidetone?, before.sidetone_level?);
    let (filter, index) = (before.filter?, before.eq_index?);
    let (mix, auto_off, voice) = (before.mix?, before.auto_off?, before.voice_prompt?);
    let mut change = vec![
        Command::Mix(nudge(mix, 20)),
        Command::SidetoneLevel(nudge(level, before.sidetone_max?)),
        Command::Sidetone(!sidetone),
        Command::Filter(if filter == Filter::Low {
            Filter::Off
        } else {
            Filter::Low
        }),
        Command::EqSelect(if index == 9 { 8 } else { 9 }),
        Command::AutoOff(if auto_off == 3600 { 7200 } else { 3600 }),
        Command::VoicePrompt(nudge(voice, 15)),
    ];
    let mut undo = vec![
        Command::Mix(mix),
        Command::SidetoneLevel(level),
        Command::Sidetone(sidetone),
        Command::Filter(filter),
        Command::AutoOff(auto_off),
        Command::VoicePrompt(voice),
    ];
    if let Some(anc) = before.anc {
        change.push(Command::Anc(if anc == Anc::On {
            Anc::Off
        } else {
            Anc::On
        }));
        undo.push(Command::Anc(anc));
    }
    // Gains are written in whole decibels, so only a whole one can be put back.
    let bands = before.eq_custom[3].as_ref()?;
    if let Some(band) = bands
        .iter()
        .find(|band| band.gain == f32::from(band.gain_db()))
    {
        let old = band.gain_db();
        let new = if old < 12 { old + 1 } else { old - 1 };
        let edit = |gain| Command::EqGain {
            slot: 3,
            band: band.id,
            gain,
        };
        change.push(edit(new));
        undo.push(edit(old));
    }
    undo.push(Command::EqSelect(index));
    Some((change, undo))
}

fn differences(expected: &State, found: &State) -> usize {
    let mut wrong = 0;
    for ((name, want), (_, got)) in settings(expected).into_iter().zip(settings(found)) {
        if want == got {
            println!("  ok     {name}");
        } else {
            wrong += 1;
            println!("  WRONG  {name}\n         expected {want}\n         found    {got}");
        }
    }
    wrong
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let Some(folder) = arguments.next().map(PathBuf::from) else {
        eprintln!("usage: check FOLDER [--simulated [PRODUCT]]");
        return ExitCode::FAILURE;
    };
    let simulated = (arguments.next().as_deref() == Some("--simulated")).then(|| {
        let headset = SimHeadset::default();
        if let Some(product) = arguments.next() {
            let product = u16::from_str_radix(&product, 16).expect("a product ID like 4b18");
            *headset.registers() = Registers::new(product);
        }
        headset
    });
    let simulated = simulated.as_ref();

    println!("Reading the current settings");
    let Some(before) = read(simulated) else {
        eprintln!("The headset does not answer, or not completely. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let Some((change, undo)) = plan(&before) else {
        eprintln!("Some settings are unknown. Nothing was changed.");
        return ExitCode::FAILURE;
    };
    let note = format!("{:#?}\n\nTo restore: {undo:#?}\n", settings(&before));
    if let Err(error) = fs::write(folder.join("before.txt"), note) {
        eprintln!("Cannot write before.txt: {error}. Nothing was changed.");
        return ExitCode::FAILURE;
    }

    println!("Changing each one");
    let mut fine = Session::open(simulated).send(&change);
    let mut expected = before.clone();
    for command in &change {
        command.preview(&mut expected);
    }
    println!("Reading them back over a new connection");
    match read(simulated) {
        Some(after) => fine &= differences(&expected, &after) == 0,
        None => {
            fine = false;
            println!("  WRONG  no complete answer");
        }
    }

    println!("Restoring");
    let mut restored = false;
    for _ in 0..3 {
        Session::open(simulated).send(&undo);
        if let Some(now) = read(simulated)
            && differences(&before, &now) == 0
        {
            restored = true;
            break;
        }
    }
    if !restored {
        println!("NOT RESTORED. The old settings are in before.txt.");
    }
    println!(
        "{}",
        if fine && restored {
            "Everything works."
        } else {
            "There were problems."
        }
    );
    if fine && restored {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
