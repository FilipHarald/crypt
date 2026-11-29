//! Keys between Rune and the core's keymap: a Rune key event as a core [`Hotkey`], and a
//! [`Hotkey`] as the keycaps the platform shows.

use inbox_core::{Hotkey, Key as K};
use rune::{Key, KeyEvent};

/// The key as the core's keymap names it, or None for keys it never binds (Option/Alt chords,
/// function keys, Tab).
pub fn hotkey(ev: &KeyEvent) -> Option<Hotkey> {
    let m = ev.mods;
    if m.alt {
        return None;
    }
    let named = |key| Some(Hotkey { key, shift: m.shift, primary: m.cmd });
    match &ev.key {
        Key::Text(t) => {
            let mut chars = t.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return None };
            // Shift counts only for letters: "#" is Shift-3, and binds as itself.
            let letter = c.is_alphabetic();
            Some(Hotkey { key: K::Char(c.to_lowercase().next().unwrap_or(c)), shift: m.shift && letter, primary: m.cmd })
        }
        Key::Command(c) => Some(Hotkey { key: K::Char(c.to_ascii_lowercase()), shift: m.shift, primary: true }),
        Key::Enter => named(K::Enter),
        Key::Escape => named(K::Escape),
        Key::Up => named(K::Up),
        Key::Down => named(K::Down),
        Key::Left => named(K::Left),
        Key::Right => named(K::Right),
        Key::Delete => named(K::Delete),
        Key::Backspace => named(K::Backspace),
        _ => None,
    }
}

/// Whether keys read as a Mac's: in a browser, as the person's own computer (or phone) has them.
pub fn mac() -> bool {
    rune::KeyPlatform::current() == rune::KeyPlatform::Mac
}

/// The keycaps for a key: "⌘", "K" on macOS; "Ctrl", "K" elsewhere.
pub fn keycaps(h: &Hotkey) -> Vec<String> {
    let mut caps = Vec::new();
    if h.primary {
        caps.push(if mac() { "⌘" } else { "Ctrl" }.to_owned());
    }
    if h.shift {
        caps.push(if mac() { "⇧" } else { "Shift" }.to_owned());
    }
    caps.push(match h.key {
        K::Char(c) => c.to_uppercase().to_string(),
        K::Enter => if mac() { "↩" } else { "Enter" }.to_owned(),
        K::Escape => "Esc".to_owned(),
        K::Up => "↑".to_owned(),
        K::Down => "↓".to_owned(),
        K::Left => "←".to_owned(),
        K::Right => "→".to_owned(),
        K::Delete => if mac() { "⌦" } else { "Del" }.to_owned(),
        K::Backspace => if mac() { "⌫" } else { "Backspace" }.to_owned(),
        K::Tab => if mac() { "⇥" } else { "Tab" }.to_owned(),
    });
    caps
}

/// The keycaps as one string for a tooltip: "⌘K", or "Ctrl+K".
pub fn label(h: &Hotkey) -> String {
    keycaps(h).join(if mac() { "" } else { "+" })
}
