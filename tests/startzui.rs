use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tmp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("zui-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn stub(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn startzui(path: &str, home: &Path, env: &[(&str, &str)]) -> Output {
    Command::new("/bin/sh")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/startzui"))
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn startzui_refuses_inside_x() {
    let home = tmp("inx");
    let out = startzui("/usr/bin:/bin", &home, &[("DISPLAY", ":99")]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already"));
}

#[test]
fn startzui_refuses_without_xinit() {
    let home = tmp("noxinit");
    let out = startzui(home.to_str().unwrap(), &home, &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("xinit"));
}

#[test]
fn startzui_runs_supervised_session_and_logs() {
    let home = tmp("run");
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    stub(&bin, "xinit", "printf '%s\\n' \"$@\"");
    stub(&bin, "dbus-run-session", "");
    stub(&bin, "zuiwm", "");
    stub(&bin, "xauth", "echo \"$@\" >> \"$HOME/xauth.args\"");
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let out = startzui(&path, &home, &[("XDG_VTNR", "3")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let log = std::fs::read_to_string(home.join(".local/state/zuiwm/session.log")).unwrap();
    // xinit needs a full client path, and its first "--" starts the server arguments
    let b = bin.display();
    let auth = home.join(".local/state/zuiwm/Xauthority");
    let a = auth.display();
    assert!(log.starts_with(&format!("{b}/dbus-run-session\n{b}/zuiwm\n--supervise\n--\n:")), "{log}");
    // The X server must demand a cookie and not listen on the network.
    assert!(log.ends_with(&format!("vt3\n-auth\n{a}\n-nolisten\ntcp\n")), "{log}");
    let args = std::fs::read_to_string(home.join("xauth.args")).unwrap();
    assert!(args.contains(&format!("-f {a} add :")), "{args}");
    assert_eq!(std::fs::metadata(auth).unwrap().permissions().mode() & 0o077, 0);
}
