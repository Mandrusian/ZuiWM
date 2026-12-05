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
    /// A picture path, or "none" for a flat colour.
    pub wallpaper: Option<PathBuf>,
    pub clock: bool,
    pub keys: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { theme: Theme::Dark, workspaces: 4, font: None, terminal: "xterm".into(), wallpaper: None, clock: true, keys: BTreeMap::new() }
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
        Err(e) => {
            let line = e.span().map_or(1, |s| text[..s.start.min(text.len())].matches('\n').count() + 1);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let reason = e.message().replace('\n', " ");
            (Config::default(), Some(format!("{name} line {line}: {reason}")))
        }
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
    fn error_names_line_and_reason_on_one_line() {
        let e = load(&tmp("theme = \"dark\"\nworkspaces = [")).1.unwrap();
        let short = e.lines().next().unwrap();
        assert!(e.lines().count() == 1 && short.contains("line 2:"), "{e}");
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
