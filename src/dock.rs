//! Which icons the dock shows and what clicking one does. Pure.
use crate::apps::App;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The desktop file ID, or the window class when no application matches.
    pub key: String,
    pub app: Option<usize>,
    pub windows: Vec<u32>,
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Launch,
    Focus(u32),
    Minimize(u32),
}

fn names(app: &App) -> impl Iterator<Item = String> + '_ {
    let program = app.exec.first().and_then(|e| e.rsplit('/').next());
    let tail = app.id.rsplit('.').next();
    [app.class.as_deref(), Some(app.id.as_str()), tail, program].into_iter().flatten().map(str::to_lowercase)
}

/// The application a window of this `WM_CLASS` belongs to. Earlier names are stronger.
pub fn app_for(apps: &[App], class: &(String, String)) -> Option<usize> {
    let wanted = [class.1.to_lowercase(), class.0.to_lowercase()];
    wanted.iter().filter(|w| !w.is_empty()).find_map(|w| {
        (0..4).find_map(|rank| apps.iter().position(|a| names(a).nth(rank).as_ref() == Some(w)))
    })
}

fn find(apps: &[App], wanted: &str) -> Option<usize> {
    let wanted = wanted.to_lowercase();
    (0..4).find_map(|rank| apps.iter().position(|a| names(a).nth(rank).as_ref() == Some(&wanted)))
}

/// The first of each kind that is installed.
pub fn default_pins(apps: &[App], terminal: &str) -> Vec<String> {
    let kinds: [&[&str]; 3] = [
        &["pcmanfm", "pcmanfm-qt", "thunar", "dolphin", "nautilus", "nemo"],
        &[terminal, "xterm"],
        &["firefox", "firefox-esr", "chromium", "google-chrome", "librewolf", "falkon"],
    ];
    kinds.iter().filter_map(|k| k.iter().find_map(|n| find(apps, n)).map(|i| apps[i].id.clone())).collect()
}

/// Pinned applications in their order, then everything else that has a window.
pub fn build(apps: &[App], pinned: &[String], windows: &[(u32, (String, String))]) -> Vec<Slot> {
    let mut slots: Vec<Slot> = Vec::new();
    for key in pinned {
        if let Some(i) = find(apps, key) {
            if !slots.iter().any(|s| s.app == Some(i)) {
                slots.push(Slot { key: key.clone(), app: Some(i), windows: Vec::new(), pinned: true });
            }
        }
    }
    for (win, class) in windows {
        let app = app_for(apps, class);
        let key = match app {
            Some(i) => apps[i].id.clone(),
            None if !class.1.is_empty() => class.1.clone(),
            None => format!("window-{win}"),
        };
        match slots.iter_mut().find(|s| if app.is_some() { s.app == app } else { s.app.is_none() && s.key == key }) {
            Some(s) => s.windows.push(*win),
            None => slots.push(Slot { key, app, windows: vec![*win], pinned: false }),
        }
    }
    slots
}

/// Nothing open launches, one focused window hides, several take turns.
pub fn click(windows: &[u32], focused: Option<u32>) -> Click {
    match (windows.iter().position(|w| Some(*w) == focused), windows) {
        (_, []) => Click::Launch,
        (Some(_), [only]) => Click::Minimize(*only),
        (Some(i), _) => Click::Focus(windows[(i + 1) % windows.len()]),
        (None, [.., last]) => Click::Focus(*last),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, exec: &str, class: Option<&str>) -> App {
        App { id: id.into(), class: class.map(Into::into), name: id.into(), exec: vec![exec.into()], icon: None, terminal: false }
    }

    fn class(c: &str) -> (String, String) {
        (c.to_lowercase(), c.into())
    }

    #[test]
    fn windows_join_their_pinned_application() {
        let apps = [app("debian-xterm", "/usr/bin/xterm", Some("XTerm")), app("org.mozilla.firefox", "firefox", None)];
        let slots = build(&apps, &["org.mozilla.firefox".into()], &[(1, class("XTerm")), (2, class("firefox")), (3, class("XTerm")), (4, class("Odd"))]);
        let seen: Vec<_> = slots.iter().map(|s| (s.key.as_str(), s.windows.clone(), s.pinned)).collect();
        assert_eq!(seen, [("org.mozilla.firefox", vec![2], true), ("debian-xterm", vec![1, 3], false), ("Odd", vec![4], false)]);
    }
    #[test]
    fn missing_pins_are_skipped_and_defaults_exist() {
        let apps = [app("xterm", "xterm", None)];
        assert!(build(&apps, &["gone".into()], &[]).is_empty());
        assert_eq!(default_pins(&apps, "xterm"), ["xterm"]);
    }
    #[test]
    fn clicking() {
        assert_eq!(click(&[], None), Click::Launch);
        assert_eq!(click(&[1], Some(1)), Click::Minimize(1));
        assert_eq!(click(&[1, 2], Some(2)), Click::Focus(1));
        assert_eq!(click(&[1, 2], Some(9)), Click::Focus(2));
    }
}
