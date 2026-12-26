//! What the app remembers between runs. The headset stores its own settings.

use serde::{Deserialize, Serialize};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

impl ColorScheme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub color_scheme: ColorScheme,
    pub close_to_tray: bool,
    /// Whether a start at boot leaves the window closed.
    pub start_hidden: bool,
    pub eq_names: [String; 4],
    pub seen_notices: Vec<String>,
    pub hidden_notices: Vec<String>,
}

pub fn path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(env::home_dir()?.join(".config")))?;
    Some(base.join("audeze-linux/settings.json"))
}

impl Settings {
    /// Defaults if there is no file yet; an error if there is one we cannot use.
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // A crash halfway must not cost the user their settings.
        let draft = path.with_extension("json.new");
        fs::write(&draft, serde_json::to_vec_pretty(self)?)?;
        fs::rename(draft, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let folder = env::temp_dir().join(format!("audeze-settings-{}", std::process::id()));
        let path = folder.join("nested/settings.json");
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        let settings = Settings {
            color_scheme: ColorScheme::Light,
            close_to_tray: true,
            start_hidden: true,
            eq_names: ["Bass".into(), String::new(), String::new(), "Voice".into()],
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        fs::write(&path, "{ damaged").unwrap();
        assert!(Settings::load(&path).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
