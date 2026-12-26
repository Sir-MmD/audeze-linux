//! Sets the app up from its own file. The download is nothing but the program, so
//! it carries everything that a package would bring along.

use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const PROGRAM: &str = "usr/local/bin/audeze-app";
const FILES: [(&str, &[u8]); 3] = [
    (
        "etc/udev/rules.d/70-audeze-app.rules",
        include_bytes!("../../../packaging/70-audeze-app.rules"),
    ),
    (
        "usr/local/share/applications/audeze-app.desktop",
        include_bytes!("../../../packaging/audeze-app.desktop"),
    ),
    (
        "usr/local/share/icons/hicolor/256x256/apps/audeze-app.png",
        include_bytes!(env!("AUDEZE_ICON")),
    ),
];

const LICENSES: [&str; 6] = [
    include_str!("../../../LICENSE"),
    include_str!("../../../NOTICE"),
    include_str!("../../../assets/free/lucide-LICENSE.txt"),
    include_str!("../../../assets/free/fonts/urbanist-OFL.txt"),
    include_str!("../../../assets/free/fonts/michroma-OFL.txt"),
    include_str!("../../../packaging/third-party-licenses.txt"),
];

/// The licences of the app and of everything in it.
pub fn licenses() -> String {
    LICENSES.join(&format!("\n\n{}\n\n", "=".repeat(80)))
}

/// Whether a package manager looks after this program and the files it needs.
fn is_packaged(program: &Path) -> bool {
    program.starts_with("/usr") && !program.starts_with("/usr/local")
}

/// What to run so that the user may open the headset. `None` if a package has
/// already seen to that.
pub fn command() -> Option<String> {
    let program = env::current_exe().ok()?;
    let quoted = program.to_str()?.replace('\'', r"'\''");
    let plain = |letter: char| letter.is_ascii_alphanumeric() || "/._-+".contains(letter);
    let quoted = match quoted.chars().all(plain) {
        true => quoted,
        false => format!("'{quoted}'"),
    };
    (!is_packaged(&program)).then(|| format!("sudo {quoted} --install"))
}

pub fn install() -> Result<&'static str, String> {
    let program = env::current_exe().map_err(|error| error.to_string())?;
    if is_packaged(&program) {
        return Err("This app was installed as a package, which includes everything.".into());
    }
    install_to(Path::new("/"), &program)?;
    reload_rules();
    Ok("Installed. Unplug the dongle and plug it back in, then start Audeze Linux from the menu.")
}

pub fn uninstall() -> Result<&'static str, String> {
    let found = uninstall_from(Path::new("/"))?;
    reload_rules();
    Ok(match found {
        true => "Removed. Each user's settings are still in ~/.config/audeze-linux.",
        false => "There was nothing to remove.",
    })
}

/// The files work without this from the next start of the computer on.
fn reload_rules() {
    let _ = Command::new("udevadm")
        .args(["control", "--reload"])
        .status();
}

fn install_to(root: &Path, program: &Path) -> Result<(), String> {
    let program = fs::read(program).map_err(failed("read", program))?;
    write(&root.join(PROGRAM), &program, 0o755)?;
    for (path, content) in FILES {
        write(&root.join(path), content, 0o644)?;
    }
    Ok(())
}

fn uninstall_from(root: &Path) -> Result<bool, String> {
    let mut found = false;
    for path in FILES.map(|(path, _)| path).into_iter().chain([PROGRAM]) {
        let path = root.join(path);
        match fs::remove_file(&path) {
            Ok(()) => found = true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed("remove", &path)(error)),
        }
    }
    Ok(found)
}

/// Replaces the file in one step, which also works while the old program is running.
fn write(path: &Path, content: &[u8], mode: u32) -> Result<(), String> {
    let new = PathBuf::from(format!("{}.new", path.display()));
    let written = || {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&new, content)?;
        fs::set_permissions(&new, fs::Permissions::from_mode(mode))?;
        fs::rename(&new, path)
    };
    written().map_err(failed("write", path))
}

fn failed(what: &str, path: &Path) -> impl Fn(io::Error) -> String {
    move |error| match error.kind() {
        io::ErrorKind::PermissionDenied => "Please run this with sudo.".into(),
        _ => format!("Could not {what} {}: {error}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_installed_replaced_and_removed() {
        let root = env::temp_dir().join(format!("audeze-install-{}", std::process::id()));
        let download = root.join("download");
        fs::create_dir_all(&root).unwrap();
        for version in ["old", "new"] {
            fs::write(&download, version).unwrap();
            install_to(&root, &download).unwrap();
            let program = root.join(PROGRAM);
            assert_eq!(fs::read_to_string(&program).unwrap(), version);
            let mode = fs::metadata(&program).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        // Installing from the installed program itself must not empty it.
        install_to(&root, &root.join(PROGRAM)).unwrap();
        assert_eq!(fs::read_to_string(root.join(PROGRAM)).unwrap(), "new");
        for (path, content) in FILES {
            assert_eq!(fs::read(root.join(path)).unwrap(), content);
        }
        assert_eq!(uninstall_from(&root), Ok(true));
        assert!(!root.join(PROGRAM).exists());
        assert_eq!(uninstall_from(&root), Ok(false));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn packages_are_left_alone() {
        assert!(is_packaged(Path::new("/usr/bin/audeze-app")));
        assert!(!is_packaged(Path::new("/usr/local/bin/audeze-app")));
        assert!(!is_packaged(Path::new("/home/user/audeze-linux-x86_64")));
    }
}
