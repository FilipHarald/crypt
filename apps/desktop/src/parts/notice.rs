//! The undo notice after an archive or delete: a raised sheet centred at the foot of the page
//! saying what happened to which conversation, with Undo and its key. A hairline along its foot
//! empties over the time it stays (`inbox_core::inbox::NOTICE_SECS`), then it closes.

use std::time::Duration;

use crate::mail::{Event, Mail, Notice, NoticeKind, UndoRef};
use rune::{Color, El, Transition, Tween, Tx, col, el, icon, row, text};
use rune_kit::Kit;

use crate::host::Host;
use crate::icons;
use crate::parts::keycap;
use crate::theme::{self, ty, weight};

/// The sheet's size: room for what happened, a subject and Undo.
const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 46.0;

/// How far it stands from the window's foot (clear of a phone's home indicator).
fn foot() -> f32 {
    28.0_f32.max(crate::theme::frame::safe()[2] + 8.0)
}

/// The room a list or reader leaves at its foot while the notice shows, so the notice covers
/// none of its rows: the notice, its 28 points from the window's foot, and a little air.
pub fn room(mail: &Mail) -> f32 {
    match mail.notice() {
        // Info wraps to two lines.
        Notice::Shown { kind: crate::mail::NoticeKind::Info, .. } => HEIGHT + 20.0 + foot() + 10.0,
        Notice::Shown { .. } => HEIGHT + foot() + 10.0,
        _ => 0.0,
    }
}

/// The bar that empties while the notice stays: a 2 point line inset along the sheet's foot,
/// clear of its rounded corners, running down to nothing.
pub fn timer(secs: f64, region: (f32, f32)) -> Tween<[f32; 4]> {
    let inset = 14.0;
    let w = sheet_width(region);
    Tween::linear([inset, HEIGHT - 4.0, w - 2.0 * inset, 2.0], [inset, HEIGHT - 4.0, 0.0, 2.0], Duration::from_secs_f64(secs))
}

/// The notice that switches sending on where the person asked to write: "Sending isn't switched
/// on yet." and Switch on sending; then the check's own steps (the one confirmation a test
/// message needs, its progress, how it went), the same check as Settings › Accounts.
#[allow(clippy::too_many_arguments)]
fn switch_on<S: Host>(k: &Kit, mail: &Mail, accounts: &crate::accounts::Accounts, id: u64, account: &str, then: crate::compose::Mode, thread: Option<inbox_api::Key>, region: (f32, f32)) -> El {
    use crate::accounts::{Action, CheckStage};
    let i = theme::ink(k.dark);
    let button = |key: &str, label: &str, strong: bool| {
        row()
            .key(key.to_owned())
            .role("button")
            .label(label.to_owned())
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .fill(if strong { i.chip } else { Color::TRANSPARENT })
            .focusable(true)
            .focus_ring(2.0, 1.0, i.accent)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
            .cursor(rune::Cursor::Pointer)
            .child(text(label.to_owned()).font(weight(ty::CONTROL, 520.0)).color(i.text).a11y_hidden())
    };
    let check = accounts.check.as_ref().filter(|c| c.account == account && c.then.is_some());
    let dir = mail.directory();
    let to_name = check.and_then(|c| dir.account(&c.to)).map_or(String::new(), |a| a.info.name.clone());
    let (words, ink, buttons): (String, Color, Vec<El>) = match check.map(|c| &c.stage) {
        None => {
            let (account, b) = (account.to_owned(), button("switch-on-sending", crate::words::SWITCH_ON_SENDING, true));
            (crate::compose::CANT_SEND.to_owned(), i.text, vec![k.interactive(b).on_press_tx(move |s: &mut S, tx: &mut Tx| s.send(Event::SwitchOnSending { account: account.clone(), then, thread: thread.clone() }, tx))])
        }
        Some(CheckStage::Confirm) => {
            let to_self = check.is_some_and(|c| c.to == c.account);
            let words = if to_self { crate::words::CHECK_SELF.to_owned() } else { crate::words::fill("This sends a test message from this account to {to}, another account of yours.", &[("to", &to_name)]) };
            (
                words,
                i.text,
                vec![
                    k.interactive(button("notice-run-check", "Send the test", true)).on_press_tx(|s: &mut S, tx: &mut Tx| s.account(Action::RunCheck, tx)),
                    k.interactive(button("notice-cancel-check", "Cancel", false)).on_press_tx(|s: &mut S, tx: &mut Tx| s.account(Action::CancelCheck, tx)),
                ],
            )
        }
        Some(CheckStage::Allowing) => ("To go on, allow changes for this account in Google.".to_owned(), i.text, vec![k.interactive(button("notice-cancel-check", "Cancel", false)).on_press_tx(|s: &mut S, tx: &mut Tx| s.account(Action::CancelCheck, tx))]),
        Some(CheckStage::Running { words, .. }) => (words.clone(), i.muted, Vec::new()),
        Some(CheckStage::Done { ok: true, words }) => (words.clone(), i.text, Vec::new()),
        Some(CheckStage::Done { ok: false, words }) => {
            let account = account.to_owned();
            (
                words.clone(),
                k.c.danger.fg,
                vec![
                    k.interactive(button("notice-retry-check", "Try again", true)).on_press_tx(move |s: &mut S, tx: &mut Tx| s.account(Action::SwitchOn(account.clone()), tx)),
                    k.interactive(button("notice-cancel-check", "Cancel", false)).on_press_tx(|s: &mut S, tx: &mut Tx| s.account(Action::CancelCheck, tx)),
                ],
            )
        }
    };
    let sheet = row()
        .key(format!("notice-{id}"))
        .role("status")
        .label(words.clone())
        .w(sheet_width(region))
        .min_h(HEIGHT)
        .py(10.0)
        .pl(16.0)
        .pr(7.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(i.raised)
        .child(text(words).key("notice-text").font(ty::UI).color(ink).wrap().grow(1.0).shrink().min_w(0.0))
        .children(buttons);
    let sheet = k.elevate(sheet, &k.elevation.overlay);
    let (x, w) = if region.1 >= 280.0 + 24.0 { region } else { (0.0, f32::MAX) };
    let layer = col().key("notice-layer").role("region").label("Notifications").absolute(x, 0.0).h_full().justify_end().items_center().pb(foot()).child(sheet);
    if w == f32::MAX { layer.w_full() } else { layer.w(w) }
}

/// The notice's width in its pane: its own, or as the pane allows (a 440 pt list: 416).
pub fn sheet_width(region: (f32, f32)) -> f32 {
    if region.1 >= 280.0 + 24.0 { WIDTH.min(region.1 - 24.0) } else { WIDTH }
}

pub fn notice<S: Host>(k: &Kit, mail: &Mail, accounts: &crate::accounts::Accounts, timer: Option<&Tween<[f32; 4]>>, region: (f32, f32)) -> Option<El> {
    // Under a sheet (one up from before it opened) it isn't drawn over the sheet's own words.
    if matches!(mail.overlay(), crate::mail::Overlay::Settings | crate::mail::Overlay::AddAccount { .. } | crate::mail::Overlay::DeleteLabel { .. }) {
        return None;
    }
    // A send check started where the person asked to write holds this place until it ends,
    // whatever notice came meanwhile (new mail, another action's): the steps can't be lost.
    // A check started from a notice keeps that place while it asks something of the person (the
    // confirmation, allowing changes, a failure's Try again). While it runs it shows there only
    // when no other notice is up: another action's notice (a delete's Undo) comes first.
    if let Some(c) = accounts.check.as_ref()
        && let Some(then) = c.then
    {
        let asks = matches!(c.stage, crate::accounts::CheckStage::Confirm | crate::accounts::CheckStage::Allowing | crate::accounts::CheckStage::Done { ok: false, .. });
        let free = matches!(mail.notice(), Notice::None | Notice::Shown { undo: UndoRef::SwitchOn { .. }, .. });
        if asks || free {
            return Some(switch_on::<S>(k, mail, accounts, 0, &c.account.clone(), then, c.thread.clone(), region));
        }
    }
    let Notice::Shown { id, kind, text: what, subject, undo, .. } = mail.notice() else { return None };
    // Sending off where the person asked to write: the send check, here, in the notice's place.
    if let UndoRef::SwitchOn { account, then, thread } = undo {
        return Some(switch_on::<S>(k, mail, accounts, *id, account, *then, thread.clone(), region));
    }
    let i = theme::ink(k.dark);
    let glyph = match kind {
        NoticeKind::Archived => &icons::ARCHIVE,
        NoticeKind::Deleted => &icons::TRASH,
        NoticeKind::Failed => &icons::CLOSE,
        NoticeKind::Sent => &icons::ENVELOPE,
        NoticeKind::Undone => &icons::REPLY,
        NoticeKind::Elsewhere => &icons::ARCHIVE,
        NoticeKind::Starred => &rune_kit::glyphs::STAR,
        NoticeKind::Marked => &icons::ENVELOPE_OPEN,
        NoticeKind::Info => &icons::TRAY,
    };
    // One conversation is named; several are counted in the text.
    let subject = subject.clone();
    let allow = match undo {
        UndoRef::Allow(account) => Some(account.clone()),
        _ => None,
    };
    // A sentence worth reading wraps to a second line rather than run out of its box: an Info
    // one, the read-only sentence beside Allow changes (round 12), and what didn't happen
    // (7W8: which account's server didn't take its part ran past the window).
    let wraps = matches!(kind, NoticeKind::Info | NoticeKind::Failed) || allow.is_some();
    // The rule: a notice that describes something still undoable offers Undo, and only then.
    // Its UndoRef says so: an action's (Pending, Ready), a held send, a discarded draft, a label
    // change. Notices about something already final (a failure that changed nothing, an undo, a
    // fact from elsewhere, a state) carry UndoRef::None; a late notice about an action passes its
    // op (Mail::show_late_notice_about), which offers Undo while that action is what Undo takes
    // back now.
    let undo = matches!(undo, UndoRef::Pending(_) | UndoRef::Ready(_) | UndoRef::Send(_) | UndoRef::Discard | UndoRef::DiscardQuiet | UndoRef::Removal | UndoRef::Label(_)).then_some(());
    let label = match &subject {
        Some(s) => format!("{what}: {s}"),
        None => what.clone(),
    };
    // A label's name can be long: the words cut with "…" at the sheet's end rather than push
    // Undo out of it (54), and with no subject they take the room before Undo and cut there.
    let mut what_el = text(what.clone()).font(weight(ty::CONTROL, 560.0)).color(i.text);
    what_el = if wraps { what_el.wrap().max_lines(2) } else { what_el.truncate() };
    what_el = what_el.shrink().min_w(0.0);
    if subject.is_none() {
        what_el = what_el.grow(1.0);
        if !wraps {
            what_el = what_el.help(what.clone());
        }
    }
    what_el = what_el.a11y_hidden();
    let mut sheet = row()
        .key(format!("notice-{id}"))
        .role("status")
        .label(label)
        // As wide as it is, or as its pane allows (a 440 pt list: 416).
        .w(sheet_width(region))
        // A sentence worth reading (Info) wraps to a second line rather than run out of its box.
        .min_h(HEIGHT)
        .py(if wraps { 10.0 } else { 0.0 })
        .pl(16.0)
        .pr(7.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(i.raised)
        .border(1.0, i.edge)
        // One notice takes another's place in a frame: words never fade through words.
        .transition(Transition::none())
        .child(icon(glyph, 15.0).color(i.muted).a11y_hidden())
        .child(what_el);
    if !wraps {
        sheet = sheet.h(HEIGHT);
    }
    if let Some(s) = subject {
        sheet = sheet.child(text(s).font(ty::CONTROL).color(i.muted).truncate_fade().grow(1.0).shrink().min_w(0.0).a11y_hidden());
    }
    if undo.is_some() {
        let b = row()
            .key("undo")
            .role("button")
            .label("Undo")
            .shortcut_hint("Z")
            .h(32.0)
            .pl(10.0)
            .pr(if crate::theme::frame::touch() { 10.0 } else { 7.0 })
            .gap(8.0)
            .center_y()
            .radius(8.0)
            .focusable(true)
            .focus_ring(2.0, 1.0, i.accent)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT).cursor(rune::Cursor::Pointer)
            .child(text("Undo").font(weight(ty::CONTROL, 520.0)).color(i.text).a11y_hidden())
            .children((!crate::theme::frame::touch()).then(|| keycap::chip(k, "Z")))
            .on_press_tx(|s: &mut S, tx: &mut Tx| s.send(Event::Undo, tx));
        sheet = sheet.child(k.interactive(b));
    }
    // The open conversation left the mailbox elsewhere: go on to the next one.
    if let UndoRef::GoOn(next) = mail.notice_undo() {
        let next = next.clone();
        let b = row()
            .key("go-on")
            .role("button")
            .label("Next conversation")
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .focusable(true)
            .focus_ring(2.0, 1.0, i.accent)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT).cursor(rune::Cursor::Pointer)
            .child(text("Next").font(weight(ty::CONTROL, 520.0)).color(i.text).a11y_hidden())
            .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                s.send(Event::DismissNotice, tx);
                s.send(Event::Activate(next.clone()), tx);
            });
        sheet = sheet.child(k.interactive(b));
    }
    if let Some(account) = allow {
        // No Archive folder known yet: its action chooses one (the same step).
        let words = if what == crate::words::NO_ARCHIVE_FOLDER || what == crate::words::NO_TRASH_FOLDER { crate::words::CHOOSE_FOLDER } else { crate::words::ALLOW_CHANGES };
        let b = row()
            .key("allow-changes")
            .role("button")
            .label(words)
            .h(32.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .focusable(true)
            .focus_ring(2.0, 1.0, i.accent)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT).cursor(rune::Cursor::Pointer)
            .child(text(words).font(weight(ty::CONTROL, 520.0)).color(i.text).a11y_hidden())
            .on_press_tx(move |s: &mut S, tx: &mut Tx| s.send(Event::AllowChanges(account.clone()), tx));
        sheet = sheet.child(k.interactive(b));
    }
    // The bar counts down the time to undo; a sentence to read (Info) has nothing to undo.
    // The bar counts down the time to undo: only beside Undo (62: "Draft saved" ran it with
    // nothing to undo).
    if let Some(t) = timer.filter(|_| *kind != NoticeKind::Info && undo.is_some()) {
        sheet = sheet.child(el().key("timer").absolute(0.0, 0.0).size(sheet_width(region), 2.0).radius(1.0).fill(k.alpha(i.text, if k.dark { 0.28 } else { 0.18 })).live_rect(t).a11y_hidden());
    }
    let sheet = k.elevate(sheet, &k.elevation.overlay);
    // Centred in its pane (region: left edge and width); narrower than the notice, it keeps to
    // the window.
    let (x, w) = if region.1 >= 280.0 + 24.0 { region } else { (0.0, f32::MAX) };
    let layer = col().key("notice-layer").role("region").label("Notifications").absolute(x, 0.0).h_full().justify_end().items_center().pb(foot()).child(sheet);
    Some(if w == f32::MAX { layer.w_full() } else { layer.w(w) })
}
