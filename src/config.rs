//! User configuration. A bad file never stops the desktop.
use serde::{Deserialize, Deserializer};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    #[serde(deserialize_with = "workspace_count")]
    pub workspaces: u8,
    pub font: Option<PathBuf>,
    pub terminal: String,
    pub keys: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { theme: Theme::Dark, workspaces: 4, font: None, terminal: "xterm".into(), keys: BTreeMap::new() }
    }
}

fn workspace_count<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(i64::deserialize(d)?.clamp(1, 9) as u8)
}

/// Returns the config and, if the file exists but is unusable, why.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
        Err(e) => return (Config::default(), Some(format!("{}: {e}", path.display()))),
    };
    match toml::from_str(&text) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(format!("{}: {e}", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn tmp(text: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("zui-cfg-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&p, text).unwrap();
        p
    }
    #[test]
    fn broken_file_gives_defaults_and_error() {
        let (c, e) = load(&tmp("workspaces = ["));
        assert_eq!(c.workspaces, 4);
        assert!(e.is_some());
    }
    #[test]
    fn missing_file_is_silent() {
        let (c, e) = load(Path::new("/nonexistent"));
        assert_eq!(c, Config::default());
        assert!(e.is_none());
    }
    #[test]
    fn workspaces_clamped() {
        assert_eq!(load(&tmp("workspaces = 200")).0.workspaces, 9);
        assert_eq!(load(&tmp("workspaces = 0")).0.workspaces, 1);
    }
}
