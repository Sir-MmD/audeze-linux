//! The log behind "Collect Logs": kept in memory until the user saves it.

use crate::date;
use std::{collections::VecDeque, fs, io, path::Path};

const LINES: usize = 2000;

#[derive(Default)]
pub struct Journal(VecDeque<String>);

impl Journal {
    pub fn note(&mut self, text: impl AsRef<str>) {
        if self.0.len() == LINES {
            self.0.pop_front();
        }
        self.0
            .push_back(format!("{} {}\n", date::timestamp(), text.as_ref()));
    }

    pub fn text(&self) -> String {
        self.0.iter().map(String::as_str).collect()
    }
}

pub fn save(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)
}
