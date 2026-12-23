//! User-changeable keyboard shortcuts, stored in `%APPDATA%\BedRock\hotkeys.txt`.

use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::keyboard::{Key, Modifiers, key};

use super::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    CommandPalette,
    FocusSearch,
    FindReplace,
    NewNote,
    SaveNote,
    CloseTab,
    ReopenTab,
    CycleTab,
    SplitView,
    DailyNote,
    Home,
    Inspector,
    Sidebar,
    Ribbon,
    Settings,
    EditMode,
    SourceMode,
    Undo,
    Redo,
}

/// Every action with its name, stored id and default keys.
pub const ACTIONS: [(Action, &str, &str, &str); 19] = [
    (Action::CommandPalette, "Search (second shortcut)", "palette", "ctrl+p"),
    (Action::FocusSearch, "Search notes and commands", "search", "ctrl+k"),
    (Action::FindReplace, "Find and replace", "find", "ctrl+f"),
    (Action::NewNote, "New note", "new_note", "ctrl+n"),
    (Action::SaveNote, "Save note", "save", "ctrl+s"),
    (Action::CloseTab, "Close active tab", "close_tab", "ctrl+w"),
    (Action::ReopenTab, "Reopen closed tab", "reopen_tab", "ctrl+shift+t"),
    (Action::CycleTab, "Next tab", "next_tab", "ctrl+tab"),
    (Action::SplitView, "Split view", "split", "ctrl+shift+d"),
    (Action::DailyNote, "Open today's daily note", "daily", "ctrl+d"),
    (Action::Home, "Open Home dashboard", "activity", "ctrl+shift+a"),
    (Action::Inspector, "Toggle inspector", "inspector", "ctrl+\\"),
    (Action::Sidebar, "Toggle sidebar", "sidebar", "ctrl+shift+e"),
    (Action::Ribbon, "Toggle ribbon", "ribbon", "ctrl+shift+b"),
    (Action::Settings, "Open or close settings", "settings", "ctrl+,"),
    (Action::EditMode, "Toggle edit mode", "edit", "ctrl+e"),
    (Action::SourceMode, "Toggle source mode", "source", "ctrl+shift+m"),
    (Action::Undo, "Undo", "undo", "ctrl+z"),
    (Action::Redo, "Redo", "redo", "ctrl+y"),
];

/// Combinations Windows or text fields need, so no action can take them.
const RESERVED: [&str; 6] = ["ctrl+c", "ctrl+x", "ctrl+v", "ctrl+a", "ctrl+shift+z", "alt+f4"];

type Bindings = Vec<(Action, String)>;

static CUSTOM: RwLock<Bindings> = RwLock::new(Vec::new());
static RECORDING: AtomicBool = AtomicBool::new(false);

fn default_keys(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(a, ..)| *a == action)
        .map_or("", |(.., keys)| *keys)
}

fn keys_in(custom: &Bindings, action: Action) -> String {
    custom
        .iter()
        .find(|(a, _)| *a == action)
        .map_or_else(|| default_keys(action).to_string(), |(_, keys)| keys.clone())
}

fn action_in(custom: &Bindings, keys: &str) -> Option<Action> {
    ACTIONS
        .iter()
        .map(|(action, ..)| *action)
        .find(|&action| keys_in(custom, action) == keys)
}

/// Sets `action` to `keys`. Fails with the reason when they are taken or reserved.
fn assign(custom: &mut Bindings, action: Action, keys: &str) -> Result<(), String> {
    if RESERVED.contains(&keys) {
        return Err(format!("{} is reserved", display(keys)));
    }
    if let Some(other) = action_in(custom, keys).filter(|&other| other != action) {
        return Err(format!("{} is used by \"{}\"", display(keys), name(other)));
    }
    custom.retain(|(a, _)| *a != action);
    if keys != default_keys(action) {
        custom.push((action, keys.to_string()));
    }
    Ok(())
}

pub fn name(action: Action) -> &'static str {
    ACTIONS
        .iter()
        .find(|(a, ..)| *a == action)
        .map_or("", |(_, name, ..)| *name)
}

/// `ctrl+shift+e` as `Ctrl+Shift+E`.
pub fn display(keys: &str) -> String {
    keys.split('+')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// A label with the keys of its action: `Search (Ctrl+K)`.
pub fn with_keys(label: &str, action: Action) -> String {
    match current(action) {
        keys if keys.is_empty() => label.to_string(),
        keys => format!("{label} ({})", display(&keys)),
    }
}

pub fn current(action: Action) -> String {
    CUSTOM.read().map_or_else(
        |_| default_keys(action).to_string(),
        |custom| keys_in(&custom, action),
    )
}

pub fn has_custom() -> bool {
    CUSTOM.read().is_ok_and(|custom| !custom.is_empty())
}

pub fn set(action: Action, keys: &str) -> Result<(), String> {
    let mut custom = CUSTOM
        .write()
        .map_err(|_| "shortcuts are not available".to_string())?;
    assign(&mut custom, action, keys)?;
    store(&custom);
    Ok(())
}

pub fn reset_all() {
    if let Ok(mut custom) = CUSTOM.write() {
        custom.clear();
        store(&custom);
    }
}

/// While recording, the next combination is reported instead of run.
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

pub fn is_recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("BedRock").join("hotkeys.txt"))
}

fn parse(raw: &str) -> Bindings {
    let mut custom = Vec::new();
    for (id, keys) in raw.lines().filter_map(|line| line.split_once('=')) {
        if let Some((action, ..)) = ACTIONS.iter().find(|(_, _, a_id, _)| *a_id == id.trim()) {
            let _ = assign(&mut custom, *action, keys.trim());
        }
    }
    custom
}

fn store(custom: &Bindings) {
    if cfg!(test) {
        return;
    }
    let Some(path) = config_path() else {
        return;
    };
    let lines: String = custom
        .iter()
        .filter_map(|(action, keys)| {
            let (_, _, id, _) = ACTIONS.iter().find(|(a, ..)| a == action)?;
            Some(format!("{id}={keys}\n"))
        })
        .collect();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, lines);
}

pub fn load() {
    let raw = config_path().and_then(|path| std::fs::read_to_string(path).ok());
    if let (Some(raw), Ok(mut custom)) = (raw, CUSTOM.write()) {
        *custom = parse(&raw);
    }
}

/// The pressed combination as `ctrl+shift+e`, or `None` without Ctrl, Alt or an F-key.
pub fn combo(pressed: &Key, physical: key::Physical, modifiers: Modifiers) -> Option<String> {
    let name = match pressed {
        _ if physical == key::Physical::Code(key::Code::Backslash) => "\\".to_string(),
        Key::Named(
            key::Named::Control
            | key::Named::Shift
            | key::Named::Alt
            | key::Named::Super
            | key::Named::AltGraph,
        ) => return None,
        Key::Named(named) => format!("{named:?}").to_lowercase(),
        // Shift changes the character (`!` for `1`), so prefer the plain key.
        Key::Character(typed) => pressed
            .to_latin(physical)
            .map_or_else(|| typed.to_lowercase(), |c| c.to_lowercase().collect()),
        Key::Unidentified => return None,
    };
    let is_function_key = name
        .strip_prefix('f')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if !modifiers.control() && !modifiers.alt() && !is_function_key {
        return None;
    }
    let mut out = String::new();
    for (on, part) in [
        (modifiers.control(), "ctrl+"),
        (modifiers.alt(), "alt+"),
        (modifiers.shift(), "shift+"),
    ] {
        if on {
            out.push_str(part);
        }
    }
    out.push_str(&name);
    Some(out)
}

pub fn message_for(keys: &str) -> Option<Message> {
    if keys == "ctrl+shift+z" {
        return Some(Message::Redo);
    }
    let action = CUSTOM.read().ok().and_then(|custom| action_in(&custom, keys))?;
    Some(match action {
        Action::CommandPalette => Message::FocusSearch,
        Action::FocusSearch => Message::FocusSearch,
        Action::FindReplace => Message::OpenFindReplace,
        Action::NewNote => Message::StartCreateNote,
        Action::SaveNote => Message::SaveNote,
        Action::CloseTab => Message::CloseActiveTab,
        Action::ReopenTab => Message::ReopenTab,
        Action::SplitView => Message::ToggleSplit,
        Action::CycleTab => Message::CycleTab,
        Action::DailyNote => Message::OpenDailyNote,
        Action::Home => Message::GoHome,
        Action::Inspector => Message::ToggleInspector,
        Action::Sidebar => Message::ToggleSidebar,
        Action::Ribbon => Message::ToggleRibbonHidden,
        Action::Settings => Message::ToggleSettings,
        Action::EditMode => Message::ToggleEditMode,
        Action::SourceMode => Message::ToggleRawMode,
        Action::Undo => Message::Undo,
        Action::Redo => Message::Redo,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_are_unique_and_not_reserved() {
        for (i, (_, name, id, keys)) in ACTIONS.iter().enumerate() {
            assert!(!RESERVED.contains(keys), "{name}");
            for (_, _, other_id, other_keys) in &ACTIONS[i + 1..] {
                assert_ne!(id, other_id);
                assert_ne!(keys, other_keys);
            }
        }
    }

    #[test]
    fn assigning_checks_conflicts_and_frees_the_old_keys() {
        let mut custom = Vec::new();
        assert!(assign(&mut custom, Action::DailyNote, "ctrl+p").is_err());
        assert!(assign(&mut custom, Action::DailyNote, "ctrl+c").is_err());
        assert!(assign(&mut custom, Action::DailyNote, "alt+g").is_ok());
        assert_eq!(action_in(&custom, "alt+g"), Some(Action::DailyNote));
        assert_eq!(action_in(&custom, "ctrl+d"), None);
        assert!(assign(&mut custom, Action::NewNote, "ctrl+d").is_ok());
        assert!(assign(&mut custom, Action::DailyNote, "ctrl+d").is_err());
        assert!(assign(&mut custom, Action::NewNote, "ctrl+n").is_ok());
        assert_eq!(custom.len(), 1);
    }

    #[test]
    fn stored_shortcuts_parse_and_skip_junk() {
        let custom = parse("daily=alt+g\ngraph=alt+h\nnope=ctrl+1\npalette=ctrl+c\nbad\n");
        assert_eq!(custom, vec![(Action::DailyNote, "alt+g".to_string())]);
        assert_eq!(display("ctrl+shift+e"), "Ctrl+Shift+E");
    }

    #[test]
    fn combos_need_a_modifier_or_function_key() {
        let physical = key::Physical::Code(key::Code::KeyE);
        let e = Key::Character("E".into());
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(combo(&e, physical, both).as_deref(), Some("ctrl+shift+e"));
        assert_eq!(combo(&e, physical, Modifiers::SHIFT), None);
        let ctrl = Key::Named(key::Named::Control);
        assert_eq!(combo(&ctrl, physical, Modifiers::CTRL), None);
        let f5 = Key::Named(key::Named::F5);
        assert_eq!(combo(&f5, physical, Modifiers::empty()).as_deref(), Some("f5"));
        let tab = Key::Named(key::Named::Tab);
        assert_eq!(combo(&tab, physical, Modifiers::CTRL).as_deref(), Some("ctrl+tab"));
    }
}
