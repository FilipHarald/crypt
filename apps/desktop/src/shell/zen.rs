//! The window's frame. The list takes the whole width, one line a conversation, under a band
//! with the folders' glyph and the inbox's splits; an open conversation or a new message takes
//! the list's place, whole, the frame it's asked for, with the list kept as it was underneath;
//! and a quiet column at the right says who the conversation is with. Nothing slides.

use rune::{El, Tx, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::places::{self, glyph_button};
use super::{Chrome, aside};
use crate::app::App;
use crate::host::Host;
use crate::layout::Layout;
use crate::mail::{Event, Mail, Overlay};
use crate::parts::{actions, bar, compose, list, sidebar, thread};
use crate::theme::{self, frame as f, ty, weight};
use crate::{icons, keys};

/// The folders' glyph: the mailbox switcher (G) grows from under it.
pub const FOLDERS_KEY: &str = "open-folders";
/// Below this window height the band is one row and takes the conversation's subject.
pub const SHORT: f32 = 520.0;

/// Where the window puts things this frame.
#[derive(Clone, Copy, Debug)]
pub struct Arrangement {
    /// The right column's width (0: not shown).
    pub side: f32,
    /// What's left of it: the list, or what took its place.
    pub main: f32,
}

pub fn arrange(s: &App, width: f32) -> Arrangement {
    let side = if width >= f::SIDE_FROM && !s.mail.nav_hidden() { f::SIDE } else { 0.0 };
    Arrangement { side, main: width - side }
}

/// The band's height, and how far down its row of controls sits: under the traffic lights'
/// strip, on one row with them where the window is short.
#[cfg_attr(target_os = "linux", allow(unused_variables))]
pub fn head(height: f32) -> (f32, f32) {
    // Linux's window draws the decorations itself, outside the client area: no strip to keep.
    #[cfg(target_os = "linux")]
    let (h, top) = if f::phone() { (56.0, 4.0) } else { (theme::BAND, 0.0) };
    #[cfg(not(target_os = "linux"))]
    let (h, top) = if height < SHORT {
        (theme::BAND, 0.0)
    } else if f::phone() {
        (56.0, 4.0)
    } else {
        (theme::HEAD, theme::HEAD - 52.0)
    };
    // Under a phone's status bar.
    let safe = f::safe()[0];
    (h + safe, top + safe)
}

/// The band: its row of controls, set on the list's own edges; all of it drags the window.
fn band(key: &str, chrome: Chrome, last: bool) -> (El, f32) {
    let (h, top) = head(chrome.height);
    // On one row with the traffic lights the controls start past them.
    let lead = if top < 20.0 { chrome.lights } else { 0.0 };
    let trail = if top < 20.0 && last { chrome.trailing } else { 0.0 };
    // The glyph stands over the rows' unread dots, the first word over their senders.
    let x = (f::dot_x() - f::target() / 2.0).max(lead);
    let b = row().key(key.to_owned()).transition(rune::Transition::none()).instant_changes().w_full().h(h).pt(top).pl(x).pr(f::end() - 8.0 + trail).center_y().window_drag();
    // How far the first word starts past the glyph.
    (b, (f::text_x().max(x + f::target()) - x - f::target()).max(0.0))
}

fn folders_button(k: &Kit, mail: &Mail) -> El {
    let open = matches!(mail.overlay(), Overlay::Switcher { .. });
    let b = glyph_button(k, FOLDERS_KEY, &icons::MENU, if open { "Close folders" } else { "Folders" }, Some(if open { "Esc" } else { "←" }.into()), false, Event::ToggleSwitcher);
    // Open, its name would stand over the first place; a finger has nowhere to rest for one.
    if open || f::touch() { b.help(String::new()) } else { b }
}

/// The drawer's own band: its glyph where the list's is, closing it.
pub fn drawer_band(k: &Kit, mail: &Mail, chrome: Chrome) -> El {
    let (b, _) = band("drawer-band", chrome, false);
    b.child(folders_button(k, mail).key("close-folders"))
}

/// A place's name in the band, and how many in it are unread.
fn place(k: &Kit, mail: &Mail) -> El {
    let i = theme::ink(k.dark);
    let name = mail.title();
    let unread = if mail.in_sent() || mail.in_drafts() { 0 } else { mail.directory().shown_unread(&mail.route().scope) };
    row()
        .key("heading")
        .gap(8.0)
        .center_y()
        .min_w(0.0)
        .shrink()
        .child(text(name.clone()).key("title").font(ty::TAB_ON).color(i.text).truncate().shrink().role("heading").label(name))
        .children((unread > 0).then(|| text(crate::mail::dir::grouped(unread)).key("unread").font(ty::META).color(i.faint).mt(2.0).role("status").label(format!("{unread} unread"))))
}

/// The inbox's splits and the pinned labels: their names and unread counts, the one on screen in
/// stronger text. Where they're more than the band's room they scroll sideways.
fn tabs(k: &Kit, mail: &Mail) -> Option<El> {
    let tabs = mail.tabs();
    if tabs.is_empty() {
        return None;
    }
    let i = theme::ink(k.dark);
    let mut r = row().key("tabs-row").gap(if f::phone() { 18.0 } else { 26.0 }).center_y();
    for t in tabs {
        let (font, color) = if t.active { (ty::TAB_ON, i.text) } else { (ty::TAB, i.muted) };
        // The name keeps the width its stronger form takes, so nothing moves as tabs change.
        let w = rune::text::measure(&t.name, &[], ty::TAB_ON, None).0.ceil();
        let label = if t.unread > 0 { format!("{}, {} unread", t.name, t.unread) } else { t.name.clone() };
        let mut words = row().gap(7.0).center_y().child(text(t.name).font(font).color(color).min_w(w).group_color(i.text).a11y_hidden());
        if t.unread > 0 {
            words = words.child(text(crate::mail::dir::grouped(t.unread)).font(ty::META).color(i.faint).mt(2.0).a11y_hidden());
        }
        let event = t.event;
        r = r.child(
            row()
                .key(t.key)
                .role("tab")
                .label(label)
                .focus_selected(t.active)
                .h(f::target())
                .center_y()
                .radius(6.0)
                .focusable(true)
                .focus_ring(2.0, 3.0, i.accent)
                .hover_group()
                .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                .cursor(rune::Cursor::Pointer)
                .child(words)
                .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(event.clone(), tx)),
        );
    }
    Some(row().key("tabs").role("tablist").label("Inbox").min_w(0.0).shrink().scroll_x().scroll_edge_fade(16.0).child(r))
}

/// Mail that arrived above while the list is scrolled away from its top: the list holds what's
/// on screen, and "3 new" in the band goes there.
fn arrived(k: &Kit, mail: &Mail) -> Option<El> {
    let n = mail.arrived();
    if n == 0 || list::scrolled() <= 1.0 || mail.finder().is_some() {
        return None;
    }
    let i = theme::ink(k.dark);
    let words = if n == 1 { "1 new conversation".to_owned() } else { format!("{n} new conversations") };
    let b = row()
        .key("new-above")
        .role("button")
        .label(words)
        .help("Go to the top")
        .h(f::target())
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(8.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .cursor(rune::Cursor::Pointer)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .child(icon(&glyphs::CHEVRON_UP, 11.0).color(i.accent).a11y_hidden())
        .child(text(format!("{n} new")).font(weight(ty::META, 520.0)).color(i.text).a11y_hidden())
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.send(Event::SeenTop, tx);
            tx.scroll_to(list::KEY, 0.0, 0.0);
        });
    Some(k.interactive(b))
}

/// Search and Compose, which end every band, and Settings where the right column that holds it
/// isn't shown.
fn band_end(k: &Kit, mail: &Mail, a: Arrangement) -> El {
    let mut end = row().key("band-end").gap(4.0).center_y();
    if a.side == 0.0 && f::width() >= 640.0 && let Some(add) = bar::add_account::<App>(k, mail, ty::UI) {
        end = end.child(add);
    }
    end = end.child(glyph_button(k, "open-find", &glyphs::SEARCH, "Search", Some("/".into()), false, Event::FindOpen));
    if sidebar::can_compose(mail) {
        end = end.child(glyph_button(k, "compose", &icons::COMPOSE, "New message", Some("C".into()), mail.composing_new(), Event::Compose(crate::compose::Mode::New)));
    }
    // A phone's width keeps the band to what's used most: Settings is at the drawer's foot.
    if a.side == 0.0 && !f::phone() {
        end = end.child(settings_glyph(k, mail));
    }
    end
}

pub fn settings_glyph(k: &Kit, mail: &Mail) -> El {
    glyph_button(k, "open-settings", &icons::SLIDERS, "Settings", Some(keys::label(&inbox_core::Hotkey::primary(inbox_core::Key::Char(',')))), *mail.overlay() == Overlay::Settings, Event::OpenSettings)
}

/// The service is away (more than 3 s): said in the band, before what ends it.
fn away(s: &App, k: &Kit) -> Option<El> {
    let words = s.link_line()?;
    Some(text(words).key("link-line").font(ty::META).color(theme::ink(k.dark).muted).truncate().shrink().min_w(0.0).mr(10.0).role("status").label(words))
}

/// What the list's band has left for the screener's line (parts/clean.rs) once its tabs, whole,
/// and everything else in it have their room.
fn line_room(s: &App, a: Arrangement, chrome: Chrome) -> f32 {
    let mail = &s.mail;
    let wide = |words: &str, font: rune::TextStyle| rune::text::measure(words, &[], font, None).0.ceil();
    let named = |name: &str, unread: usize, gap: f32| wide(name, ty::TAB_ON) + if unread > 0 { gap + wide(&crate::mail::dir::grouped(unread), ty::META) } else { 0.0 };
    let tabs = mail.tabs();
    let words: f32 = if tabs.is_empty() {
        named(&mail.title(), mail.directory().shown_unread(&mail.route().scope), 8.0)
    } else {
        tabs.iter().map(|t| named(&t.name, t.unread, 7.0)).sum::<f32>() + 26.0 * (tabs.len() - 1) as f32
    };
    let (_, top) = head(chrome.height);
    let (lead, trail) = if top < 20.0 { (chrome.lights, if a.side == 0.0 { chrome.trailing } else { 0.0 }) } else { (0.0, 0.0) };
    let start = f::text_x().max((f::dot_x() - f::target() / 2.0).max(lead) + f::target());
    // "3 new", the service's line, then the controls at the end, with the gaps between.
    let n = mail.arrived();
    let chip = if n > 0 && list::scrolled() > 1.0 { 14.0 + 16.0 + 11.0 + 5.0 + wide(&format!("{n} new"), weight(ty::META, 520.0)) } else { 0.0 };
    let away = s.link_line().map_or(0.0, |w| wide(w, ty::META) + 10.0);
    let glyphs = 1 + usize::from(sidebar::can_compose(mail)) + usize::from(a.side == 0.0);
    let mut end = glyphs as f32 * f::target() + 4.0 * (glyphs - 1) as f32;
    if a.side == 0.0 && f::width() >= 640.0 && mail.directory().ready && mail.directory().demo() {
        end += 4.0 + 20.0 + wide("Add account", ty::UI);
    }
    f::width() - start - words - chip - 12.0 - away - end - (f::end() - 8.0 + trail)
}

fn list_band(s: &App, k: &Kit, a: Arrangement, chrome: Chrome) -> El {
    let mail = &s.mail;
    let (b, gap) = band("list-bar", chrome, a.side == 0.0);
    b.child(folders_button(k, mail))
        .child(el().w(gap).a11y_hidden())
        .child(crate::parts::clean::title(k, mail).unwrap_or_else(|| tabs(k, mail).unwrap_or_else(|| place(k, mail))))
        .children(arrived(k, mail).map(|e| e.ml(14.0)))
        .child(el().key("spacer").grow(1.0).min_w(12.0).a11y_hidden())
        .children(crate::parts::clean::new_senders(s, k, || line_room(s, a, chrome)))
        .children(away(s, k))
        .child(band_end(k, mail, a))
}

/// The band while searching: the field, on the rows' text, and close.
fn find_band(s: &App, k: &Kit, a: Arrangement, chrome: Chrome) -> El {
    if s.mail.finder().is_none() {
        return el();
    }
    let i = theme::ink(k.dark);
    let (b, gap) = band("search-bar", chrome, a.side == 0.0);
    b.child(row().size(f::target(), f::target()).center().child(icon(&glyphs::SEARCH, 16.0).color(i.muted)).a11y_hidden())
        .child(el().w(gap).a11y_hidden())
        .child(places::find_field(s, k))
        .child(el().w(12.0).a11y_hidden())
        .children(away(s, k))
        .child(glyph_button(k, "find-close", &icons::CLOSE, "Close search", Some("Esc".into()), false, Event::FindClose))
}

/// The band over the attachment browser: back to where it was opened, its name and how many.
fn files_band(s: &App, k: &Kit, a: Arrangement, chrome: Chrome) -> El {
    let mail = &s.mail;
    let (b, gap) = band("files-bar", chrome, a.side == 0.0);
    b.child(actions::back_glyph::<App>(k, &mail.browse_back_name()))
        .child(el().w((gap - 8.0).max(0.0)).a11y_hidden())
        .child(crate::parts::browse::title(k, mail))
        .child(el().key("spacer").grow(1.0).min_w(12.0).a11y_hidden())
        .children(away(s, k))
        .child(band_end(k, mail, a))
}

/// The list, its band over it. Under search's results, a conversation or a message being
/// written it stays as it was, out of reach of the keys, the pointer and assistive technology.
fn list_pane(s: &App, k: &Kit, a: Arrangement, chrome: Chrome, covered: bool) -> El {
    let mail = &s.mail;
    let mut room = col().key("list-room").w_full().h_full().min_h(0.0).child(list::message_list::<App>(k, mail));
    if mail.finder().is_some() || mail.browse_place().is_some() {
        room = room.a11y_hidden().inert();
    }
    // The store couldn't be read: that, where the mail would be, not an empty list (6B1).
    let room = if mail.directory().unreadable { places::unreadable(k, mail) } else { room };
    let mut body = col().key("list-body").w_full().grow(1.0).min_h(0.0).child(room);
    // Sent leads with what's on its way; Drafts is the drafts themselves.
    if mail.in_sent() && mail.finder().is_none() && let Some(strip) = places::sending_strip(s, k) {
        body = col().key("list-body-sent").w_full().grow(1.0).min_h(0.0).child(strip).child(body);
    }
    if mail.in_drafts() && mail.finder().is_none() {
        body = body.child(places::drafts_list(s, k));
    }
    if mail.in_scheduled() && mail.finder().is_none() {
        body = body.child(places::scheduled_list(s, k));
    }
    // Cleanup or the screener over the inbox (parts/clean.rs).
    if mail.cleaning() || mail.screening() {
        body = body.child(crate::parts::clean::layer(s, k));
    }
    let band = if mail.finder().is_some() {
        body = body.child(places::find_results(s, k));
        if mail.split_shown().is_some() { list_band(s, k, a, chrome) } else { find_band(s, k, a, chrome) }
    } else {
        list_band(s, k, a, chrome)
    };
    // The attachment browser takes the list's place, search's too (parts/browse.rs).
    let band = if mail.browse_place().is_some() {
        body = body.child(crate::parts::browse::layer(s, k));
        files_band(s, k, a, chrome)
    } else {
        band
    };
    // An account whose mail isn't coming in says so here.
    let trouble = places::trouble_line(s, k);
    let pane = col().key("list-pane").w_full().h_full().min_h(0.0).child(band).children(trouble).children(places::selection_line(s, k)).children(crate::parts::brief::block(s, k)).child(body);
    if covered { pane.inert().a11y_hidden() } else { pane }
}

/// The band over a conversation: back to the list, its actions, and where it stands in the
/// list. A short window's band carries the subject too.
fn reader_band(s: &App, k: &Kit, a: Arrangement, chrome: Chrome) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let (b, gap) = band("reader-bar", chrome, a.side == 0.0);
    let mut b = b.child(actions::back_glyph::<App>(k, &mail.list_name())).child(el().w((gap - 8.0).max(0.0)).a11y_hidden());
    let key = mail.open_key().filter(|_| !mail.composing_new());
    let Some((key, summary)) = key.and_then(|key| mail.summary(key).map(|s| (key.clone(), s))) else {
        return b.child(el().grow(1.0).a11y_hidden()).children(away(s, k));
    };
    let can_write = crate::compose::can_compose(mail.directory(), &key.account) != crate::compose::Can::No;
    let acts = actions::reading_actions(summary, mail.rights(&key), can_write, thread::reaches_others(mail, &key));
    if chrome.height < SHORT {
        let subject = crate::words::subject(&summary.facts.subject);
        b = b.child(text(subject.clone()).key("band-subject").font(weight(ty::UI, 600.0)).color(i.text).truncate().shrink().min_w(0.0).ml(6.0).role("heading").level(1).label(subject.clone()).help(subject));
    }
    b = b.child(el().key("spacer").grow(1.0).min_w(8.0).a11y_hidden()).children(away(s, k));
    // What's dealt with at a glance; everything else is a key, ⌘K or More.
    let short = chrome.height < SHORT;
    if !short {
        let quiet = |a: &&actions::Action| matches!(a.event, Event::Archive);
        for a in acts.iter().filter(quiet) {
            b = b.child(glyph_button(k, "reader-archive", a.icon, a.label, Some(keys::label(&a.key)), false, a.event.clone()));
        }
        // A phone's width has room for Done alone (it has no E); the rest is in More.
        if f::width() >= 440.0 && mail.can_remind(&key) {
            b = b.child(glyph_button(k, "reader-remind", &icons::CLOCK, crate::words::REMIND, Some("H".into()), false, Event::CommandsWith(crate::mail::commands::REMIND_VERB.into())));
        }
    }
    b = b.child(places::more_button(k, key)).child(el().w(8.0).a11y_hidden());
    // "3 of 206" only once the list is all here: while an account's older mail is coming down
    // the figure climbs, as the tabs' do.
    let whole = mail.finder().is_some() || !mail.directory().unsettled(&mail.route().scope);
    if let Some(p) = if f::width() >= 560.0 && !short && whole { actions::position_control::<App>(k, mail) } else { actions::step_buttons::<App>(k, mail) } {
        b = b.child(p);
    }
    b
}

/// The conversation, or a new message, in the list's place.
fn reader_pane(s: &App, k: &Kit, a: Arrangement, chrome: Chrome) -> El {
    let mail = &s.mail;
    let short = chrome.height < SHORT && !mail.composing_new();
    let base = if mail.on_feed() { Layout::Column.feed() } else { Layout::Column.reader() };
    let look = crate::layout::ReaderLook { title_in_band: short, ..base };
    let body = if mail.composing_new() {
        compose::new_page::<App>(k, mail, &s.composer, look)
    } else if mail.sched_open() && !matches!(mail.selection(), crate::mail::Selection::Reading { .. }) {
        match places::sched_cursor(s) {
            Some(o) => compose::scheduled_page::<App>(k, mail, o, look),
            None => el(),
        }
    } else if let Some(key) = mail.open_key() {
        thread::thread_view::<App>(k, mail, &s.html, &s.composer, key, look)
    } else {
        el()
    };
    col()
        .key("reader-pane")
        // Whole the frame it comes: what it holds would fade in by itself.
        .transition(rune::Transition::none())
        .instant_changes()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme::ink(k.dark).page)
        .child(reader_band(s, k, a, chrome))
        .child(col().key("reader-body").w_full().grow(1.0).min_h(0.0).child(body))
}

pub fn view(s: &App, k: &Kit, chrome: Chrome) -> El {
    let mail = &s.mail;
    if mail.directory().none() {
        return places::welcome(s, k, chrome);
    }
    let a = arrange(s, chrome.width);
    // The reader is laid out for the width it has this frame, not the last one's.
    thread::set_pane_now(Some(a.main));
    thread::set_held(if a.side == 0.0 && !mail.nav_hidden() { f::SIDE } else { 0.0 });
    let reading = mail.open_key().is_some() || mail.composing_new() || mail.sched_open();
    let mut main = el().key("main").w(a.main).h_full().min_w(0.0).child(list_pane(s, k, a, chrome, reading).absolute(0.0, 0.0));
    if reading {
        main = main.child(reader_pane(s, k, a, chrome));
    }
    let mut split = row().key("split").w_full().h_full().child(main);
    if a.side > 0.0 {
        split = split.child(aside::column(s, k, chrome));
    }
    split
}
