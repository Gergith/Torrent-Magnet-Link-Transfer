//! Finding new .torrent files in a folder on the client, such as Downloads.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What the user chose. Off until they turn it on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Intake {
    pub on: bool,
    pub folder: Option<PathBuf>,
    /// Delete the user's file as soon as it's in the list.
    pub delete_on_add: bool,
    /// Delete the user's file when its entry is removed from the list.
    pub delete_on_remove: bool,
}

impl Intake {
    /// The folder, if it's being watched.
    pub fn watched(&self) -> Option<&Path> {
        self.folder.as_deref().filter(|_| self.on)
    }

    pub fn covers(&self, file: &Path) -> bool {
        let real = |p: &Path| p.canonicalize().ok();
        self.watched().is_some_and(|w| file.parent().and_then(real).is_some_and(|p| Some(p) == real(w)))
    }
}

/// Size and time of change. Together with the name, enough to tell a file from
/// one that was there before, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    len: u64,
    modified: u64,
}

pub type Listing = HashMap<String, Stamp>;

/// The .torrent files that have been dealt with. Kept on disk, so files that
/// arrive while the app isn't running are still noticed.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Seen {
    folder: PathBuf,
    files: Listing,
}

pub const CANT_LOOK: &str = "Can't look in";

pub fn list(folder: &Path) -> Result<Listing> {
    let failed = || format!("{CANT_LOOK} {}", folder.display());
    let mut found = Listing::new();
    let entries = std::fs::read_dir(folder).with_context(failed)?;
    for entry in entries {
        let entry = entry.with_context(failed)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !name.to_ascii_lowercase().ends_with(".torrent") || name.starts_with('.') {
            continue;
        }
        // A file can vanish between listing and looking.
        if let Some(stamp) = stamp(&entry.path()) {
            found.insert(name, stamp);
        }
    }
    Ok(found)
}

fn stamp(file: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    Some(Stamp { len: meta.len(), modified })
}

impl Seen {
    /// Leaves everything that is there now alone.
    pub fn start(folder: &Path) -> Result<Seen> {
        Ok(Seen::from_listing(folder, list(folder)?))
    }

    pub fn from_listing(folder: &Path, files: Listing) -> Seen {
        Seen { folder: folder.into(), files }
    }

    pub fn is_for(&self, folder: &Path) -> bool {
        self.folder == folder
    }

    /// Notes a file that was dealt with. True if that's news.
    pub fn add(&mut self, name: &str, stamp: Stamp) -> bool {
        self.files.insert(name.into(), stamp) != Some(stamp)
    }

    pub fn add_file(&mut self, file: &Path) {
        if let (Some(name), Some(stamp)) = (file.file_name().and_then(|n| n.to_str()), stamp(file)) {
            self.add(name, stamp);
        }
    }

    /// Files that are new and have stopped changing since `before`, the
    /// listing from the last look. Also says whether there is anything to save.
    pub fn new_files(&mut self, before: &Listing, now: &Listing) -> (Vec<(String, Stamp)>, bool) {
        let mut ready = vec![];
        let mut changed = false;
        for (name, stamp) in now {
            if self.files.get(name) == Some(stamp) {
                continue;
            }
            // Renaming a file keeps its size and time, and isn't a new download.
            let renamed = self.files.iter().any(|(old, s)| s == stamp && !now.contains_key(old));
            if renamed {
                changed |= self.add(name, *stamp);
            } else if before.get(name) == Some(stamp) {
                ready.push((name.clone(), *stamp));
            }
        }
        let count = self.files.len();
        self.files.retain(|name, _| now.contains_key(name));
        ready.sort_by(|a, b| (a.1.modified, &a.0).cmp(&(b.1.modified, &b.0)));
        (ready, changed || count != self.files.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(files: &[(&str, u64, u64)]) -> Listing {
        files.iter().map(|(n, len, modified)| (n.to_string(), Stamp { len: *len, modified: *modified })).collect()
    }

    fn names(ready: (Vec<(String, Stamp)>, bool)) -> Vec<String> {
        ready.0.into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn only_new_files_that_are_complete() {
        let mut seen = Seen { folder: "/d".into(), files: listing(&[("old", 1, 1)]) };
        let a = listing(&[("old", 1, 1), ("new", 5, 9)]);
        assert!(names(seen.new_files(&Listing::new(), &a)).is_empty(), "may still be downloading");
        let b = listing(&[("old", 1, 1), ("new", 8, 10)]);
        assert!(names(seen.new_files(&a, &b)).is_empty(), "still growing");
        assert_eq!(names(seen.new_files(&b, &b)), ["new"]);
        seen.add("new", b["new"]);
        assert!(names(seen.new_files(&b, &b)).is_empty(), "once");

        let renamed = listing(&[("old", 1, 1), ("better name", 8, 10)]);
        assert!(names(seen.new_files(&renamed, &renamed)).is_empty());
        assert!(names(seen.new_files(&renamed, &renamed)).is_empty());

        // Downloaded again under the same name, after the first was deleted.
        let gone = listing(&[]);
        seen.new_files(&gone, &gone);
        let again = listing(&[("old", 1, 50)]);
        assert_eq!(names(seen.new_files(&again, &again)), ["old"]);
    }
}
