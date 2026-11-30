//! The right column: who the conversation under the cursor (or the open one) is with, the
//! latest conversations with them, and at its foot the accounts and Settings. It has a quiet
//! ground of its own and stays where it is when a conversation opens.

use rune::{El, Tx, col, el, row, text};
use rune_kit::Kit;

use super::{Chrome, zen};
use crate::app::App;
use crate::host::Host;
use crate::mail::{Event, Mail};
use crate::theme::{self, frame as f, ty, weight};

/// What rows' fills reach past the column's text.
const REACH: f32 = 10.0;

pub fn column(s: &App, k: &Kit, chrome: Chrome) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let (h, top) = zen::head(chrome.height);
    let band = row().key("aside-band").w_full().h(h).pt(top).pr(chrome.trailing).window_drag().a11y_hidden();
    let body = col().key("aside-body").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0).child(person(k, mail));
    col()
        .key("aside")
        .role("complementary")
        .label("Conversation details")
        .w(f::SIDE)
        .h_full()
        .min_h(0.0)
        .fill(i.sidebar)
        .child(band)
        .child(body)
        .child(foot(s, k))
}

fn person(k: &Kit, mail: &Mail) -> El {
    let i = theme::ink(k.dark);
    let mut body = col().key("person").w_full().pt(4.0).pb(24.0).transition(rune::Transition::none()).instant_changes();
    let Some((name, address)) = mail.person() else { return body };
    let same = address.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&name));
    let mut who = col().key("who").w_full().px(f::SIDE_PAD).gap(2.0).items_start().child(text(name.clone()).key("person-name").font(weight(ty::ROW, 600.0)).color(i.text).wrap().max_lines(2).selectable(true).role("heading").level(2).label(name));
    if let Some(a) = address.filter(|_| !same) {
        who = who.child(text(a).key("person-address").font(ty::UI).color(i.muted).truncate().w_full().selectable(true));
    }
    body = body.child(who);
    // Their files, in the attachment browser (parts/browse.rs), and their conversations, once both
    // are known: one landing after the other would move it.
    let Some(recent) = mail.person_recent().filter(|_| mail.browse_count().is_some()) else { return body };
    body = body.children(crate::parts::browse::aside_line(k, mail));
    if recent.is_empty() {
        return body;
    }
    let mut list = col().key("recent").role("list").label("Recent conversations").w_full().px(f::SIDE_PAD - REACH).pt(22.0);
    for s in recent {
        let subject = crate::words::subject(&s.facts.subject);
        let when = mail.clock().list_date(s.facts.date);
        let key = s.key.clone();
        list = list.child(
            row()
                .key(format!("recent-{}", crate::mail::key_str(&s.key)))
                .role("button")
                .label(format!("{subject}, {when}"))
                .w_full()
                .h(32.0)
                .px(REACH)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .focusable(true)
                .focus_ring(2.0, 0.0, i.accent)
                .hover(i.hover)
                .press(i.pressed)
                .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                .cursor(rune::Cursor::Pointer)
                .child(text(subject).font(ty::UI).color(i.text).truncate().grow(1.0).shrink().min_w(0.0).a11y_hidden())
                .child(text(when).font(ty::META).color(i.faint).a11y_hidden())
                .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::ActivateBeside(key.clone()), tx)),
        );
    }
    body.child(list)
}

/// The accounts by name (the one in view in stronger text), and Settings.
fn foot(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let dir = mail.directory();
    let mut names = col().key("accounts").grow(1.0).min_w(0.0);
    if !dir.demo() {
        for a in &dir.accounts {
            let Some(b) = dir.inbox_of(&a.info.id) else { continue };
            let scope = inbox_core::MailScope::Mailbox(inbox_core::model::MailboxId::new(b.id.clone()));
            let on = mail.route().scope == scope;
            let name = a.info.name.clone();
            names = names.child(
                row()
                    .key(format!("account-{}", a.info.id))
                    .role("button")
                    .label(format!("{name} inbox"))
                    .h(28.0)
                    .center_y()
                    .min_w(0.0)
                    .focusable(true)
                    .focus_ring(2.0, 2.0, i.accent)
                    .radius(6.0)
                    .hover_group()
                    .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                    .cursor(rune::Cursor::Pointer)
                    .child(text(name).font(ty::UI).color(if on { i.text } else { i.muted }).group_color(i.text).truncate().shrink().a11y_hidden())
                    .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::SetScope(scope.clone()), tx)),
            );
        }
    } else if let Some(add) = crate::parts::bar::add_account::<App>(k, mail, ty::UI) {
        names = names.child(row().ml(-10.0).child(add));
    }
    row().key("aside-foot").w_full().pl(f::SIDE_PAD).pr(14.0).pb(14.0).pt(8.0).items_end().child(names).child(el().w(8.0)).child(zen::settings_glyph(k, mail))
}
