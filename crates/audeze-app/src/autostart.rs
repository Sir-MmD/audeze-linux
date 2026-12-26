//! Starts the app when the user logs in, through the desktop's autostart folder.
//! The file in that folder is the only record of it: the desktop's own settings
//! can remove or disable the file too.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub fn path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(env::home_dir()?.join(".config")))?;
    Some(base.join("autostart/audeze-app.desktop"))
}

pub fn is_on(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|entry| {
        !entry.lines().any(|line| {
            let line = line.replace(' ', "");
            line == "Hidden=true" || line == "X-GNOME-Autostart-enabled=false"
        })
    })
}

pub fn enable(path: &Path, hidden: bool) -> io::Result<()> {
    let program = env::current_exe()?;
    let program = program.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    // What Linux adds when the package was updated while the app was running.
    let program = program.strip_suffix(" (deleted)").unwrap_or(program);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, entry(program, hidden))
}

pub fn disable(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// With `TryExec` the entry does nothing once the app has been uninstalled.
fn entry(program: &str, hidden: bool) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Audeze Linux\nIcon=audeze-app\n\
         TryExec={}\nExec={}{}\nTerminal=false\n",
        program.replace('\\', r"\\"),
        quoted(program),
        if hidden { " --hidden" } else { "" },
    )
}

/// Quotes one argument of `Exec`. The specification escapes twice: once as an
/// argument in quotes, once as a string in the file.
fn quoted(argument: &str) -> String {
    let mut out = String::from('"');
    for letter in argument.chars() {
        match letter {
            '"' | '`' | '$' => out.extend([r"\\", &letter.to_string()]),
            '\\' => out.push_str(r"\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(letter),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_can_be_switched_on_and_off() {
        let folder = env::temp_dir().join(format!("audeze-autostart-{}", std::process::id()));
        let path = folder.join("autostart/audeze-app.desktop");
        assert!(!is_on(&path));
        disable(&path).unwrap();
        enable(&path, true).unwrap();
        assert!(is_on(&path));
        assert!(fs::read_to_string(&path).unwrap().contains("\" --hidden\n"));
        enable(&path, false).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("--hidden"));
        // How desktops switch an entry off without removing it.
        for line in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
            enable(&path, true).unwrap();
            let entry = fs::read_to_string(&path).unwrap();
            fs::write(&path, format!("{entry}{line}\n")).unwrap();
            assert!(!is_on(&path));
        }
        disable(&path).unwrap();
        assert!(!is_on(&path));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn odd_paths_are_quoted() {
        assert_eq!(quoted("/usr/bin/audeze-app"), r#""/usr/bin/audeze-app""#);
        assert_eq!(quoted(r#"/a b/$1%"\"#), r#""/a b/\\$1%%\\"\\\\""#);
    }
}
