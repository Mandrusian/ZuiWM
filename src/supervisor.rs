//! Restarts the window manager when it crashes.
use anyhow::{bail, Context};
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_RESTARTS: usize = 3;

/// `crashes` includes the one just seen. The fourth within a minute gives up.
pub fn should_restart(crashes: &[Instant], now: Instant) -> bool {
    let recent = crashes.iter().filter(|&&c| now.saturating_duration_since(c) <= WINDOW);
    recent.count() <= MAX_RESTARTS
}

/// Runs this executable as a child until it exits cleanly or keeps crashing.
pub fn run<I>(child_args: I) -> anyhow::Result<()>
where
    I: IntoIterator,
    I::Item: AsRef<OsStr>,
{
    let program = std::env::current_exe().context("cannot find own executable")?;
    let args: Vec<I::Item> = child_args.into_iter().collect();
    supervise(&program, &args)
}

fn supervise<S: AsRef<OsStr>>(program: &Path, args: &[S]) -> anyhow::Result<()> {
    let mut crashes = Vec::new();
    loop {
        let status = Command::new(program)
            .args(args)
            .status()
            .with_context(|| format!("cannot start {}", program.display()))?;
        if status.success() {
            return Ok(());
        }
        let now = Instant::now();
        crashes.retain(|&c| now.duration_since(c) <= WINDOW);
        crashes.push(now);
        if !should_restart(&crashes, now) {
            bail!("window manager crashed {} times within a minute ({status}), giving up", crashes.len());
        }
        eprintln!("zuiwm: window manager died ({status}), restarting");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fourth_quick_crash_stops() {
        let t = Instant::now();
        let c: Vec<_> = (0..4).map(|s| t + Duration::from_secs(s)).collect();
        for n in 1..=3 {
            assert!(should_restart(&c[..n], c[n - 1]), "crash {n}");
        }
        assert!(!should_restart(&c, c[3]));
    }

    #[test]
    fn old_crashes_forgotten() {
        let t = Instant::now();
        let now = t + Duration::from_secs(200);
        assert!(should_restart(&[t, t, t, now], now));
    }

    #[test]
    fn clean_exit_ends_session() {
        assert!(supervise::<&str>(Path::new("/usr/bin/true"), &[]).is_ok());
    }

    #[test]
    fn crash_loop_gives_up_after_four_runs() {
        let log = std::env::temp_dir().join(format!("zui-sup-{}", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let args = [OsStr::new("-c"), OsStr::new("echo run >> \"$0\"; exit 1"), log.as_os_str()];
        assert!(supervise(Path::new("/bin/sh"), &args).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 4);
    }

    #[test]
    fn missing_program_is_an_error() {
        assert!(supervise::<&str>(Path::new("/nonexistent/zuiwm"), &[]).is_err());
    }
}
