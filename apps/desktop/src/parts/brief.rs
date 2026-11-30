//! The morning brief: from the first look at the inbox each morning until noon, one quiet
//! paragraph under the band. Who wrote since last night, what's on today (invitations, reminders
//! coming back), and who's still waiting on the person's answer from before, each part a link
//! that opens its mail. Put away with its close button, it stays away for the rest of the day.

use std::ops::Range;

use inbox_api::know::{Morning, Named};
use rune::{El, Link, LinkPaint, Span, Tx, icon, rich, row};
use rune_kit::{Kit, glyphs};

use crate::app::App;
use crate::host::Host;
use crate::mail::know::KnowEvent;
use crate::mail::{Event, Item};
use crate::theme::{self, frame as f, ty};

/// The link that opens the conversations waiting on the person.
const WAITING: &str = "waiting";

/// A name as it's said in passing: the first word of it.
fn first(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name).trim_end_matches(',')
}

/// "A", "A and B", "A, B and C".
fn joined(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The brief's words, with the ranges that open something and what they open.
fn words(m: &Morning, clock: &inbox_core::LocalClock) -> (String, Vec<(Range<usize>, String)>) {
    let mut t = String::new();
    let mut links: Vec<(Range<usize>, String)> = vec![];
    // Each linked part is pushed with its range; the glue between them is plain.
    let sentence = |t: &mut String, links: &mut Vec<(Range<usize>, String)>, lead: &str, parts: Vec<(String, String)>, tail: &str| {
        if !t.is_empty() {
            t.push(' ');
        }
        t.push_str(lead);
        let n = parts.len();
        for (i, (said, id)) in parts.into_iter().enumerate() {
            if i > 0 {
                t.push_str(if i + 1 == n { " and " } else { ", " });
            }
            let start = t.len();
            t.push_str(&said);
            links.push((start..t.len(), id));
        }
        t.push_str(tail);
    };
    let id = |n: &Named| n.key.row_key();
    if m.overnight_total > 0 {
        let more = m.overnight_total.saturating_sub(m.overnight.len());
        let names: Vec<(String, String)> = m.overnight.iter().map(|n| (first(&n.who).to_owned(), id(n))).collect();
        let tail = match more {
            0 => " wrote.".to_owned(),
            1 => ", and one more.".to_owned(),
            n => format!(", and {n} more."),
        };
        // With more after them, every name is a list item: "Sasha, Marcus, Priya, and 3 more."
        if more > 0 {
            if !t.is_empty() {
                t.push(' ');
            }
            t.push_str("Since last night: ");
            for (i, (said, link)) in names.into_iter().enumerate() {
                if i > 0 {
                    t.push_str(", ");
                }
                let start = t.len();
                t.push_str(&said);
                links.push((start..t.len(), link));
            }
            t.push_str(&tail);
        } else {
            sentence(&mut t, &mut links, "Since last night, ", names, &tail);
        }
    }
    if !m.today.is_empty() {
        let events: Vec<(String, String)> = m.today.iter().map(|n| (format!("{} at {}", if n.who.trim().is_empty() { crate::words::subject(&n.subject) } else { n.who.trim().to_owned() }, clock.time(n.at_ms)), id(n))).collect();
        sentence(&mut t, &mut links, "Today: ", events, ".");
    }
    if !m.back.is_empty() {
        let back: Vec<(String, String)> = m.back.iter().map(|n| (crate::words::subject(&n.subject), id(n))).collect();
        let when = joined(&m.back.iter().map(|n| clock.time(n.at_ms)).collect::<Vec<_>>());
        let verb = if back.len() == 1 { "comes" } else { "come" };
        sentence(&mut t, &mut links, "", back, &format!(" {verb} back at {when}."));
    }
    if m.waiting_total > 0 {
        // "Still waiting on your answer: Juliet, Grace, and 3 more." The phrase opens them all.
        if !t.is_empty() {
            t.push(' ');
        }
        t.push_str("Still ");
        let start = t.len();
        t.push_str("waiting on your answer");
        links.push((start..t.len(), WAITING.to_owned()));
        t.push_str(": ");
        let more = m.waiting_total.saturating_sub(m.waiting.len());
        let names: Vec<(String, String)> = m.waiting.iter().map(|n| (first(&n.who).to_owned(), id(n))).collect();
        let n = names.len();
        for (i, (said, link)) in names.into_iter().enumerate() {
            if i > 0 {
                t.push_str(if more == 0 && i + 1 == n { " and " } else { ", " });
            }
            let start = t.len();
            t.push_str(&said);
            links.push((start..t.len(), link));
        }
        t.push_str(&match more {
            0 => ".".to_owned(),
            1 => ", and one more.".to_owned(),
            n => format!(", and {n} more."),
        });
    }
    (t, links)
}

/// The brief, while it's the morning and it has something to say.
pub fn block(s: &App, k: &Kit) -> Option<El> {
    let mail = &s.mail;
    if mail.picking() {
        return None;
    }
    let m = mail.morning()?;
    let i = theme::ink(k.dark);
    let (said, links) = words(m, mail.clock());
    let spans: Vec<Span> = links.iter().map(|(r, _)| Span::new(r.start, r.end).color(i.text)).collect();
    let mut t = rich(said.clone(), spans).key("brief-words").font(ty::UI).color(i.muted).w_full().grow(1.0).shrink().min_w(0.0).label(said);
    for (r, id) in &links {
        t = t.link(Link::new(r.clone(), id.clone()).hover(LinkPaint::new().underline(i.text)));
    }
    let keys: Vec<(String, inbox_api::Key)> = m.overnight.iter().chain(&m.today).chain(&m.back).chain(&m.waiting).map(|n| (n.key.row_key(), n.key.clone())).collect();
    t = t.on_link(move |s: &mut App, id: &str, tx: &mut Tx| {
        if id == WAITING {
            s.send(Event::FindWith("is:unanswered".to_owned()), tx);
        } else if let Some((_, key)) = keys.iter().find(|(k, _)| k == id) {
            s.send(Event::Activate(Item::Thread(key.clone())), tx);
        }
    });
    let close = row()
        .key("brief-close")
        .role("button")
        .label("Hide until tomorrow")
        .help("Hide until tomorrow")
        .w(28.0)
        .h(28.0)
        .center()
        .radius(7.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(rune::Cursor::Pointer)
        .child(icon(&glyphs::CLOSE, 12.0).color(i.faint).group_color(i.muted).a11y_hidden())
        .on_press_tx(|s: &mut App, tx: &mut Tx| s.send(Event::Know(KnowEvent::PutAway), tx));
    Some(row().key("brief").role("note").w_full().pl(f::text_x()).pr(f::end() - 6.0).pt(2.0).pb(12.0).gap(12.0).items_start().child(t).child(k.interactive(close).mt(-4.0)))
}
