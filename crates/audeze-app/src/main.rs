use audeze_app::{Options, instance, run};
use std::process::ExitCode;

const HELP: &str = "\
Settings app for the Audeze Maxwell 2 ANC headset

Usage: audeze-app [--demo] [--hidden]

  --demo      Show a simulated headset; nothing is sent to a real one or saved
  --hidden    Start in the system tray without opening the window
  --version   Print the version
  --help      Print this text";

fn main() -> ExitCode {
    let mut options = Options::default();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--demo" => options.demo = true,
            "--hidden" => options.hidden = true,
            "--version" => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("Unknown option {other}\n\n{HELP}");
                return ExitCode::FAILURE;
            }
        }
    }
    if !options.demo {
        match instance::claim(!options.hidden) {
            instance::Claim::Only(listener) => options.listener = listener,
            instance::Claim::Running => return ExitCode::SUCCESS,
        }
    }
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("audeze-app: {error}");
            ExitCode::FAILURE
        }
    }
}
