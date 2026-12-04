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

/// Breaks a message into lines short enough for a notification.
fn wrap(s: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for word in s.split_whitespace() {
        let n = word.chars().count();
        if used > 0 && used + 1 + n > width {
            out.push('\n');
            used = 0;
        } else if used > 0 {
            out.push(' ');
            used += 1;
        }
        out.push_str(word);
        used += n;
    }
    out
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
        wm.notify(notify::Note::new(u32::MAX, "Config problem, using defaults", &wrap(p, 40), 0))?;
    }
    wm.run()
}
