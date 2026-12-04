#![forbid(unsafe_code)]
use std::path::PathBuf;
use zuiwm::{config, notify, supervisor, x};

fn config_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default()
        .join("zuiwm/config.toml")
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--supervise") {
        return supervisor::run(args.iter().filter(|a| *a != "--supervise"));
    }
    let (config, problem) = config::load(&config_path());
    if let Some(p) = &problem {
        eprintln!("zuiwm: using default settings, {p}");
    }
    let (conn, screen) = x11rb::connect(None)?;
    let mut wm = x::Wm::new(conn, screen, config)?;
    if let Some(p) = &problem {
        wm.notify(notify::Note::new(u32::MAX, "Config problem, using defaults", p, 0))?;
    }
    wm.run()
}
