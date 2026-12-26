use audeze_app::{Options, install, instance, run};
use std::{
    io::{self, Write},
    process::ExitCode,
};

const HELP: &str = "\
Settings app for Audeze Maxwell headsets

Usage: audeze-app [OPTION]...

  --demo      Show a simulated headset; nothing is sent to a real one or saved
  --hidden    Start in the system tray without opening the window
  --install   Install the app for everyone on this computer; needs sudo
  --uninstall Remove what --install installed; needs sudo
  --licenses  Print the licences of the app and of everything in it
  --version   Print the version
  --help      Print this text";

fn main() -> ExitCode {
    let mut options = Options::default();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--demo" => options.demo = true,
            "--hidden" => options.hidden = true,
            "--install" => return report(install::install()),
            "--uninstall" => return report(install::uninstall()),
            "--licenses" => {
                // Quitting a pager early is not an error.
                let _ = io::stdout().write_all(install::licenses().as_bytes());
                return ExitCode::SUCCESS;
            }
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

fn report(result: Result<&str, String>) -> ExitCode {
    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
