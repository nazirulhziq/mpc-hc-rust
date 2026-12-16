//! Favourites store: a plain-text list that survives restarts, one
//! `path|name` line per entry under the per-user config directory
//! (`%APPDATA%\mpc-app\favourites.txt` on Windows,
//! `~/.config/mpc-app/favourites.txt` elsewhere).

use std::path::{Path, PathBuf};

pub(crate) const FILE_NAME: &str = "favourites.txt";
const DIR_NAME: &str = "mpc-app";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Favourite {
    pub path: PathBuf,
    pub name: String,
}

impl Favourite {
    /// Build a favourite from a file path; the name is the file name unless
    /// one is given explicitly.
    pub(crate) fn from_path(path: &Path, name: Option<&str>) -> Self {
        let fallback = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let name = name
            .map(sanitize)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| sanitize(&fallback));
        Self {
            path: path.to_path_buf(),
            name,
        }
    }
}

/// Strip characters that would break the `path|name` line format.
fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == '|' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Parse the store file: `path|name` per line; blank lines and lines without
/// a path are skipped. A line without `|` is taken as a bare path.
pub(crate) fn parse(text: &str) -> Vec<Favourite> {
    let mut out: Vec<Favourite> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (path, name) = match line.rsplit_once('|') {
            Some((path, name)) => (path, Some(name)),
            None => (line, None),
        };
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        let fav = Favourite::from_path(Path::new(path), name);
        if !out.iter().any(|existing| existing.path == fav.path) {
            out.push(fav);
        }
    }
    out
}

/// Serialise favourites as `path|name` lines (with a trailing newline).
pub(crate) fn format(items: &[Favourite]) -> String {
    let mut out = String::new();
    for fav in items {
        let name = sanitize(&fav.name);
        out.push_str(&fav.path.to_string_lossy());
        out.push('|');
        out.push_str(&name);
        out.push('\n');
    }
    out
}

/// Default store location for the current user, or `None` when the platform
/// gives no config directory.
pub(crate) fn default_store_path() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join(DIR_NAME).join(FILE_NAME));
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(config).join(DIR_NAME).join(FILE_NAME));
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join(DIR_NAME)
            .join(FILE_NAME)
    })
}

/// In-memory favourites list backed by a file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Favourites {
    items: Vec<Favourite>,
    file: Option<PathBuf>,
}

impl Favourites {
    pub(crate) fn load(file: PathBuf) -> Self {
        let items = std::fs::read_to_string(&file)
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self {
            items,
            file: Some(file),
        }
    }

    /// Load from the platform default store; falls back to memory-only when
    /// no config directory exists.
    pub(crate) fn load_default() -> Self {
        match default_store_path() {
            Some(file) => Self::load(file),
            None => Self::default(),
        }
    }

    pub(crate) fn items(&self) -> &[Favourite] {
        &self.items
    }

    /// Add `path` unless already saved. Returns true when the list changed.
    pub(crate) fn add(&mut self, path: &Path) -> bool {
        if self.items.iter().any(|fav| fav.path == path) {
            return false;
        }
        self.items.push(Favourite::from_path(path, None));
        true
    }

    /// Remove every favourite. Returns true when the list changed.
    pub(crate) fn clear(&mut self) -> bool {
        let had = !self.items.is_empty();
        self.items.clear();
        had
    }

    /// Persist the list, creating the parent directory when needed. A
    /// memory-only store succeeds without touching the filesystem.
    pub(crate) fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, format(&self.items))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_round_trips_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mpc-app").join(FILE_NAME);
        let mut favs = Favourites::load(file.clone());
        assert!(favs.items().is_empty());

        let a = dir.path().join("Movies").join("a clip.mp4");
        let b = dir.path().join("b.mkv");
        assert!(favs.add(&a));
        assert!(favs.add(&b));
        assert!(!favs.add(&a), "duplicate paths are rejected");
        favs.save().unwrap();

        let reloaded = Favourites::load(file.clone());
        assert_eq!(reloaded.items(), favs.items());
        assert_eq!(reloaded.items()[0].name, "a clip.mp4");
        assert_eq!(reloaded.items()[0].path, a);
        assert_eq!(reloaded.items()[1].name, "b.mkv");

        let mut cleared = Favourites::load(file.clone());
        assert!(cleared.clear());
        assert!(!cleared.clear());
        cleared.save().unwrap();
        assert!(Favourites::load(file).items().is_empty());
    }

    #[test]
    fn parse_handles_bare_paths_blanks_duplicates_and_pipes() {
        let text =
            "\n/srv/movie.mkv|My Movie\n/srv/movie.mkv|Duplicate\n\n/srv/bare.mp4\n|nameless\n";
        let items = parse(text);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].path, PathBuf::from("/srv/movie.mkv"));
        assert_eq!(items[0].name, "My Movie");
        assert_eq!(items[1].path, PathBuf::from("/srv/bare.mp4"));
        assert_eq!(items[1].name, "bare.mp4");
    }

    #[test]
    fn format_and_parse_are_inverse() {
        let items = vec![
            Favourite {
                path: PathBuf::from("/media/film one.mkv"),
                name: "film one.mkv".into(),
            },
            Favourite {
                path: PathBuf::from("C:\\Users\\x\\clip.mp4"),
                name: "clip.mp4".into(),
            },
        ];
        let text = format(&items);
        assert_eq!(
            text,
            "/media/film one.mkv|film one.mkv\nC:\\Users\\x\\clip.mp4|clip.mp4\n"
        );
        assert_eq!(parse(&text), items);
    }

    #[test]
    fn missing_and_unreadable_stores_start_empty() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope").join("favourites.txt");
        assert!(Favourites::load(missing).items().is_empty());
        // A directory in place of the file is unreadable, not a panic.
        assert!(Favourites::load(dir.path().to_path_buf())
            .items()
            .is_empty());
    }

    #[test]
    fn memory_only_store_saves_without_a_file() {
        let mut favs = Favourites::default();
        assert!(favs.add(Path::new("/tmp/x.mp4")));
        favs.save().unwrap();
        assert_eq!(favs.items().len(), 1);
    }
}
