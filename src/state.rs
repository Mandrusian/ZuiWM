//! Choices made from the menus. Kept apart from config.toml, which is the user's.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// A picture path, or empty for the built-in one.
    pub wallpaper: Option<PathBuf>,
    pub pinned: Option<Vec<String>>,
    pub clock: Option<bool>,
}

pub fn path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default()
        .join("zuiwm/state.toml")
}

pub fn load(path: &Path) -> State {
    std::fs::read_to_string(path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
}

/// Written beside the file first, so a crash cannot leave half of it.
pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
    let text = toml::to_string(state).map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip_and_a_broken_file() {
        let p = std::env::temp_dir().join(format!("zui-state-{}/state.toml", std::process::id()));
        let s = State { wallpaper: Some("/a b.jpg".into()), pinned: Some(vec!["xterm".into()]), clock: Some(false) };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), s);
        std::fs::write(&p, "[[[").unwrap();
        assert_eq!(load(&p), State::default());
    }
}
