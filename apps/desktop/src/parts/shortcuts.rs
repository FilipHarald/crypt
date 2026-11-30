//! The keyboard shortcuts sheet (?): every command the table (`mail::commands`) has a key for
//! where it was opened, in the table's groups and order, each its name as the command menu
//! says it and its keys as the menu shows them, quiet at the right. Read from the same table
//! the keys and the menu read, so what it says is what works. The Settings sheet's treatment:
//! raised, over the scrim, shown whole in one frame.
//!
//! Keys: it opens on its body, which takes them: J, K and the arrows scroll a row, Space and
//! Shift-Space a page; Escape or ? closes it; letters never reach the mailbox behind.

use std::cell::Cell;

use inbox_core::Group;
use rune::{El, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::host::Host;
use crate::keys;
use crate::mail::commands::Command;
use crate::mail::{Event, Mail, Overlay};
use crate::parts::{keycap, settings};
use crate::theme::{self, ty, weight};

/// The sheet's scroll viewport.
const KEY: &str = "shortcuts-scroll";
/// The same width as Settings.
const SHEET_W: f32 = 560.0;
/// A row; J and K scroll by one.
const ROW_H: f32 = 36.0;

thread_local! {
    /// Where the body is scrolled: (offset, end, viewport height).
    static SCROLL: Cell<Option<(f32, f32, f32)>> = const { Cell::new(None) };
    /// A scene's ask: open scrolled to the end.
    static TO_END: Cell<bool> = const { Cell::new(false) };
}

/// For a scene: the sheet open now is shown scrolled to its end.
pub fn open_at_end() {
    TO_END.set(true);
}

/// The commands it lists: those with a key or a pair, by group (in the order the table first
/// names each), each group in the table's order.
fn groups(mail: &Mail) -> Vec<(Group, Vec<Command>)> {
    let mut out: Vec<(Group, Vec<Command>)> = Vec::new();
    for c in mail.commands().into_iter().filter(|c| c.chord.is_some() || !c.keys.is_empty()) {
        match out.iter_mut().find(|(g, _)| *g == c.group) {
            Some((_, list)) => list.push(c),
            None => out.push((c.group, vec![c])),
        }
    }
    out
}

/// A command's row: its name, then its keys as quiet words; spoken "name, keys".
fn shortcut_row(k: &Kit, key: String, c: &Command) -> El {
    let i = theme::ink(k.dark);
    let (spoken, shown) = match (c.chord, c.keys.first()) {
        (Some(chord), _) => (chord.to_owned(), keycap::words(k, chord)),
        (None, Some(hk)) => (keys::label(hk), keycap::words_for(k, hk)),
        (None, None) => (String::new(), el()),
    };
    row()
        .key(key)
        .role("listitem")
        .label(format!("{}, {spoken}", c.label))
        .w_full()
        .h(ROW_H)
        .px(24.0)
        .gap(16.0)
        .center_y()
        .child(text(c.label.clone()).font(ty::CONTROL).color(i.text).truncate().grow(1.0).shrink().min_w(0.0).a11y_hidden())
        .child(shown)
}

/// The body scrolled by the keys: a row for J, K and the arrows, a page less two rows for
/// Space (Shift-Space back), as the reader pages.
fn scroll_keys<S: Host>(_s: &mut S, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    let (y, max, view) = SCROLL.get().unwrap_or((0.0, f32::INFINITY, 400.0));
    let page = (view - 2.0 * ROW_H).max(ROW_H);
    let to = match &ev.key {
        rune::Key::Down => y + ROW_H,
        rune::Key::Up => y - ROW_H,
        rune::Key::Text(t) if t == " " => {
            if ev.mods.shift {
                y - page
            } else {
                y + page
            }
        }
        rune::Key::Text(t) if t == "j" && !ev.mods.shift => y + ROW_H,
        rune::Key::Text(t) if t == "k" && !ev.mods.shift => y - ROW_H,
        _ => return false,
    };
    tx.scroll_to_instant(KEY, 0.0, to.clamp(0.0, max.max(0.0)));
    true
}

/// Mounts the sheet in `layer` while it's open; `height` is the window's.
pub fn sheet<S: Host>(k: &Kit, mail: &Mail, height: f32, layer: &mut Vec<El>) {
    if *mail.overlay() != Overlay::Shortcuts {
        // Each opening starts at the top.
        SCROLL.set(None);
        TO_END.set(false);
        return;
    }
    let i = theme::ink(k.dark);
    let title = crate::words::KEYBOARD_SHORTCUTS;
    let mut body = col().key("shortcuts-body").w_full().pt(8.0).pb(16.0);
    for (n, (group, commands)) in groups(mail).into_iter().enumerate() {
        let mut list = col().key(format!("shortcuts-list-{n}")).role("list").label(group.name()).w_full();
        for (m, c) in commands.iter().enumerate() {
            list = list.child(shortcut_row(k, format!("shortcut-{n}-{m}"), c));
        }
        body = body.child(settings::heading(k, &format!("shortcuts-group-{n}"), group.name())).child(list);
    }
    let head = row()
        .key("header")
        .w_full()
        .h(56.0)
        .px(24.0)
        .center_y()
        .justify_between()
        // The dialog carries the name; the title isn't said a second time.
        .child(text(title).key("title").font(weight(ty::ROW, 620.0).lh(22.0)).color(i.text).a11y_hidden())
        .child(if theme::frame::touch() { el() } else { keycap::chip(k, "Esc") });
    let safe = theme::frame::safe();
    let top = safe[0] + if height < 760.0 { 24.0 } else { 64.0 };
    // Opens on its body, as Settings does: the keys scroll it and nothing is armed.
    let scroll = col()
        .key(KEY)
        .w_full()
        .max_h((height - top - safe[2] - 24.0 - 57.0).max(200.0))
        // A scene's (open_at_end): held at the end from its first frame.
        .scroll(rune::ScrollSpec { stick_bottom: TO_END.get() })
        .scroll_edge_fade(16.0)
        .focusable(true)
        .tab_index(-1)
        .autofocus()
        .no_focus_ring()
        .on_scroll_offset(|at: rune::ScrollPos| SCROLL.set(Some((at.offset[1], at.max[1], at.viewport[1]))))
        .on_key(scroll_keys::<S>)
        .child(body.transition(rune::Transition::none()));
    let panel = col()
        .key("shortcuts-dialog")
        .role("dialog")
        .label(title)
        .w_full()
        .max_w(SHEET_W)
        .radius(14.0)
        .fill(i.raised)
        .border(1.0, i.edge)
        .clip_rounded(14.0)
        // Shown whole in one frame and gone in one; only the scrim under it fades.
        .transition(rune::Transition::none())
        .instant_changes()
        .modal(true, |s: &mut S| s.send_quiet(Event::CloseOverlay))
        .modal_click_outside(true)
        .child(head)
        .child(el().h(1.0).w_full().fill(i.rule).a11y_hidden())
        .child(scroll.transition(rune::Transition::none()));
    let panel = k.elevate(panel, &k.elevation.overlay);
    layer.push(el().key("shortcuts-scrim").absolute(0.0, 0.0).w_full().h_full().fill(k.c.scrim).token_motion(k.motion.overlay).a11y_hidden());
    layer.push(col().key("shortcuts-layer").absolute(0.0, 0.0).w_full().h_full().px(16.0).pt(top).items_center().transition(rune::Transition::none()).child(panel));
}
