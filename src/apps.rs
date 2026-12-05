//! Installed applications, read from .desktop files.
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The desktop file ID without its suffix.
    pub id: String,
    /// `StartupWMClass`, to recognise this application's windows.
    pub class: Option<String>,
    pub name: String,
    pub exec: Vec<String>,
    pub icon: Option<String>,
    pub terminal: bool,
}

/// Larger files are not real desktop entries.
const MAX_FILE: u64 = 256 * 1024;
const MAX_DEPTH: u8 = 4;

/// Reads `dirs` in priority order: the first file with a given ID wins, even
/// if it hides the application. Sorted by name.
pub fn scan(dirs: &[PathBuf]) -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        scan_dir(dir, "", 0, &mut seen, &mut apps);
    }
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    apps
}

fn scan_dir(dir: &Path, prefix: &str, depth: u8, seen: &mut HashSet<String>, apps: &mut Vec<App>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A symlinked directory is not followed, so there are no loops.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < MAX_DEPTH {
                scan_dir(&entry.path(), &format!("{prefix}{name}-"), depth + 1, seen, apps);
            }
        } else if name.ends_with(".desktop") && seen.insert(format!("{prefix}{name}")) {
            let id = format!("{prefix}{}", name.trim_end_matches(".desktop"));
            apps.extend(read(&entry.path()).as_deref().and_then(parse).map(|a| App { id, ..a }));
        }
    }
}

fn read(path: &Path) -> Option<String> {
    // Opening a FIFO would block, so only regular files are read.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_FILE).then_some(text)
}

fn parse(text: &str) -> Option<App> {
    let (mut kind, mut name, mut exec, mut icon, mut terminal, mut class) = (None, None, None, None, false, None);
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if !inside {
            continue;
        }
        let value = value.trim_start();
        match key.trim_end() {
            "Type" => kind = Some(value),
            "Name" => name = Some(unescape(value)),
            "Exec" => exec = Some(unescape(value)),
            "Icon" => icon = Some(unescape(value)),
            "StartupWMClass" => class = Some(unescape(value)),
            "Terminal" => terminal = value == "true",
            "NoDisplay" | "Hidden" if value == "true" => return None,
            _ => {}
        }
    }
    if kind != Some("Application") {
        return None;
    }
    Some(App {
        id: String::new(),
        class: class.filter(|c| !c.is_empty()),
        name: name.filter(|n| !n.is_empty())?,
        exec: split_exec(&exec?)?,
        icon: icon.filter(|i| !i.is_empty()),
        terminal,
    })
}

/// Escapes shared by all string values; unknown ones are left for Exec quoting.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// Splits an Exec value into argv and drops field codes. `None` if malformed.
fn split_exec(line: &str) -> Option<Vec<String>> {
    let mut argv = Vec::new();
    let mut arg = String::new();
    // An argument made only of field codes vanishes; an explicit "" stays.
    let mut keep = false;
    let mut quoted = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                keep = true;
            }
            '\\' if quoted => match chars.next()? {
                e @ ('"' | '`' | '$' | '\\') => arg.push(e),
                other => arg.extend(['\\', other]),
            },
            '%' => match chars.next()? {
                '%' => arg.push('%'),
                'f' | 'F' | 'u' | 'U' | 'i' | 'c' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' => {}
                _ => return None,
            },
            ' ' | '\t' | '\n' if !quoted => {
                if keep || !arg.is_empty() {
                    argv.push(std::mem::take(&mut arg));
                }
                keep = false;
            }
            _ => arg.push(c),
        }
    }
    if quoted {
        return None;
    }
    if keep || !arg.is_empty() {
        argv.push(arg);
    }
    argv.first().is_some_and(|program| !program.is_empty()).then_some(argv)
}

/// Case-insensitive substring match on the name.
pub fn filter<'a>(apps: &'a [App], query: &str) -> Vec<&'a App> {
    let query = query.trim().to_lowercase();
    apps.iter().filter(|a| a.name.to_lowercase().contains(&query)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn dir() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("zui-apps-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn put(d: &Path, file: &str, body: &str) {
        let p = d.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn entry(name: &str, rest: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\n{rest}\n")
    }

    fn exec_of(line: &str) -> Option<Vec<String>> {
        let d = dir();
        put(&d, "a.desktop", &entry("A", &format!("Exec={line}")));
        scan(&[d]).pop().map(|a| a.exec)
    }

    #[test]
    fn scan_skips_nodisplay_and_broken_files() {
        let d = dir();
        put(&d, "good.desktop", &entry("Good", "Exec=good\nIcon=gi\nTerminal=true"));
        put(&d, "nod.desktop", &entry("NoD", "Exec=x\nNoDisplay=true"));
        put(&d, "hid.desktop", &entry("Hid", "Exec=x\nHidden=true"));
        put(&d, "noexec.desktop", &entry("NoExec", ""));
        put(&d, "noname.desktop", "[Desktop Entry]\nType=Application\nExec=x\n");
        put(&d, "link.desktop", "[Desktop Entry]\nType=Link\nName=L\nExec=x\n");
        put(&d, "garbage.desktop", "\0\0 not an entry");
        put(&d, "quote.desktop", &entry("Q", "Exec=x \"open"));
        put(&d, "other.txt", &entry("Txt", "Exec=x"));
        put(&d, "huge.desktop", &entry("Huge", &format!("Exec=x\n#{}", "a".repeat(2_000_000))));
        std::fs::write(d.join("bin.desktop"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::create_dir(d.join("dir.desktop")).unwrap();
        let apps = scan(&[d, PathBuf::from("/nonexistent")]);
        assert_eq!(apps, vec![App { name: "Good".into(), exec: vec!["good".into()], icon: Some("gi".into()), terminal: true }]);
    }

    #[test]
    fn only_desktop_entry_group_is_read() {
        let d = dir();
        put(&d, "a.desktop", "# c\n[Desktop Entry]\nType = Application\nName = A\nName[de]=B\nExec=a\n[Desktop Action n]\nName=C\nExec=c\n");
        let apps = scan(&[d]);
        assert_eq!((apps[0].name.as_str(), &apps[0].exec[..]), ("A", &["a".to_string()][..]));
    }

    #[test]
    fn earlier_dir_overrides_and_hides_and_names_sort() {
        let (user, sys) = (dir(), dir());
        put(&user, "a.desktop", &entry("Mine", "Exec=mine"));
        put(&user, "b.desktop", &entry("B", "Exec=b\nHidden=true"));
        put(&sys, "a.desktop", &entry("Theirs", "Exec=theirs"));
        put(&sys, "b.desktop", &entry("B", "Exec=b"));
        put(&sys, "sub/c.desktop", &entry("alpha", "Exec=c"));
        let names: Vec<_> = scan(&[user, sys]).into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["alpha", "Mine"]);
    }

    #[test]
    fn exec_field_codes_removed() {
        assert_eq!(exec_of("app %U --x %i %c %k --file=%f 100%% %F").unwrap(), ["app", "--x", "--file=", "100%"]);
        assert!(exec_of("app %z").is_none());
        assert!(exec_of("app 5%").is_none());
        assert!(exec_of("%f").is_none());
    }

    #[test]
    fn exec_quoting_follows_spec_without_shell() {
        assert_eq!(exec_of(r#""/opt/My App/run"  "a b" "" x;y $HOME 'q'"#).unwrap(), ["/opt/My App/run", "a b", "", "x;y", "$HOME", "'q'"]);
        // file text \\$ is string-unescaped to \$, which quoting turns into $
        assert_eq!(exec_of(r#"a "\\$x \\\\ \\" \\`""#).unwrap(), ["a", r#"$x \ " `"#]);
        assert_eq!(exec_of(r#"a --t="b c"d"#).unwrap(), ["a", "--t=b cd"]);
    }

    #[test]
    fn filter_is_case_insensitive_substring() {
        let apps: Vec<App> = ["Firefox", "Files", "XTerm"]
            .iter()
            .map(|n| App { name: n.to_string(), exec: vec!["x".into()], icon: None, terminal: false })
            .collect();
        let names = |q| filter(&apps, q).iter().map(|a| a.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("fi"), ["Firefox", "Files"]);
        assert_eq!(names("TERM"), ["XTerm"]);
        assert_eq!(names("  ").len(), 3);
        assert!(names("zzz").is_empty());
    }
}
