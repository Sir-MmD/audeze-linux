//! Keeps a second start from opening a second window: it asks the running app
//! to come forward instead.

use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
};

pub enum Claim {
    /// This is the only instance. The listener is missing if there is nowhere
    /// to put a socket; the app then works without this feature.
    Only(Option<UnixListener>),
    Running,
}

/// Takes the place of the only instance. If there is one already, it is asked to
/// come forward when `show` is set.
pub fn claim(show: bool) -> Claim {
    let Some(path) = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return Claim::Only(None);
    };
    let path = path.join("audeze-app.sock");
    if let Ok(mut stream) = UnixStream::connect(&path)
        && (!show || stream.write_all(b"show").is_ok())
    {
        return Claim::Running;
    }
    // Nobody answered, so a socket that is still there is left over from a crash.
    let _ = fs::remove_file(&path);
    Claim::Only(UnixListener::bind(&path).ok())
}

/// Calls `show` whenever another start asks for the window.
pub fn listen(listener: UnixListener, show: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut word = [0; 4];
            if stream.read_exact(&mut word).is_ok() && word == *b"show" {
                show();
            }
        }
    });
}
