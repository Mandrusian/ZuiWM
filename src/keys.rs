//! Keyboard shortcuts as data: binding strings to modifier masks and keysyms.
use std::collections::BTreeMap;

pub const SHIFT: u16 = 1;
pub const ALT: u16 = 8;
pub const CTRL: u16 = 4;
pub const SUPER: u16 = 64;
pub const SUPER_L: u32 = 0xffeb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Terminal,
    Menu,
    Close,
    Maximize,
    Minimize,
    CycleFocus,
    Workspace(u8),
    SendTo(u8),
    Quit,
}

pub fn parse(binding: &str) -> Option<(u16, u32)> {
    if binding == "Super" {
        return Some((0, SUPER_L));
    }
    let mut parts: Vec<&str> = binding.split('+').collect();
    let key = keysym(parts.pop()?)?;
    let mut mods = 0;
    for p in parts {
        mods |= match p {
            "Shift" => SHIFT,
            "Alt" => ALT,
            "Ctrl" => CTRL,
            "Super" => SUPER,
            _ => return None,
        };
    }
    Some((mods, key))
}

fn keysym(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c.is_ascii_graphic() && c != '+').then(|| u32::from(c.to_ascii_lowercase()));
    }
    Some(match name {
        "Return" => 0xff0d,
        "Tab" => 0xff09,
        "Escape" => 0xff1b,
        "space" => 0x20,
        "Left" => 0xff51,
        "Up" => 0xff52,
        "Right" => 0xff53,
        "Down" => 0xff54,
        "Print" => 0xff61,
        "Delete" => 0xffff,
        _ => {
            let n: u32 = name.strip_prefix('F')?.parse().ok()?;
            (1..=12).contains(&n).then_some(0xffbd + n)?
        }
    })
}

/// Default shortcuts, with usable entries from the config replacing them.
pub fn bindings(overrides: &BTreeMap<String, String>) -> Vec<(u16, u32, Action)> {
    let mut table: Vec<(String, String, Action)> = [
        ("terminal", "Super+Return", Action::Terminal),
        ("menu", "Super", Action::Menu),
        ("close", "Super+q", Action::Close),
        ("maximize", "Super+Up", Action::Maximize),
        ("minimize", "Super+Down", Action::Minimize),
        ("cycle", "Alt+Tab", Action::CycleFocus),
        ("quit", "Super+Shift+e", Action::Quit),
    ]
    .map(|(n, b, a)| (n.to_string(), b.to_string(), a))
    .into();
    for i in 0..9u8 {
        let n = i + 1;
        table.push((format!("workspace_{n}"), format!("Super+{n}"), Action::Workspace(i)));
        table.push((format!("send_{n}"), format!("Super+Shift+{n}"), Action::SendTo(i)));
    }
    table
        .into_iter()
        .filter_map(|(name, default, action)| {
            let chosen = overrides.get(&name).and_then(|b| parse(b));
            let (mods, key) = chosen.or_else(|| parse(&default))?;
            Some((mods, key, action))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parses_super_return() {
        assert_eq!(parse("Super+Return"), Some((SUPER, 0xff0d)));
        assert_eq!(parse("Super+Shift+3"), Some((SUPER | SHIFT, 0x33)));
        assert_eq!(parse("Super"), Some((0, 0xffeb)));
    }
    #[test]
    fn bad_binding_is_none() {
        for b in ["", "Super+", "Hyper+q", "Super+NoSuchKey"] {
            assert_eq!(parse(b), None, "{b}");
        }
    }
    #[test]
    fn config_overrides_defaults_and_ignores_bad_ones() {
        let keys = BTreeMap::from([("close".to_string(), "Alt+F4".to_string()), ("quit".to_string(), "nonsense+x".to_string())]);
        let b = bindings(&keys);
        assert!(b.contains(&(ALT, 0xffc1, Action::Close)));
        assert!(!b.contains(&(SUPER, 0x71, Action::Close)));
        assert!(b.contains(&(SUPER | SHIFT, 0x65, Action::Quit)));
    }
}
