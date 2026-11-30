//! The default layout's rows. A list with room sets each conversation on one line: the unread
//! dot, who it's from (and how many messages), the subject and the start of the newest message,
//! its marks and its time. A list beside a conversation sets three: who and when, the subject,
//! and the start of the message. Unread shows twice: the dot and heavier type. Days part the
//! list under quiet headings.

use inbox_core::Density;
use inbox_api::Summary;
use rune::{El, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::{RowLook, RowState, dot, snippet, thread_label};
use crate::host::Host;
use crate::icons;
use crate::mail::{Item, Mail};
use crate::parts::actions::hover_actions;
use crate::theme::{self, frame as f, ty, weight};

/// The time's column on a one-line row.
const TIME: f32 = 68.0;
/// Which of the person's addresses a conversation came to, before its time.
const ARRIVED: f32 = 116.0;
/// Between a one-line row's sender and its subject.
const GAP: f32 = 24.0;

/// How far density moves a measure: `by` less when compact, more when roomy.
fn step(d: Density, by: f32) -> f32 {
    match d {
        Density::Compact => -by,
        Density::Default => 0.0,
        Density::Roomy => by,
    }
}

/// A conversation's row: one line in 40 points (36 compact, 46 roomy); on a phone's width two
/// (who and when, then the subject and the message's start) in 62 (58, 68).
pub fn row_height(d: Density, two: bool) -> f32 {
    let by = match d {
        Density::Compact => -4.0,
        Density::Default => 0.0,
        Density::Roomy => 6.0,
    };
    if two { 62.0 + by } else { 40.0 + by }
}

thread_local! {
    static KEYS_DRIVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The keys are moving the cursor: rows built now show no hover (fill or quick actions), so a
/// still pointer's row doesn't look like a second cursor.
pub fn set_keys_driving(on: bool) {
    KEYS_DRIVING.with(|k| k.set(on));
}

/// The row's surface: inset from the pane's edges, a faint fill on the cursor's row, a step
/// quieter while the keys are in the conversation beside it.
fn frame(k: &Kit, height: f32, state: RowState, content: El) -> El {
    let i = theme::ink(k.dark);
// The row's words are its label (thread_label); its parts, and the hover-only Archive and
    // Star, aren't read again one by one (appearance 42). The keys and the menu do what they do.
    let mut inner = row().key("row").w_full().h(height).pl(f::pad()).pr(f::end() - f::inset()).radius(8.0).cursor(rune::Cursor::Pointer).child(content.a11y_hidden());
    // The fill is the cursor's alone; under the pointer the quick actions still show, once it
    // has moved since the keys did.
    if !KEYS_DRIVING.with(std::cell::Cell::get) {
        inner = inner.hover_group().hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT);
    }
    inner = match state {
        RowState::Rest => inner,
        RowState::Selected => inner.fill(i.hover),
        RowState::Focused => inner.fill(i.selected),
    };
    // A row is gone the frame it's removed, never fading under the row that takes its place
    // (appearance 3); the rows below still slide up.
    col().w_full().px(f::inset()).child(inner).transition(rune::Transition::none())
}

/// A conversation's quiet marks: a draft waiting, an attachment, starred, and its account where
/// several are in view.
fn marks(k: &Kit, mail: &Mail, t: &Summary, look: RowLook) -> El {
    let i = theme::ink(k.dark);
    let mut r = row().key("marks").gap(8.0).center_y().a11y_hidden();
    // A message on its way in it, or one that may not have gone.
    match mail.sending_in(&t.key) {
        Some(crate::mail::SendingState::Holding) => r = r.child(text("Sending…").key("sending").font(weight(ty::META, 520.0)).color(i.muted)),
        Some(crate::mail::SendingState::Waiting) => r = r.child(text("Waiting to send").key("sending").font(weight(ty::META, 520.0)).color(i.muted).help("It goes when the account can be reached. Open Sent to edit it.")),
        // A reply waiting for its time: quiet, as one on its way (it isn't in doubt).
        Some(crate::mail::SendingState::Scheduled) => r = r.child(text(crate::words::SCHEDULED).key("sending").font(weight(ty::META, 520.0)).color(i.muted).help(crate::words::SCHEDULED_MARK_HELP)),
        Some(_) => r = r.child(text("Not sure it was sent").key("sending").font(weight(ty::META, 560.0)).color(k.c.danger.fg).help("Check again from Drafts.")),
        None if t.facts.draft || mail.has_draft(&t.key) => r = r.child(crate::parts::compose::draft_word(k)),
        None => {}
    }
    // A fresh sign-in code, or a smart card's glyph (parts/glance.rs).
    r = r.children(crate::parts::glance::row_mark(k, mail, t));
    if t.facts.attachment {
        r = r.child(icon(&icons::PAPERCLIP, 14.0).color(i.faint));
    }
    if t.facts.starred {
        r = r.child(icon(&glyphs::STAR_FILLED, 13.0).color(i.muted));
    }
    if look.marks
        && let Some(a) = mail.directory().account(&t.key.account)
    {
        r = r.child(row().w(14.0).justify_end().child(text(crate::parts::mark::mark_of(a)).key("account").font(ty::META).color(i.faint).help(a.info.name.clone())));
    }
    r
}

/// Its time: the clock today, the weekday this week, the date before that. Never bold: unread
/// shows in the dot and the sender's weight alone.
/// `headed`: the row sits under a day heading (a mailbox's list, not search's results).
fn time(k: &Kit, mail: &Mail, t: &Summary, headed: bool) -> El {
    let i = theme::ink(k.dark);
    let words = if headed { row_date(mail.clock(), t.facts.date) } else { mail.clock().list_date(t.facts.date) };
    text(words).key("time").font(ty::META).color(i.muted).a11y_hidden()
}

/// A row's date under its day heading: the time under a heading that names one day (Today,
/// Yesterday), a weekday or a date only under one that spans several ("Earlier this week", a
/// month): never a column of the same "Wed" (appearance 83). The same calendar days as the
/// headings (day_start), so it holds across midnight and a clock change.
pub fn row_date(clock: &inbox_core::time::LocalClock, date: i64) -> String {
    let (yesterday, today) = (clock.day_start(clock.now_ms, -1), clock.day_start(clock.now_ms, 0));
    if date >= yesterday && date < today { clock.time(date) } else { clock.list_date(date) }
}

/// Who it's from (the whole address on hover), with how many messages it holds, or how many
/// of them are new where more than one is.
fn sender(k: &Kit, t: &Summary, marks: Marks, sent: bool, matched_address: Option<&str>) -> El {
    let i = theme::ink(k.dark);
    let n = t.facts.messages;
    // A search that matched only an address shows that address where the name would be.
    let (words, address) = match matched_address {
        Some(a) => (a.to_owned(), None),
        None if sent => super::sent_to(t),
        None => super::who(t),
    };
    // Only the engine's ranges, where the row shows the string they're into: from: marks the
    // sender and nothing else, and an operator still being typed marks nothing (appearance 54).
    let spans = match marks.matches {
        Some(m) if matched_address.is_some() => m.addresses.iter().find(|a| Some(a.address.as_str()) == matched_address).map(|a| ranged(k, &words, &a.ranges, 0)).unwrap_or_default(),
        Some(m) if words == t.facts.sender => ranged(k, &words, &m.sender, 0),
        Some(m) if words == t.participants => ranged(k, &words, &m.participants, 0),
        _ => Vec::new(),
    };
    let mut name = text(words).spans(spans).font(weight(ty::ROW, if t.facts.unread && !sent { 510.0 } else { 400.0 })).color(i.text).truncate().shrink();
    if let Some(a) = address {
        name = name.help(a);
    }
    let count = if t.facts.unread_count > 1 && !sent {
        Some(text(format!("{} new", t.facts.unread_count)).font(weight(ty::META, 520.0)).color(i.muted))
    } else {
        (n > 1).then(|| text(n.to_string()).font(ty::META).color(i.faint))
    };
    row().key("sender").gap(6.0).center_y().min_w(0.0).child(name).children(count)
}

/// The time's column: the time, and in its place under the pointer Done and Remind me. Nothing
/// else in the row moves or goes. Not under a finger, which couldn't see what it pressed.
fn time_column<S: Host>(k: &Kit, mail: &Mail, t: &Summary, headed: bool, state: RowState) -> El {
    let slot = row().key("meta").w(TIME).h_full().center_y().justify_end();
    let time = time(k, mail, t, headed);
    let (done, remind) = (mail.rights(&t.key).archive, !mail.picking() && mail.can_remind(&t.key));
    // A fresh sign-in code's row offers Copy code in Remind me's place (parts/glance.rs).
    let copy = crate::parts::glance::copy_quick::<S>(k, mail, t);
    let remind = remind && copy.is_none();
    // Contributed commands shown under the pointer (contributed.rs), before Done and Remind me.
    let more = crate::parts::agents::hover_buttons::<S>(k, mail, &t.key);
    if f::touch() || !(done || remind || copy.is_some() || more.is_some()) {
        return slot.child(time);
    }
    let quick = hover_actions::<S>(k, &Item::Thread(t.key.clone()), done, remind);
    let quick = match copy {
        Some(c) => row().center_y().child(c).child(quick),
        None => quick,
    };
    let quick = crate::parts::agents::beside(k, more, quick, state).pin(None, Some(0.0), Some(-6.0), Some(0.0)).group_opacity(0.0, 1.0);
    slot.child(time.group_opacity(1.0, 0.0)).child(quick)
}

/// Whether the rows keep a column for which of the person's addresses mail came to: with room
/// for it, where an account in view has several.
pub fn arrival_column(mail: &Mail) -> bool {
    if f::width() < 1000.0 {
        return false;
    }
    let several = |a: &inbox_api::Account| a.identities.len() > 1;
    match mail.directory().account_of(&mail.route().scope) {
        Some(a) => several(a),
        None => mail.directory().accounts.iter().any(several),
    }
}

/// The room a one-line row's subject and preview share, from the list's width as last laid out
/// (0: not known yet). The dot, sender, gaps, marks and time take the rest.
pub fn one_line_room(arrival: bool) -> f32 {
    let arrival = if arrival { ARRIVED + 12.0 } else { 0.0 };
    f::width() - f::text_x() - f::sender() - GAP - 16.0 - TIME - 12.0 - 48.0 - arrival - f::end()
}

pub fn thread_row<S: Host>(k: &Kit, mail: &Mail, t: &Summary, look: RowLook, state: RowState) -> El {
    thread_row_marked::<S>(k, mail, t, look, state, Marks::default())
}

/// Where a search result is marked: the engine's match ranges, per field.
#[derive(Clone, Copy, Default)]
pub struct Marks<'a> {
    pub matches: Option<&'a inbox_api::Matches>,
}

/// The engine's byte ranges into `text` (less `shift` bytes trimmed off its start) as quiet
/// tinted spans, any that don't fall on characters left out.
pub fn ranged(k: &Kit, text: &str, ranges: &[(usize, usize)], shift: usize) -> Vec<rune::Span> {
    let tint = k.alpha(theme::ink(k.dark).accent, if k.dark { 0.28 } else { 0.18 });
    ranges
        .iter()
        .filter_map(|&(s, e)| {
            let (s, e) = (s.checked_sub(shift)?, e.checked_sub(shift)?.min(text.len()));
            (s < e && text.is_char_boundary(s) && text.is_char_boundary(e)).then(|| rune::Span { bg: Some(tint), bg_pad: 1.0, ..rune::Span::new(s, e) })
        })
        .collect()
}


/// A picked row's check where its unread dot would be.
fn pick_or_dot(k: &Kit, picked: bool, unread: bool) -> El {
    if picked {
        let i = theme::ink(k.dark);
        return row().key("dot").w(f::dot()).min_w(f::dot()).h(20.0).center().a11y_hidden().child(rune::icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).key("pick-check").color(i.accent).transition(rune::Transition::none()));
    }
    dot(k, unread, [f::dot(), 20.0], 7.0)
}

/// Why a search result matched when nothing its row shows says so.
pub enum Unseen {
    /// Only in this address of someone who wrote in it: it shows in the sender's place.
    Address(String),
    /// Only in the address of someone it went to: said where the preview is, the sender in place.
    To(String, Vec<(usize, usize)>),
    /// Only further in the message's text: the preview says so.
    Text,
}

impl Unseen {
    fn address(&self) -> Option<&str> {
        match self {
            Unseen::Address(a) => Some(a),
            Unseen::To(..) | Unseen::Text => None,
        }
    }
}

/// A result whose engine ranges mark nothing the row shows, and whose words aren't in it
/// either: the address a word is in, else the message's text. When the engine gives address
/// and body ranges, they replace this guess here and only here.
fn unseen(t: &Summary, found: &Marks, sent: bool) -> Option<Unseen> {
    let _ = t;
    let m = found.matches?;
    if !(m.subject.is_empty() && m.sender.is_empty() && m.participants.is_empty() && m.preview.is_empty()) {
        return None;
    }
    // Why it matched, as the engine says (Matches.addresses and .body), not the app's guess.
    if let Some(a) = m.addresses.first() {
        return Some(if a.sender || sent { Unseen::Address(a.address.clone()) } else { Unseen::To(a.address.clone(), a.ranges.clone()) });
    }
    m.body.as_ref().map(|_| Unseen::Text)
}

/// A conversation's row with search's matched words marked.
pub fn thread_row_marked<S: Host>(k: &Kit, mail: &Mail, t: &Summary, look: RowLook, state: RowState, found: Marks) -> El {
    let i = theme::ink(k.dark);
    // Sent counts nothing as unread (W6).
    let unread = t.facts.unread && !mail.in_sent();
    let subject_font = ty::ROW;
    let subject = crate::words::subject(&t.facts.subject);
    let why = unseen(t, &found, mail.in_sent());
    // Matched further in the message: the engine's excerpt of it, with its words marked.
    let excerpt = match (&why, found.matches.and_then(|m| m.body.as_ref())) {
        (Some(Unseen::Text), Some(e)) => Some(e),
        _ => None,
    };
    let preview = match (excerpt, &why) {
        (Some(e), _) => e.text.clone(),
        (None, Some(Unseen::To(a, _))) => format!("To {a}"),
        _ => snippet(t).to_owned(),
    };
    let (subject_marks, preview_marks) = match found.matches {
        Some(_) if matches!(why, Some(Unseen::To(..))) => {
            let Some(Unseen::To(_, ranges)) = &why else { unreachable!() };
            let after: Vec<(usize, usize)> = ranges.iter().map(|(s, e)| (s + 3, e + 3)).collect();
            (Vec::new(), ranged(k, &preview, &after, 0))
        }
        Some(_) if excerpt.is_some() => (Vec::new(), excerpt.map(|e| ranged(k, &preview, &e.ranges, 0)).unwrap_or_default()),
        Some(m) => {
            // The row shows the preview trimmed; the ranges count from its untrimmed start.
            let shift = t.facts.preview.len() - t.facts.preview.trim_start().len();
            // The engine marks each field by the words that searched it (round 5): plain words
            // everywhere, from: only the sender, subject: only the subject. The app's own
            // filter by the plain words is gone.
            (ranged(k, &subject, &m.subject, 0), ranged(k, &preview, &m.preview, shift))
        }
        None => (Vec::new(), Vec::new()),
    };
    let height = row_height(look.density, look.narrow);
    let content = if look.narrow {
        let top = row()
            .key("top")
            .w_full()
            .h(21.0)
            .gap(10.0)
            .center_y()
            .child(sender(k, t, found, mail.in_sent(), why.as_ref().and_then(Unseen::address)).grow(1.0).shrink())
            .child(row().gap(10.0).center_y().child(marks(k, mail, t, look)).child(time(k, mail, t, found.matches.is_none())));
        // Clipped, so a matched word's tint ends with the text it marks (2R4).
        let text_col = col()
            .key("text")
            .grow(1.0)
            .min_w(0.0)
            .clip_rounded(0.0)
            .gap(1.0)
            .child(top)
            .child(
                row()
                    .key("line")
                    .w_full()
                    .gap(8.0)
                    .child(text(subject).key("subject").font(subject_font).color(i.text).spans(subject_marks).truncate().shrink())
                    .child(text(preview).key("snippet").font(subject_font).color(i.faint).spans(preview_marks).truncate_fade().grow(1.0).shrink().min_w(0.0)),
            );
        row().key("body").w_full().h_full().pt((height - 41.0) / 2.0).items_start().child(pick_or_dot(k, mail.is_picked(&t.key), unread)).child(text_col)
    } else {
        // The preview where it has room to say something: under about 120 pt beside the subject
        // it's left out rather than cut to a word ("Merg", "Th": appearance 61).
        let arrival = arrival_column(mail);
        let room = one_line_room(arrival);
        let subject_w = rune::text::measure(&subject, &[], subject_font, None).0;
        let preview_fits = room <= 0.0 || room - subject_w - 10.0 >= 120.0;
        let line = row()
            .key("line")
            .grow(1.0)
            .min_w(0.0)
            .clip_rounded(0.0)
            .gap(10.0)
            .center_y()
            .child(text(subject).key("subject").font(subject_font).color(i.text).spans(subject_marks).truncate_fade().shrink())
            .children(preview_fits.then(|| text(preview).key("snippet").font(subject_font).color(i.faint).spans(preview_marks).truncate_fade().grow(1.0).shrink()));
        // One narrow column down the list, empty where it came to the account's own address.
        let arrived = arrival.then(|| {
            let words = crate::parts::rows::arrived_short(mail, t).map(|a| text(a).key("arrived-at").font(ty::META).color(i.faint).truncate().shrink().a11y_hidden());
            row().w(ARRIVED).min_w(ARRIVED).center_y().children(words)
        });
        let end = row().gap(12.0).center_y().child(marks(k, mail, t, look)).children(arrived).child(time_column::<S>(k, mail, t, found.matches.is_none(), state));
        row()
            .key("body")
            .w_full()
            .h_full()
            .center_y()
            .child(pick_or_dot(k, mail.is_picked(&t.key), unread))
            .child(sender(k, t, found, mail.in_sent(), why.as_ref().and_then(Unseen::address)).w(f::sender()).min_w(f::sender()))
            .child(el().w(GAP))
            .child(line)
            .child(el().w(16.0))
            .child(end.h_full())
    };
    frame(k, height, state, content).role("option").label(thread_label(mail, t, look.marks)).description(super::thread_description(t))
}

/// A stack (bundles are off in the default layout; kept for an older route): its name, how many
/// conversations it holds and who they're from.
pub fn stack_row(k: &Kit, s: &inbox_api::Stack, density: Density, state: RowState) -> El {
    let i = theme::ink(k.dark);
    let (name, unread, total) = (s.name, s.count.unread, s.count.total);
    let label = format!("{name}, {total} conversations, {unread} unread");
    let content = row()
        .key("body")
        .w_full()
        .h_full()
        .center_y()
        .child(dot(k, unread > 0, [f::dot(), 20.0], 7.0))
        .child(
            row()
                .key("name")
                .w(f::sender())
                .min_w(f::sender())
                .gap(6.0)
                .center_y()
                .child(text(name.to_owned()).font(weight(ty::ROW, if unread > 0 { 650.0 } else { 500.0 })).color(i.text).truncate().shrink())
                .child(text(total.to_string()).font(ty::META).color(i.faint)),
        )
        .child(el().w(GAP))
        .child(text(s.senders.join(", ")).key("senders").font(ty::PREVIEW).color(i.muted).truncate_fade().grow(1.0).shrink());
    frame(k, row_height(density, false), state, content).role("option").label(label)
}

/// The row that holds back the rest of a section ("21 more"), for an older route.
pub fn more_row(k: &Kit, hidden: usize, unread: usize, density: Density, state: RowState) -> El {
    let i = theme::ink(k.dark);
    let label = format!("{hidden} more {}, {unread} unread", if hidden == 1 { "conversation" } else { "conversations" });
    let content = row()
        .key("body")
        .w_full()
        .h_full()
        .gap(10.0)
        .center_y()
        .child(el().w(f::dot()))
        .child(text(format!("{hidden} more")).font(weight(ty::ROW, 520.0)).color(i.muted))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(i.faint));
    frame(k, row_height(density, false), state, content).role("option").label(label)
}

/// A day's heading ("Today", "Earlier this week", "October"): quiet, on the rows' text edge,
/// with more air above than below so it belongs to what follows.
pub fn header_row(k: &Kit, label: &str, first: bool, density: Density) -> El {
    let i = theme::ink(k.dark);
    let top = if first { 2.0 } else { 22.0 + step(density, 4.0) };
    let heading = row()
        .h(28.0)
        .pl(f::text_x())
        .items_end()
        .pb(6.0)
        .role("heading")
        .label(label.to_owned())
        .child(text(label.to_owned()).font(weight(ty::HEADING, 450.0)).color(i.muted).a11y_hidden());
    col().w_full().h(top + 28.0).pt(top).child(heading)
}

/// What an emptied list shows: that it's empty, or where its first sync stands.
pub fn empty_row(k: &Kit, note: Option<&str>) -> El {
    let i = theme::ink(k.dark);
    let line = row().h(46.0).pl(f::text_x()).center_y().child(text(note.unwrap_or("No conversations").to_owned()).font(ty::ROW).color(i.muted).role("status"));
    col().w_full().pt(16.0).child(line)
}
