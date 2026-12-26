//! Bridge between `crossterm` key events, the 51 customizable `core::shortcuts`
//! actions, and optional Vim-style TUI navigation bindings.
use crate::core::shortcuts::{self, Action, KeyBind, KeyInput};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::collections::HashMap;

/// Navigation and UI commands used across the TUI shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiCommand {
    /// One of the 51 customizable desktop/app shortcuts.
    Shortcut(Action),
    /// Move focus / selection up.
    MoveUp,
    /// Move focus / selection down.
    MoveDown,
    /// Move focus / selection left.
    MoveLeft,
    /// Move focus / selection right.
    MoveRight,
    /// Jump to top of current list/grid (`g` in Vim mode, or `Home`).
    JumpTop,
    /// Jump to bottom of current list/grid (`G` in Vim mode, or `End`).
    JumpBottom,
    /// Half-page scroll down (`PageDown` or `Ctrl+D` in Vim mode).
    PageDown,
    /// Half-page scroll up (`PageUp` or `Ctrl+U` in Vim mode).
    PageUp,
    /// Activate focused item (`Enter`).
    Activate,
    /// Open focused item in a background tab (`Ctrl+Enter` / `Alt+Enter`).
    OpenInBackgroundTab,
    /// Open context menu for focused item (`m` or `F10`).
    OpenContextMenu,
    /// Open quick translate / language popup (`g` when not in Vim mode, or `Alt+L`).
    OpenTranslateMenu,
    /// Open shortcut & help modal (`?` or `F1`).
    ToggleHelp,
    /// Cycle theme mode (`F2`).
    CycleTheme,
    /// Cycle accent color (`F3`).
    CycleAccent,
    /// Cycle interface language (`F4`).
    CycleLanguage,
    /// Switch focus region (`Tab` / `BackTab`).
    FocusNextRegion,
    FocusPrevRegion,
    /// Dismiss modal / overlay / blur search (`Esc`).
    Cancel,
    /// Quit the TUI (`q` when not typing, or `Ctrl+Q`).
    Quit,
}

/// Converts a `crossterm` [`KeyEvent`] into the GUI-agnostic [`KeyInput`] used by
/// [`crate::core::shortcuts`]. Returns `None` for non-press events (Windows emits
/// `Release` and `Repeat` events alongside `Press`).
pub fn key_event_to_input(ev: KeyEvent) -> Option<KeyInput> {
    if ev.kind != KeyEventKind::Press {
        return None;
    }
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    let alt = ev.modifiers.contains(KeyModifiers::ALT);
    let mut shift = ev.modifiers.contains(KeyModifiers::SHIFT);
    let platform = ev.modifiers.contains(KeyModifiers::SUPER);

    let (key, key_char) = match ev.code {
        KeyCode::Char(' ') => ("space".to_string(), Some(" ".to_string())),
        KeyCode::Char(c) => {
            if c.is_ascii_uppercase() {
                shift = true;
            }
            let raw = c.to_string();
            let base = if c.is_ascii_uppercase() {
                c.to_ascii_lowercase().to_string()
            } else {
                raw.clone()
            };
            (base, Some(raw))
        }
        KeyCode::Left => ("left".into(), None),
        KeyCode::Right => ("right".into(), None),
        KeyCode::Up => ("up".into(), None),
        KeyCode::Down => ("down".into(), None),
        KeyCode::Enter => ("enter".into(), None),
        KeyCode::Esc => ("escape".into(), None),
        KeyCode::Backspace => ("backspace".into(), None),
        KeyCode::Delete => ("delete".into(), None),
        KeyCode::Tab => ("tab".into(), None),
        KeyCode::BackTab => {
            shift = true;
            ("tab".into(), None)
        }
        KeyCode::Home => ("home".into(), None),
        KeyCode::End => ("end".into(), None),
        KeyCode::PageUp => ("pageup".into(), None),
        KeyCode::PageDown => ("pagedown".into(), None),
        KeyCode::F(n) => (format!("f{n}"), None),
        _ => return None,
    };

    Some(KeyInput {
        ctrl,
        alt,
        shift,
        platform,
        key,
        key_char,
    })
}

/// Formats a `crossterm` [`KeyEvent`] into a canonical shortcut string for recording
/// new user keybindings.
pub fn record_binding(ev: KeyEvent) -> Option<String> {
    let input = key_event_to_input(ev)?;
    KeyBind::from_event(&input).map(|b| b.to_canonical())
}

/// Navigation-scoped shortcut actions that should always be checked globally when
/// the user is not typing into a text box.
pub const SHELL_SHORTCUTS: &[Action] = &[
    Action::ToggleSidebar,
    Action::FocusSearch,
    Action::Refresh,
    Action::NavBack,
    Action::NavForward,
    Action::NewTab,
    Action::NewIncognitoTab,
    Action::CloseTab,
    Action::NextTab,
    Action::PrevTab,
    Action::NewWindow,
    Action::OpenLink,
    Action::OpenSettings,
];

/// Resolves a `crossterm` key event into a [`TuiCommand`] when no text input is focused.
pub fn resolve_command(
    ev: KeyEvent,
    overrides: &HashMap<String, String>,
    vim_mode: bool,
) -> Option<TuiCommand> {
    if ev.kind != KeyEventKind::Press {
        return None;
    }

    // Immediate non-overridable terminal & modal controls.
    match (ev.code, ev.modifiers) {
        (KeyCode::Esc, _) => return Some(TuiCommand::Cancel),
        (KeyCode::Char('q'), m) if m.contains(KeyModifiers::CONTROL) => {
            return Some(TuiCommand::Quit);
        }
        (KeyCode::Char('c'), m) if m.contains(KeyModifiers::CONTROL) => {
            return Some(TuiCommand::Quit);
        }
        (KeyCode::Enter, m)
            if m.contains(KeyModifiers::CONTROL) || m.contains(KeyModifiers::ALT) =>
        {
            return Some(TuiCommand::OpenInBackgroundTab);
        }
        (KeyCode::Enter, _) => return Some(TuiCommand::Activate),
        (KeyCode::F(1), _) => return Some(TuiCommand::ToggleHelp),
        (KeyCode::F(2), _) => return Some(TuiCommand::CycleTheme),
        (KeyCode::F(3), _) => return Some(TuiCommand::CycleAccent),
        (KeyCode::F(4), _) => return Some(TuiCommand::CycleLanguage),
        (KeyCode::F(10), _) => return Some(TuiCommand::OpenContextMenu),
        (KeyCode::Tab, m) if !m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::ALT) => {
            return Some(TuiCommand::FocusNextRegion);
        }
        (KeyCode::BackTab, m)
            if !m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::ALT) =>
        {
            return Some(TuiCommand::FocusPrevRegion);
        }
        _ => {}
    }

    // Match user-configured navigation/app shortcuts (from the 51 Desktop actions).
    if let Some(input) = key_event_to_input(ev)
        && let Some(action) = shortcuts::match_in(overrides, SHELL_SHORTCUTS, &input)
    {
        return Some(TuiCommand::Shortcut(action));
    }

    // Vim & standard TUI navigation keys.
    let no_ctrl_alt =
        !ev.modifiers.contains(KeyModifiers::CONTROL) && !ev.modifiers.contains(KeyModifiers::ALT);

    if vim_mode {
        if ev.modifiers.contains(KeyModifiers::CONTROL) {
            match ev.code {
                KeyCode::Char('d') => return Some(TuiCommand::PageDown),
                KeyCode::Char('u') => return Some(TuiCommand::PageUp),
                _ => {}
            }
        }
        if no_ctrl_alt {
            match ev.code {
                KeyCode::Char('j') => return Some(TuiCommand::MoveDown),
                KeyCode::Char('k') => return Some(TuiCommand::MoveUp),
                KeyCode::Char('h') => return Some(TuiCommand::MoveLeft),
                KeyCode::Char('l') => return Some(TuiCommand::MoveRight),
                KeyCode::Char('g') => return Some(TuiCommand::JumpTop),
                KeyCode::Char('G') => return Some(TuiCommand::JumpBottom),
                _ => {}
            }
        }
    }

    if no_ctrl_alt {
        match ev.code {
            KeyCode::Up => return Some(TuiCommand::MoveUp),
            KeyCode::Down => return Some(TuiCommand::MoveDown),
            KeyCode::Left => return Some(TuiCommand::MoveLeft),
            KeyCode::Right => return Some(TuiCommand::MoveRight),
            KeyCode::Home => return Some(TuiCommand::JumpTop),
            KeyCode::End => return Some(TuiCommand::JumpBottom),
            KeyCode::PageDown => return Some(TuiCommand::PageDown),
            KeyCode::PageUp => return Some(TuiCommand::PageUp),
            KeyCode::Char('?') => return Some(TuiCommand::ToggleHelp),
            KeyCode::Char('m') => return Some(TuiCommand::OpenContextMenu),
            KeyCode::Char('g') if !vim_mode => return Some(TuiCommand::OpenTranslateMenu),
            KeyCode::Char('q') => return Some(TuiCommand::Quit),
            _ => {}
        }
    }

    if ev.modifiers.contains(KeyModifiers::ALT) && matches!(ev.code, KeyCode::Char('l') | KeyCode::Char('L')) {
        return Some(TuiCommand::OpenTranslateMenu);
    }

    // Finally check any remaining customizable playback/view shortcut.
    if let Some(input) = key_event_to_input(ev)
        && let Some(action) = shortcuts::match_in(overrides, shortcuts::ALL, &input)
    {
        return Some(TuiCommand::Shortcut(action));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEventState;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn ignores_windows_key_release_events() {
        let release = KeyEvent {
            code: KeyCode::Char('q'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        };
        assert_eq!(key_event_to_input(release), None);
        assert_eq!(resolve_command(release, &HashMap::new(), false), None);
    }

    #[test]
    fn maps_desktop_shortcuts_and_custom_overrides() {
        let mut overrides = HashMap::new();
        assert_eq!(
            resolve_command(press(KeyCode::Char('t'), KeyModifiers::CONTROL), &overrides, false),
            Some(TuiCommand::Shortcut(Action::NewTab))
        );
        assert_eq!(
            resolve_command(press(KeyCode::Char('b'), KeyModifiers::CONTROL), &overrides, false),
            Some(TuiCommand::Shortcut(Action::ToggleSidebar))
        );
        assert_eq!(
            resolve_command(press(KeyCode::Char('/'), KeyModifiers::NONE), &overrides, false),
            Some(TuiCommand::Shortcut(Action::FocusSearch))
        );
        assert_eq!(
            resolve_command(press(KeyCode::F(5), KeyModifiers::NONE), &overrides, false),
            Some(TuiCommand::Shortcut(Action::Refresh))
        );

        shortcuts::set_binding(&mut overrides, Action::ToggleSidebar, "alt+s");
        assert_eq!(
            resolve_command(press(KeyCode::Char('s'), KeyModifiers::ALT), &overrides, false),
            Some(TuiCommand::Shortcut(Action::ToggleSidebar))
        );
    }

    #[test]
    fn supports_vim_navigation_mode_and_binding_recording() {
        let overrides = HashMap::new();
        assert_eq!(
            resolve_command(press(KeyCode::Char('j'), KeyModifiers::NONE), &overrides, true),
            Some(TuiCommand::MoveDown)
        );
        assert_eq!(
            resolve_command(press(KeyCode::Char('k'), KeyModifiers::NONE), &overrides, true),
            Some(TuiCommand::MoveUp)
        );
        assert_eq!(
            resolve_command(press(KeyCode::Char('G'), KeyModifiers::SHIFT), &overrides, true),
            Some(TuiCommand::JumpBottom)
        );
        assert_eq!(
            resolve_command(press(KeyCode::Char('g'), KeyModifiers::NONE), &overrides, false),
            Some(TuiCommand::OpenTranslateMenu)
        );
        assert_eq!(
            record_binding(press(KeyCode::Char('N'), KeyModifiers::CONTROL | KeyModifiers::SHIFT)),
            Some("ctrl+shift+n".into())
        );
    }
}

