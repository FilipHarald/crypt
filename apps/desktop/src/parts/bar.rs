//! The band's shared controls: a quiet button, and Add account while the mail is the demo's.

use rune::{El, TextStyle, Tx, row, text};
use rune_kit::Kit;

use crate::host::Host;
use crate::mail::{Event, Mail, Overlay};
use crate::theme;

/// A quiet button in a band: hover fill, a soft fill while `on`, a name for screen readers.
pub fn button<S: Host>(k: &Kit, key: &str, label: &str, on: bool, content: El, event: Event) -> El {
    let i = theme::ink(k.dark);
    let b = row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(32.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(rune::Cursor::Pointer)
        .child(content)
        .on_press_tx(move |s: &mut S, tx: &mut Tx| s.send(event.clone(), tx));
    let b = k.interactive(b);
    if on { b.fill(i.pressed) } else { b }
}

/// "Add account", in the band while the mail on screen is the demo's: adding one's own is the
/// first thing to do, so it's in sight and one press away. Gone once an account is added.
pub fn add_account<S: Host>(k: &Kit, mail: &Mail, font: TextStyle) -> Option<El> {
    let dir = mail.directory();
    if !dir.ready || !dir.demo() {
        return None;
    }
    let i = theme::ink(k.dark);
    let open = matches!(mail.overlay(), Overlay::AddAccount { .. });
    let content = row().px(10.0).center_y().child(text("Add account").font(font).color(i.text).a11y_hidden());
    Some(button::<S>(k, "band-add-account", "Add account", open, content, Event::AddAccount))
}
