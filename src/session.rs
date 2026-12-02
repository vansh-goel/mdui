//! State associated with the pager's current document.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::vault::{Reference, Vault, references};

pub struct Document {
    pub path: Option<PathBuf>,
    pub source: String,
    pub title: String,
    stamp: Option<(SystemTime, u64)>,
}

impl Document {
    pub fn stdin(source: String) -> Self {
        Self {
            path: None,
            title: "<stdin>".into(),
            source,
            stamp: None,
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        let stamp = file_stamp(&path);
        let source = fs::read_to_string(&path)?;
        let title = path.to_string_lossy().into_owned();
        Ok(Self {
            path: Some(path),
            title,
            stamp,
            source,
        })
    }

    pub fn reload(&mut self) -> Result<bool> {
        let Some(path) = &self.path else {
            return Ok(false);
        };
        let stamp = file_stamp(path);
        if stamp.is_some() && stamp != self.stamp {
            let source = fs::read_to_string(path)?;
            self.stamp = stamp;
            if source != self.source {
                self.source = source;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn rendering_source(&self, vault: &Vault) -> String {
        let Some(origin) = self
            .path
            .as_deref()
            .and_then(|path| path.strip_prefix(&vault.root).ok())
        else {
            return self.source.clone();
        };
        vault.expand_embeds(origin, &self.source)
    }

    pub fn links(&self) -> Vec<Reference> {
        references(&self.source)
    }
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

#[derive(Default)]
pub struct Position {
    pub row: usize,
    pub bookmarks: Vec<usize>,
}

impl Position {
    pub fn load(path: Option<&Path>) -> Self {
        let Some(file) = path.and_then(state_file) else {
            return Self::default();
        };
        let Ok(data) = fs::read_to_string(file) else {
            return Self::default();
        };
        let mut rows = data.lines().filter_map(|line| line.parse().ok());
        Self {
            row: rows.next().unwrap_or_default(),
            bookmarks: rows.collect(),
        }
    }

    pub fn save(&self, path: Option<&Path>) -> io::Result<()> {
        let Some(file) = path.and_then(state_file) else {
            return Ok(());
        };
        fs::create_dir_all(file.parent().expect("state file has a parent"))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp = file.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
        let result = (|| {
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            writeln!(output, "{}", self.row)?;
            for row in &self.bookmarks {
                writeln!(output, "{row}")?;
            }
            output.sync_all()?;
            drop(output);
            fs::rename(&temp, file)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

fn state_file(path: &Path) -> Option<PathBuf> {
    let directory = std::env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    let mut hash = 0xcbf29ce484222325u64;
    for byte in path.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
    }
    Some(directory.join("mdui").join(format!("{hash:016x}.position")))
}
