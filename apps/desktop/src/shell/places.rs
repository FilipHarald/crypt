//! What the list's place can hold besides the mailbox: search and its results, the drafts, the
//! scheduled messages, what's on its way; the lines over it (trouble, the selection); and the
//! window before any account exists.

use rune::{Cursor, El, Tx, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::Chrome;
use crate::app::App;
use crate::host::Host;
use crate::mail::{Event, Item, Mail, Overlay};
use crate::parts::{bar, list};
use crate::theme::{self, BAND, frame as f, ty, weight};
use crate::{icons, keys};

/// The list pane's search field.
pub const FIND_KEY: &str = "find-input";
/// The conversation band's menu button.
const MORE_KEY: &str = "conversation-more";

/// A 32 point glyph button for a band, with its name and keys in the tooltip.
pub fn glyph_button(k: &Kit, key: &str, glyph: &'static rune::Icon, label: &str, keys: Option<String>, on: bool, event: Event) -> El {
    let i = theme::ink(k.dark);
    let content = row().w(f::target()).h(f::target()).center().child(icon(glyph, 16.0).color(if on { i.text } else { i.muted }).a11y_hidden());
    let b = bar::button::<App>(k, key, label, on, content, event).h(f::target()).help(label.to_owned());
    match keys {
        Some(sc) => b.shortcut_hint(sc),
        None => b,
    }
}

/// Search's field: what it would quietly ignore is marked where it's typed.
pub fn find_field(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    // With suggestions under the field, the arrows move through them and Tab or Enter takes
    // one; otherwise the arrows move the cursor through the results and Enter opens.
    let keys = |s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx| -> bool {
        use rune::Key as K;
        if crate::app::search_cycle(s, ev, tx) {
            return true;
        }
        let suggesting = s.mail.find_suggestions().is_some();
        let pick = s.mail.finder().map_or(0, |f| f.pick);
        let e = match ev.key {
            // One level at a time: the suggestions, then search itself.
            K::Escape if suggesting => Event::FindHush,
            K::Escape => Event::FindClose,
            K::Down if suggesting => Event::FindSuggest(1),
            K::Up if suggesting => Event::FindSuggest(-1),
            K::Tab | K::Enter if suggesting => Event::FindPick(pick),
            // Down or Tab: the keys go into the results, where E, S, # and the rest act (with
            // no results they stay in the field; nothing reaches the mailbox behind the search).
            K::Down | K::Tab => Event::FindToResults,
            // Nothing found: the model may read the words as filters (know.rs).
            K::Enter if s.mail.finder().is_some_and(|f| f.hits.is_empty()) => Event::Know(crate::mail::know::KnowEvent::Interpret),
            K::Enter => Event::OpenCursor,
            _ => return false,
        };
        s.send(e, tx);
        true
    };
    // What the engine would quietly ignore is marked where it's typed.
    let danger = k.alpha(k.c.danger.fg, if k.dark { 0.32 } else { 0.18 });
    let problems: Vec<rune::TextHighlight> = mail.find_problems().into_iter().map(|(r, _)| rune::TextHighlight::new(r, danger)).collect();
    rune::text_input(&s.find, ty::ROW)
        .key(FIND_KEY)
        .single_line()
        .grow(1.0)
        .min_w(80.0)
        .py(5.5)
        .color(i.text)
        .placeholder("Search", i.faint)
        .caret(i.text, k.selection())
        .label("Search mail")
        .on_edit(|s: &mut App| &mut s.find)
        .on_input_change(|s: &mut App, tx: &mut Tx| {
            let text = s.find.text.clone();
            s.send(Event::FindQuery(text), tx);
        })
        .on_input_key(keys)
        // Lines pasted are words: each break is a space.
        .on_input_paste(|s: &mut App, content: &rune::ClipboardContent, tx: &mut Tx| {
            let text = content.text();
            if !text.contains(['\n', '\r', '\t']) {
                return false;
            }
            s.find.insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
            let text = s.find.text.clone();
            s.send(Event::FindQuery(text), tx);
            true
        })
        .text_highlights(problems)
}

/// The store couldn't be read: said where the mail would be.
pub fn unreadable(k: &Kit, mail: &Mail) -> El {
    let i = theme::ink(k.dark);
    col()
        .key("store-unreadable")
        .w_full()
        .h_full()
        .center()
        .pb(80.0)
        .px(32.0)
        .child(text(if mail.repair_now() == crate::mail::RepairNow::Repairing { crate::words::STORE_REPAIRING } else { crate::words::STORE_UNREADABLE }).font(ty::CONTROL).color(i.muted).wrap().max_w(360.0).role("status"))
}

/// What's on its way, at the top of Sent.
pub fn sending_strip(s: &App, k: &Kit) -> Option<El> {
    let holding = sending_rows(s, k, true);
    if holding.is_empty() {
        return None;
    }
    let i = theme::ink(k.dark);
    Some(col().key("sending-strip").w_full().child(row().h(34.0).pl(f::text_x()).items_end().pb(6.0).child(text("On its way").font(ty::HEADING).color(i.muted)).role("heading").label("On its way")).children(holding).child(el().h(16.0).w_full().a11y_hidden()))
}

/// Where to search: this mailbox or everywhere, two quiet words, the current one in the text
/// ink. First on the filters' row.
fn scope_toggle(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let Some(f) = mail.finder() else { return el() };
    let scope = |key: &str, words: String, on: bool, everywhere: bool| filter_word(k, key, &words, on, "radio").on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::FindScope(everywhere), tx));
    row()
        .key("find-scope")
        .role("radiogroup")
        .label("Where to search")
        .gap(WORDS)
        .center_y()
        .child(scope("find-here", mail.title(), !f.everywhere, false))
        .child(scope("find-everywhere", "Everywhere".into(), f.everywhere, true))
}

/// Between search's words.
const WORDS: f32 = 20.0;

/// One of search's words (where to look, a filter): on, it's stronger, as the band's tabs are.
fn filter_word(k: &Kit, key: &str, words: &str, on: bool, role: &'static str) -> El {
    let i = theme::ink(k.dark);
    let (font, color) = if on { (weight(ty::UI, 600.0), i.text) } else { (ty::UI, i.muted) };
    let w = rune::text::measure(words, &[], weight(ty::UI, 600.0), None).0.ceil();
    row()
        .key(key.to_owned())
        .role(role)
        .label(words.to_owned())
        .checked(on)
        .h(f::target())
        .center_y()
        .radius(6.0)
        .focusable(true)
        .focus_ring(2.0, 3.0, i.accent)
        .hover_group()
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(rune::Cursor::Pointer)
        .child(text(words.to_owned()).font(font).color(color).min_w(w).group_color(i.text).a11y_hidden())
}

/// A filter under the search field: on, it holds its filter in the words.
fn chip(k: &Kit, key: &str, words: &str, on: bool, event: Event) -> El {
    // From… leads to its choices: a button, not a checkbox (68).
    let role = if words.ends_with('…') { "button" } else { "checkbox" };
    filter_word(k, key, words, on, role).on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(event.clone(), tx))
}

/// The date chip: a short menu of spans, any date filter in the words lighting it.
fn date_chip(k: &Kit, q: &str) -> El {
    let on = crate::mail::find::tokens(q).iter().any(crate::mail::find::date_filter_ok);
    filter_word(k, "chip-date", "Date", on, "button")
        .on_press_tx(|_s: &mut App, tx: &mut Tx| {
            use rune::{PopupItem, PopupMenu};
            let menu = PopupMenu::new()
                .item(PopupItem::new("newer_than:7d", "In the Last Week"))
                .item(PopupItem::new("newer_than:1m", "In the Last Month"))
                .item(PopupItem::new("newer_than:1y", "In the Last Year"))
                .separator()
                .item(PopupItem::new("older_than:1y", "Older Than a Year"));
            tx.popup_menu(menu, "chip-date", |s: &mut App, picked, tx| {
                if let Some(f) = picked {
                    s.send(Event::FindToggle(f.to_string()), tx);
                }
            });
        })
}

/// Where the filters' row has too little room for them all (78): one "Filters" control
/// ("Filters · 2" with two on) whose menu has every filter, ticked where it's on.
fn filters_button(k: &Kit, q: &str) -> El {
    let has = |t: &str| crate::mail::find::has(q, t);
    let toks = crate::mail::find::tokens(q);
    let from = toks.iter().any(|t| t.op.as_deref() == Some("from"));
    let date = toks.iter().any(crate::mail::find::date_filter_ok);
    let on = [has("is:unread"), has("is:starred"), has("has:attachment"), from, date].iter().filter(|x| **x).count();
    let words = if on == 0 { "Filters".to_owned() } else { format!("Filters · {on}") };
    let (unread, starred, attachment) = (has("is:unread"), has("is:starred"), has("has:attachment"));
    filter_word(k, "chip-filters", &words, on > 0, "button")
        .on_press_tx(move |_s: &mut App, tx: &mut Tx| {
            use rune::{PopupItem, PopupMenu};
            let menu = PopupMenu::new()
                .item(PopupItem::new("is:unread", "Unread").checked(unread))
                .item(PopupItem::new("is:starred", "Starred").checked(starred))
                .item(PopupItem::new("has:attachment", "Has Attachment").checked(attachment))
                .item(PopupItem::new("from:", "From…").checked(from))
                .separator()
                .item(PopupItem::new("newer_than:7d", "In the Last Week"))
                .item(PopupItem::new("newer_than:1m", "In the Last Month"))
                .item(PopupItem::new("newer_than:1y", "In the Last Year"))
                .item(PopupItem::new("older_than:1y", "Older Than a Year"));
            tx.popup_menu(menu, "chip-filters", |s: &mut App, picked, tx| {
                if let Some(f) = picked {
                    s.send(Event::FindToggle(f.to_string()), tx);
                }
            });
        })
}

/// The element that has the keys while they're in search's results.
pub const RESULTS_KEY: &str = "search-results";

/// Search's results, laid over the list (which keeps its place and scroll underneath). Under
/// the field: filter chips, suggestions for the operator being typed, what the engine would
/// ignore, and how many conversations match; then the matches in the list's own rows, page by
/// page as the person scrolls, with where they matched marked. Recent searches while empty.
pub fn find_results(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let Some(f) = mail.finder() else { return el() };
    // One of the person's own splits: its rows alone, as the inbox's are, the list showing until
    // they land (mail/splits.rs).
    let split = f.split.is_some();
    // A search the engine can't read (nothing after "from:", over 1,024 bytes) has nothing in
    // it, whatever the split before it answered: the one line a split that matched nothing
    // shows, on the results' centre.
    if split && !crate::mail::splits::readable(&f.query) {
        return col()
            .key("find-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(i.page)
            .transition(rune::Transition::none())
            .instant_changes()
            .child(col().key("find-empty-room").w_full().grow(1.0).min_h(0.0).child(super::splits::nothing_here(k, &mail.list_name())));
    }
    if split && f.answered.is_empty() {
        return el();
    }
    let look = list::look(mail);
    let q = f.query.trim();
    let line = |key: &str, words: String, color: rune::Color| row().key(key.to_owned()).w_full().min_h(30.0).pl(f::text_x()).pr(12.0).center_y().child(text(words).font(ty::UI).color(color).wrap()).role("status");
    let mut head = col().key("find-head").w_full().pb(4.0).gap(2.0);
    let mut empty: Option<El> = None;
    // The common filters, one press each; From… and Date… lead to their choices.
    // Where to search, then the filters, on one line that scrolls sideways where the pane is
    // narrow: nothing truncates or wraps at any width (appearance 55).
    // Does the whole row fit the room it has (as last laid out)? If not, the filters fold into
    // one control rather than run off the pane cut mid-word (78).
    let room = rune::memo::layout_size("find-chips-scroll").map_or(f32::MAX, |[w, _]| w);
    let chip_w = |w: &str| rune::text::measure(w, &[], weight(ty::UI, 600.0), None).0 + WORDS;
    let scope_w = rune::text::measure(&mail.title(), &[], weight(ty::UI, 560.0), None).0 + rune::text::measure("Everywhere", &[], ty::UI, None).0 + 34.0 + 9.0;
    let need = f::text_x() + 12.0 + scope_w + ["Unread", "Starred", "Has attachment", "From…", "Files"].iter().map(|w| chip_w(w)).sum::<f32>() + chip_w("Date") + 14.0;
    let fold = need > room;
    let chips = row()
        .key("find-chips")
        .on_key(crate::app::search_cycle)
        // The chips' outer edge on the column's one left edge: the count and the rows' text
        // start there too.
        .pl(f::text_x())
        .pr(12.0)
        .gap(WORDS)
        .center_y()
        .child(scope_toggle(s, k))
        .child(el().w(12.0).a11y_hidden());
    let chips = if fold {
        chips.child(filters_button(k, &f.query))
    } else {
        chips
            .child(chip(k, "chip-unread", "Unread", crate::mail::find::has(&f.query, "is:unread"), Event::FindToggle("is:unread".into())))
            .child(chip(k, "chip-starred", "Starred", crate::mail::find::has(&f.query, "is:starred"), Event::FindToggle("is:starred".into())))
            .child(chip(k, "chip-attachment", "Has attachment", crate::mail::find::has(&f.query, "has:attachment"), Event::FindToggle("has:attachment".into())))
            .child(chip(k, "chip-from", "From…", crate::mail::find::tokens(&f.query).iter().any(|t| t.op.as_deref() == Some("from")), Event::FindToggle("from:".into())))
            .child(date_chip(k, &f.query))
            // These results' files, in the attachment browser (parts/browse.rs).
            .child(chip(k, "chip-files", "Files", false, Event::Files(crate::mail::browse::Act::InSearch)))
    };
    head = head.child(row().key("find-chips-scroll").label("Filters").w_full().scroll_x().scroll_edge_fade(16.0).child(chips));
    // The model reading a search that found nothing (know.rs).
    head = head.children(crate::parts::answer::reading_search(k, mail));
    // What the operator being typed can take.
    if let Some((_, choices)) = mail.find_suggestions() {
        let mut list = col().key("find-suggestions").role("listbox").label("Suggestions").w_full().px(f::inset()).pt(4.0);
        for (n, (shown, _)) in choices.iter().enumerate() {
            let here = n == f.pick.min(choices.len() - 1);
            let mut r = row()
                .key(format!("suggest-{n}"))
                .role("option")
                .label(shown.clone())
                .w_full()
                .h(32.0)
                .pl(f::text_x() - f::inset())
                .center_y()
                .radius(8.0)
                .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                .cursor(rune::Cursor::Pointer)
                .child(text(shown.clone()).font(ty::ROW).color(i.text).truncate().a11y_hidden())
                .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::FindPick(n), tx));
            r = k.interactive(r);
            if here {
                r = r.fill(i.selection);
            }
            list = list.child(r);
        }
        head = head.child(list);
    }
    for (n, (_, why)) in mail.find_problems().into_iter().enumerate() {
        head = head.child(line(&format!("find-problem-{n}"), why, k.c.danger.fg));
    }
    let answered = !f.answered.is_empty() && f.answered == crate::mail::find::engine_text(q);
    if q.is_empty() {
        if !mail.recent().is_empty() {
            head = head.child(row().key("recent-heading").h(36.0).pl(f::text_x()).items_end().pb(6.0).child(text("Recent searches").font(ty::HEADING).color(i.muted)).role("heading").label("Recent searches"));
            for (n, r) in mail.recent().iter().enumerate() {
                let words = r.clone();
                let b = row()
                    .key(format!("recent-{n}"))
                    .role("button")
                    .label(format!("Search for {r}"))
                    .w_full()
                    .h(36.0)
                    .pl(f::text_x() - 26.0)
                    .gap(10.0)
                    .center_y()
                    .radius(8.0)
                    .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                    .cursor(rune::Cursor::Pointer)
                    .child(icon(&glyphs::SEARCH, 14.0).color(i.faint).a11y_hidden())
                    .child(text(r.clone()).font(ty::ROW).color(i.text).truncate().a11y_hidden())
                    .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::FindRecent(words.clone()), tx));
                head = head.child(col().w_full().px(f::inset()).child(k.interactive(b)));
            }
        }
        // Nothing searched and nothing recent: no line explaining the interface (60, 44); the
        // field's placeholder and the filters say what it does.
    } else if answered || (!f.answered.is_empty() && (f.total > 0 || f.stale)) {
        // A query in flight keeps the last answer's results on screen, and its count line with
        // them: the head holds its height, so the list doesn't jump while the person types. A
        // sentence about a query names the one answered, not the one still being typed.
        let shown = if answered { q } else { f.answered.as_str() };
        let count = match (f.total, f.more) {
            // The words searched, in a sentence (65).
            (0, _) if f.everywhere => format!("Nothing matches “{shown}” anywhere."),
            (0, _) => format!("Nothing in {} matches “{shown}”.", mail.title()),
            (_, true) => "More than 1,000 conversations".to_owned(),
            (1, _) => "1 conversation".to_owned(),
            (n, _) => format!("{} conversations", crate::mail::dir::grouped(n)),
        };
        // While older mail is still on its way, the results can't cover it: said with the count.
        // Only while older mail is really on its way (the engine has a time left, or the account
        // is syncing it now), not for an account that can't sync (85); after a sentence, its own.
        // Paused for the network (metered, Low Data Mode) is said as paused, not downloading.
        let missing = |a: &&inbox_api::Account| a.info.kind != "synthetic" && matches!(a.backfill, inbox_api::BackfillState::NotStarted | inbox_api::BackfillState::Partial) && a.trouble.is_none();
        let accounts = &mail.directory().accounts;
        let partial = accounts.iter().filter(missing).any(|a| a.inventory.paused.is_none() && (a.inventory.eta.is_some() || matches!(a.sync, inbox_api::SyncState::Syncing { .. })));
        let paused = !partial && accounts.iter().filter(missing).any(|a| a.inventory.paused.is_some());
        let count = match (partial, paused, count.ends_with('.')) {
            (true, _, true) => format!("{count} Older mail is still downloading."),
            (true, _, false) => format!("{count} · older mail still downloading"),
            (false, true, true) => format!("{count} Older mail is paused."),
            (false, true, false) => format!("{count} · older mail paused"),
            _ => count,
        };
        let count_words = count.clone();
        // Said once: the status's name (its text is drawn, not read again: 68).
        let mut status = row().key("find-count").w_full().min_h(30.0).pl(f::text_x()).pr(12.0).gap(10.0).center_y().child(text(count.clone()).font(ty::UI).color(i.muted).a11y_hidden()).role("status").label(count);
        // Mail changed since: the results hold still until the person asks.
        if f.stale {
            status = status.child(text("·").font(ty::UI).color(i.faint).a11y_hidden()).child(small_button(k, "find-refresh".into(), "Mail changed · Refresh", Event::FindRefresh));
        }
        // No match: one calm line on the results' optical centre with its one action, not a
        // status over a blank page (appearance 59).
        if answered && f.total == 0 && !f.stale {
            let mut center = col().key("find-empty").w_full().h_full().center().pb(80.0).px(24.0).gap(12.0).child(text(count_words.clone()).font(ty::UI).color(i.muted).wrap().max_w(520.0).role("status"));
            if !f.everywhere {
                center = center.child(bar::button::<App>(k, "find-wider", "Search everywhere", false, row().px(10.0).child(text("Search everywhere").font(weight(ty::UI, 520.0)).color(i.text).a11y_hidden()), Event::FindScope(true)));
            }
            empty = Some(center);
        } else {
            head = head.child(status);
        }
    } else {
        // No earlier count to keep: the count line's room, held.
        head = head.child(row().key("find-count").w_full().h(30.0));
    }
    if !q.is_empty() && empty.is_none() && f.indexing > 0 {
        head = head.child(line("find-indexing", format!("Still indexing {} messages, so some may be missing.", crate::mail::dir::grouped(f.indexing)), i.faint));
    }
    // The matches, as a virtual list: rows build as they scroll in, and the next page is asked
    // for before the person reaches the end.
    let kit = k.clone();
    // Headings among the hits: "Top results" over the first few, then by day (round 6).
    let found = std::rc::Rc::new(mail.found_rows());
    let n = found.len();
    let (keys_of, rows_of, seen_of) = (found.clone(), found.clone(), found.clone());
    // A fresh set of results is a list of its own: the virtual rows keep their scroll anchor by
    // row, and the last set's top row would hold this one scrolled down past its first results.
    let rows = col()
        .key(mail.found_key())
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            n,
            list::estimate(look),
            move |s: &App, i| {
                std::borrow::Cow::Owned(match keys_of.get(i) {
                    Some(crate::mail::FoundRow::Hit(h)) => s.mail.found_hits().get(*h).map_or_else(|| format!("find-gone-{i}"), |hit| crate::mail::key_str(&hit.row.key)),
                    Some(crate::mail::FoundRow::Heading(w)) => format!("find-heading-{w}"),
                    None => format!("find-gone-{i}"),
                })
            },
            move |s: &App, n| {
                let mail = &s.mail;
                let hit_at = match rows_of.get(n) {
                    Some(crate::mail::FoundRow::Hit(h)) => *h,
                    // A split's days as the inbox's list has them.
                    Some(crate::mail::FoundRow::Heading(words)) if split => return crate::parts::rows::column::header_row(&kit, words, n == 0, look.density),
                    Some(crate::mail::FoundRow::Heading(words)) => {
                        let ink = theme::ink(kit.dark);
                        return row().h(44.0).pl(f::text_x()).items_end().pb(6.0).child(text(words.clone()).font(weight(ty::HEADING, 450.0)).color(ink.muted).a11y_hidden()).role("heading").label(words.clone());
                    }
                    None => return el(),
                };
                let Some(hit) = mail.found_hits().get(hit_at) else { return el() };
                let t = &hit.row;
                let item = Item::Thread(t.key.clone());
                let state = list::state_of(mail, Some(&item));
                let key = t.key.clone();
                let open = item.clone();
                let marks = crate::parts::rows::column::Marks { matches: (!split).then_some(&hit.matches) };
                let selected = mail.is_picked(&t.key) || (mail.cursor().as_ref() == Some(&item) && !mail.picking());
                crate::parts::rows::column::thread_row_marked::<App>(&kit, mail, t, look, state, marks)
                    .key(crate::mail::key_str(&t.key))
                    .focus_selected(selected)
                    .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                        let m = tx.mods();
                        let event = match &open {
                            Item::Thread(k) if m.shift => Event::PickTo(k.clone()),
                            Item::Thread(k) if m.cmd => Event::TogglePickOf(k.clone()),
                            _ => Event::Activate(open.clone()),
                        };
                        s.send(event, tx);
                    })
                    .on_secondary_press(move |s: &mut App, p, tx: &mut Tx| {
                        s.send(Event::Point(Item::Thread(key.clone())), tx);
                        list::open_menu::<App>(&s.mail, &key, p.into(), tx);
                    })
            },
        )
        .virtual_rows_version((f.answered.clone(), n, mail.revisions().list, theme::look(), look, format!("{:?}{}", mail.cursor(), mail.typing_search()), mail.list_focused(), mail.pick_rev()))
        .on_visible_rows(move |s: &mut App, r: std::ops::Range<usize>| {
            if r.end + 20 >= seen_of.len() {
                s.send_quiet(Event::FindMore);
            }
            false
        });
    // The results take the keys (Down from the field) here: the inbox under them is inert and
    // can't. Not a "find-" key, which holder() reads as the search field's own controls.
    let body = col().key("find-list").w_full().pt(if split { 4.0 } else { 0.0 }).pb(64.0).child(col().key(RESULTS_KEY).role("listbox").label("Search results").active_descendant(mail.cursor().map(|c| crate::mail::item_key(&c)).unwrap_or_default()).focusable(true).no_focus_ring().on_key(super::splits::tab_keys).w_full().child(col().key("find-rows").w_full().child(rows)));
    let scroll = col().key("find-scroll").label("Results").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).scroll_margin(list::margin(look, "find-scroll")).items_center().child(body);
    // Whole the frame it opens and gone the frame it closes: no text through text.
    let layer = col().key("find-layer").absolute(0.0, 0.0).w_full().h_full().fill(i.page).transition(rune::Transition::none()).instant_changes().children((!split).then(|| col().w_full().items_center().child(head)));
    if split && empty.is_some() {
        empty = Some(super::splits::nothing_here(k, &mail.list_name()));
    }
    match empty {
        Some(center) => layer.child(col().key("find-empty-room").w_full().grow(1.0).min_h(0.0).child(center)),
        None => layer.child(k.scroll_bar(scroll)),
    }
}


/// A quiet text button in a list (Check again, Undo).
fn small_button(k: &Kit, key: String, words: &str, event: Event) -> El {
    let i = theme::ink(k.dark);
    let b = row()
        .key(key)
        .role("button")
        .label(words.to_owned())
        .h(28.0)
        .px(10.0)
        .center_y()
        .radius(7.0)
        .fill(i.chip)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(rune::Cursor::Pointer)
        .child(text(words.to_owned()).font(weight(ty::UI, 520.0)).color(i.text).a11y_hidden())
        .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(event.clone(), tx));
    k.interactive(b)
}

/// Messages on their way or of unknown fate, as rows: to whom, the subject, where it stands
/// and what can be done (Undo in the hold, Check again and Send again when unsure).
fn sending_rows(s: &App, k: &Kit, holding: bool) -> Vec<El> {
    use crate::mail::SendingState as St;
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    mail.sending()
        .iter()
        // On its way (in its hold, or waiting to go) leads Sent; one that may not have gone leads
        // Drafts. A scheduled one isn't on its way yet: it's in Scheduled.
        .filter(|o| o.state != St::Scheduled && matches!(o.state, St::Holding | St::Waiting) == holding)
        .map(|o| {
            let (state, problem) = match o.state {
                St::Holding => (o.waiting.as_deref().unwrap_or("Sending…"), false),
                St::Waiting => (o.waiting.as_deref().unwrap_or("Waiting to send"), false),
                St::Unsure => ("Not sure it was sent", true),
                St::NotFound => ("Not sure it was sent: it isn't in Sent", true),
                St::Scheduled => ("", false),
                St::MaybeSent => (crate::words::MAYBE_SENT, true),
            };
            let to = if o.to.is_empty() { "No recipients".to_owned() } else { format!("To {}", o.to) };
            let subject = crate::words::subject(&o.subject);
            let mut acts = row().gap(6.0).center_y();
            match o.state {
                St::Holding => acts = acts.child(small_button(k, format!("undo-send-{}", o.id), "Undo", Event::UndoSend(o.id))),
                // Not sent yet, but its hold is over: it can still come back to be edited.
                St::Waiting => acts = acts.children(o.waiting.is_some().then(|| small_button(k, format!("try-send-{}", o.id), "Try now", Event::TrySend(o.id)))).child(small_button(k, format!("edit-send-{}", o.id), "Edit", Event::UndoSend(o.id))),
                St::Unsure => acts = acts.child(small_button(k, format!("check-{}", o.id), "Check again", Event::CheckAgain(o.id))),
                St::NotFound => acts = acts.child(small_button(k, format!("check-{}", o.id), "Check again", Event::CheckAgain(o.id))).child(small_button(k, format!("again-{}", o.id), "Send again", Event::SendAgain(o.id))),
                St::Scheduled => {}
                St::MaybeSent => acts = acts.child(small_button(k, format!("again-{}", o.id), "Send anyway", Event::SendAgain(o.id))).child(small_button(k, format!("edit-send-{}", o.id), "Edit", Event::UndoSend(o.id))),
            }
            let words = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(to).font(weight(ty::ROW, 560.0)).color(i.text).truncate())
                .child(text(subject).font(ty::ROW).color(i.text).truncate())
                .child(text(state.to_owned()).font(ty::META).color(if problem { k.c.danger.fg } else { i.muted }));
            col().key(format!("out-row-{}", o.id)).w_full().px(f::inset()).child(row().w_full().py(12.0).pl(f::text_x() - f::inset()).pr(12.0).gap(12.0).center_y().child(words).child(acts))
        })
        .collect()
}

/// A row's height here, as the list's.
fn line_height() -> f32 {
    crate::parts::rows::column::row_height(inbox_core::Density::Default, f::phone())
}

/// A row set as the list's are: who, then the subject and how it starts, and what it ends with;
/// on a phone's width two lines.
fn line_row(r: El, who: El, subject: String, preview: String, preview_color: rune::Color, ink: rune::Color, end: El) -> El {
    let subject = text(subject).font(ty::ROW).color(ink).truncate().shrink();
    let preview = text(preview).font(ty::ROW).color(preview_color).truncate_fade().grow(1.0).shrink().min_w(0.0);
    let r = r
        .w_full()
        .h(line_height())
        .pl(f::text_x() - f::inset())
        .pr(f::end() - f::inset())
        .radius(8.0)
        .center_y()
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(rune::Cursor::Pointer);
    if f::phone() {
        let top = row().w_full().gap(10.0).center_y().child(who.truncate().grow(1.0).shrink()).child(end);
        return r.child(col().grow(1.0).min_w(0.0).gap(1.0).child(top).child(row().w_full().gap(8.0).child(subject).child(preview)).a11y_hidden());
    }
    r.child(row().w(f::sender()).min_w(f::sender()).child(who.truncate().shrink()).a11y_hidden())
        .child(el().w(24.0))
        .child(row().grow(1.0).min_w(0.0).gap(10.0).clip_rounded(0.0).child(subject).child(preview).a11y_hidden())
        .child(el().w(16.0))
        .child(end.a11y_hidden())
}

/// The Drafts mailbox: every draft, the app's own and the server's (DraftRows), newest first,
/// each saying to whom, its subject and how it starts; a press opens it where it belongs, and
/// the app's own can be deleted (Undo brings it back). Messages that may not have gone lead.
pub fn drafts_list(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let mut body = col().key("draft-rows").w_full().pt(4.0).pb(64.0);
    let unsure = sending_rows(s, k, false);
    let rows_shown = unsure.len();
    if !unsure.is_empty() {
        body = body.child(row().key("unsure-heading").h(34.0).pl(f::text_x()).items_end().pb(6.0).child(text("Not sure these were sent").font(ty::HEADING).color(i.muted))).children(unsure).child(el().h(12.0));
    }
    let rows = mail.draft_rows();
    if rows.is_empty() && mail.sending().iter().all(|o| matches!(o.state, crate::mail::SendingState::Holding | crate::mail::SendingState::Waiting | crate::mail::SendingState::Scheduled)) {
        // Said once, where every empty mailbox says it.
        if rows_shown == 0 {
            let line = text("No drafts.").font(ty::UI).color(i.faint).role("status").label("No drafts.");
            return col().key("drafts-layer").transition(rune::Transition::none()).instant_changes().absolute(0.0, 0.0).w_full().h_full().fill(i.page).center().pb(80.0).child(line);
        }
    }
    for (n, d) in rows.iter().enumerate() {
        let to = if d.to.is_empty() { "No recipients yet".to_owned() } else { format!("To {}", d.to.join(", ")) };
        let subject = crate::words::subject(&d.subject);
        let failure = mail.draft_failure(&d.id).map(str::to_owned);
        let mark = match &failure {
            Some(_) => text("Not sent").font(weight(ty::META, 560.0)).color(k.c.danger.fg),
            None if !d.local => text("On the server").font(ty::META).color(i.faint),
            None => text(crate::words::draft_row_mark(d.local && !d.on_server, &mail.clock().list_date(d.date))).font(ty::META).color(i.muted),
        };
        let (preview, preview_color) = match failure {
            Some(why) => (why, k.c.danger.fg),
            None => (d.preview.clone(), i.faint),
        };
        let who = text(to).font(ty::ROW).color(if d.to.is_empty() { i.muted } else { i.text });
        let here = n == mail.draft_at();
        let mut r = row()
            .key(format!("draft-{}", d.id))
            .role("option")
            .label(if d.local && !d.on_server && !cfg!(target_arch = "wasm32") { format!("Draft, {}, on this Mac", d.subject) } else { format!("Draft, {}", d.subject) })
            .hover_group()
            .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::OpenDraftRow(n), tx));
        // Under a finger there's no hover to see it by: Discard is in the draft.
        let delete = d.local && !f::touch();
        let end = if delete { mark.group_opacity(1.0, 0.0) } else { mark };
        r = line_row(r, who, subject, preview, preview_color, i.text, end);
        if delete {
            let del = row()
                .key(format!("delete-draft-{n}"))
                .role("button")
                .label("Delete draft")
                .help("Delete draft")
                .size(28.0, 28.0)
                .center()
                .radius(7.0)
                .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
                .cursor(rune::Cursor::Pointer)
                .child(icon(&icons::TRASH, 15.0).color(i.muted).a11y_hidden())
                .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::DeleteDraftRow(n), tx))
                .pin(None, Some((line_height() - 28.0) / 2.0), Some(f::end() - f::inset() - 6.0), None)
                .group_opacity(0.0, 1.0);
            r = r.child(k.interactive(del));
        }
        if here {
            r = r.fill(i.selected).focus_selected(true);
        }
        body = body.child(col().key(format!("draft-row-{n}")).w_full().px(f::inset()).child(k.interactive(r)));
    }
    let scroll = col().key("drafts-scroll").w_full().h_full().min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).items_center().child(body);
    col().key("drafts-layer").transition(rune::Transition::none()).instant_changes().absolute(0.0, 0.0).w_full().h_full().fill(i.page).child(k.scroll_bar(scroll))
}

/// The Scheduled place: each message waiting for its time, soonest first, saying to whom, when it
/// goes, its subject and how it starts. Return or a press opens it (Edit, Send now, Cancel).
pub fn scheduled_list(s: &App, k: &Kit) -> El {
    let mail = &s.mail;
    let i = theme::ink(k.dark);
    let mut body = col().key("sched-rows").role("listbox").label(crate::words::SCHEDULED).w_full().pt(4.0).pb(64.0);
    let at = mail.sched_at();
    for (n, o) in mail.scheduled().into_iter().enumerate() {
        let to = if o.to.is_empty() { "No recipients".to_owned() } else { format!("To {}", o.to) };
        let subject = crate::words::subject(&o.subject);
        let when = o.at_ms.map(|t| crate::words::goes_at(mail.clock(), t)).unwrap_or_default();
        let preview = s.composer.outbox.outgoing.iter().find(|x| x.id == o.id).map(|x| x.draft.fields.body.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let mut r = row()
            .key(format!("sched-{}", o.id))
            .role("option")
            .label(format!("{subject}, {when}"))
            .on_press_tx(move |s: &mut App, tx: &mut Tx| s.send(Event::OpenScheduled(n), tx));
        r = line_row(r, text(to).font(ty::ROW).color(i.text), subject.clone(), preview, i.faint, i.text, text(when.clone()).key("goes").font(ty::META).color(i.muted));
        if n == at {
            r = r.fill(i.selected).focus_selected(true);
        }
        body = body.child(col().key(format!("sched-row-{n}")).w_full().px(f::inset()).child(k.interactive(r)));
    }
    let scroll = col().key("sched-scroll").w_full().h_full().min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).items_center().child(body);
    col().key("sched-layer").transition(rune::Transition::none()).instant_changes().absolute(0.0, 0.0).w_full().h_full().fill(i.page).child(k.scroll_bar(scroll))
}

/// The scheduled message under the Scheduled place's cursor.
pub fn sched_cursor(s: &App) -> Option<&crate::compose::Outgoing> {
    let id = s.mail.scheduled().get(s.mail.sched_at())?.id;
    s.composer.outbox.outgoing.iter().find(|o| o.id == id)
}

/// "More": every action on the conversation in a menu, Reply all, Forward, Label and Move
/// included, as a right-click on its row offers them.
pub fn more_button(k: &Kit, key: inbox_api::Key) -> El {
    let i = theme::ink(k.dark);
    let b = row()
        .key(MORE_KEY)
        .role("button")
        .label("More actions")
        .help("More actions")
        .size(f::target(), f::target())
        .center()
        .radius(8.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT).cursor(rune::Cursor::Pointer)
        .child(icon(&icons::MORE, 16.0).color(i.muted).a11y_hidden())
        .on_press_tx(move |s: &mut App, tx: &mut Tx| {
            list::open_menu::<App>(&s.mail, &key, MORE_KEY.into(), tx);
        });
    k.interactive(b)
}

/// An account whose mail isn't coming in says so under
/// the band, with the one thing to do (appearance 50): the foot that says it is out of sight.
pub fn trouble_line(s: &App, k: &Kit) -> Option<El> {
    let mail = &s.mail;
    let dir = mail.directory();
    let own: Vec<&inbox_api::Account> = dir.accounts.iter().filter(|a| a.info.kind != "synthetic").collect();
    let i = theme::ink(k.dark);
    // Plainly offline (the Mac's network gone, nothing failing yet): said here too, since the
    // foot that says it is out of sight (106).
    let Some((a, (words, needs))) = own.iter().find_map(|a| crate::parts::accounts::trouble_words(mail, a).map(|w| (*a, w))) else {
        if own.is_empty() || !own.iter().all(|a| a.prefetch.path == inbox_api::NetworkPath::Offline) {
            return None;
        }
        let words = crate::words::OFFLINE_LINE.to_owned();
        return Some(row().key("trouble-line").w_full().min_h(36.0).pl(f::text_x()).pr(f::end()).center_y().child(text(words.clone()).key("trouble-words").font(ty::META).color(i.muted).wrap().grow(1.0).shrink().min_w(0.0).role("status").label(words)));
    };
    let words = if own.len() > 1 { format!("{}: {words}", a.info.name) } else { words };
    let trying = s.accounts.busy.contains(&a.info.id);
    let (key, label, action) = if needs && crate::parts::accounts::sign_in_refused(a) || a.trouble.is_some_and(|t| t.kind == inbox_api::TroubleKind::SignIn) {
        ("trouble-sign-in", "Sign in again", crate::accounts::Action::SignInAgain(a.info.name.clone()))
    } else {
        ("trouble-retry", if trying { "Trying…" } else { "Try again" }, crate::accounts::Action::Sync(a.info.id.clone()))
    };
    let b = row()
        .key(key)
        .role("button")
        .label(label)
        .h(28.0)
        .px(10.0)
        .center_y()
        .radius(7.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover(i.hover)
        .press(i.pressed)
        .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .cursor(Cursor::Pointer)
        .child(text(label).font(weight(ty::CONTROL, 520.0)).color(i.text).a11y_hidden())
        .on_press_tx(move |s: &mut App, tx: &mut Tx| s.account(action.clone(), tx));
    Some(
        row()
            .key("trouble-line")
            .w_full()
            .min_h(36.0)
            .pl(f::text_x())
            .pr(f::end())
            .gap(10.0)
            .center_y()
            .child(text(words.clone()).key("trouble-words").font(ty::META).color(if needs { k.c.danger.fg } else { i.muted }).wrap().grow(1.0).shrink().min_w(0.0).role("status").label(words))
            .child(k.interactive(b)),
    )
}

/// With conversations picked: how many, what to do with all of them, the rest of the mailbox
/// when more than are loaded, and Clear. Under the list's band, in every width (it wraps).
/// The selection line's filing button: "Label…" (L) while every pick is a Gmail conversation,
/// else "Move to…" (V), the word both kinds share (round 18: a folder is never "labeled"; picks
/// in several accounts are declined in the menu, 7W1).
fn file_button(mail: &crate::mail::Mail, k: &Kit) -> El {
    let dir = mail.directory();
    let folders = if mail.picking_everything() {
        match dir.account_of(&mail.route().scope) {
            Some(a) => crate::mail::dir::folders(a),
            None => dir.accounts.iter().any(crate::mail::dir::folders),
        }
    } else {
        mail.picked().iter().any(|p| dir.folders(&p.account))
    };
    if folders {
        glyph_button(k, "pick-move", &glyphs::FOLDER, &format!("{}…", crate::words::MOVE_TO), Some("V".into()), false, Event::CommandsWith("Move to ".into()))
    } else {
        glyph_button(k, "pick-label", &icons::TAG, &format!("{}…", crate::words::LABEL), Some("L".into()), false, Event::CommandsWith("Label as ".into()))
    }
}

pub fn selection_line(s: &App, k: &Kit) -> Option<El> {
    let mail = &s.mail;
    // The attachment browser takes the list's place: its picks are not the person's there.
    if !mail.picking() || mail.browsing() {
        return None;
    }
    let i = theme::ink(k.dark);
    let n = mail.picked_count();
    let count = if mail.picking_everything() { format!("All {} selected", crate::mail::dir::grouped(n)) } else { format!("{} selected", crate::mail::dir::grouped(n)) };
    let any = |f: fn(&inbox_api::Summary) -> bool| mail.picked().iter().filter_map(|k| mail.summary(k)).any(f);
    let all_starred = !any(|s| !s.facts.starred);
    let all_read = !any(|s| s.facts.unread);
    // In Trash and Spam, what's done there.
    let held = |key: &inbox_api::Key| mail.in_trash(key) || mail.in_spam(key);
    let can = |f: fn(&crate::mail::dir::Rights) -> bool| mail.picked().iter().any(|key| !held(key) || f(&mail.rights(key)));
    let actions = row()
        .key("pick-actions")
        .gap(2.0)
        .center_y()
        .children(can(|r| r.archive).then(|| glyph_button(k, "pick-archive", &icons::ARCHIVE, &format!("{} ({n})", crate::words::ARCHIVE), Some("E".into()), false, Event::Archive)))
        .children(can(|r| r.trash).then(|| glyph_button(k, "pick-delete", &icons::TRASH, &format!("Delete {n}"), Some("#".into()), false, Event::Delete)))
        .child(glyph_button(k, "pick-star", if all_starred { &glyphs::STAR_FILLED } else { &glyphs::STAR }, if all_starred { "Remove star" } else { "Star" }, Some("S".into()), false, Event::ToggleStar))
        .child(glyph_button(k, "pick-read", if all_read { &icons::ENVELOPE } else { &icons::ENVELOPE_OPEN }, if all_read { "Mark as unread" } else { "Mark as read" }, Some("U".into()), false, Event::ToggleRead))
        .child(file_button(mail, k));
    let mut line = row()
        .key("selection-line")
        .role("toolbar")
        // Named for what it is; the count inside it is its status, said once (80).
        .label("Selection")
        .w_full()
        .min_h(44.0)
        .pl(f::text_x())
        .pr(f::end())
        .gap(10.0)
        .center_y()
        .flex_wrap()
        .child(text(count).key("pick-count").font(rune::TextStyle { features: "'tnum' 1", ..weight(ty::UI, 560.0) }).min_w(116.0).color(i.text).role("status"))
        .child(actions)
        .child(el().grow(1.0).a11y_hidden());
    if let Some(words) = mail.more_to_pick_words() {
        line = line.child(small_button(k, "pick-everything".into(), &words, Event::PickEverything));
    }
    // Whole the frame picking starts, gone the frame it ends (no fade).
    Some(line.child(small_button(k, "pick-clear".into(), "Clear", Event::ClearPicks)).transition(rune::Transition::none()))
}


/// The last sign-in failed with no account here (the engine's failed_sign_in): said above the
/// steps, with its reason and Sign in again, never covered by the demo.
fn failed_sign_in(s: &App, k: &Kit) -> Option<El> {
    let f = s.mail.directory().failed_sign_in.as_ref()?;
    // A sign-in on its way, or one that has just said why it failed: that says it, not twice.
    if s.accounts.form.busy() || matches!(s.accounts.form.status, crate::accounts::Status::Failed(_)) {
        return None;
    }
    let i = theme::ink(k.dark);
    if s.accounts.failed_seen {
        return None;
    }
    // The reason in one sentence (116): a client's problem by its first clause (the rest, with
    // what an administrator does, comes again if the next sign-in meets it).
    let reason = crate::words::client_problem(&f.fault).map(|(w, _)| first_clause(w)).or_else(|| crate::words::sign_in_fault(&f.fault).map(str::to_owned)).unwrap_or_else(|| "Try again.".to_owned());
    // The one action has the keys: Space or Return signs in again.
    let again = glyph_less_button(k, "sign-in-unfinished-again", "Sign in again").autofocus();
    Some(
        col()
            .key("sign-in-unfinished")
            .role("status")
            .w_full()
            .px(24.0)
            .pb(12.0)
            .gap(4.0)
            .child(text(crate::words::SIGN_IN_UNFINISHED).font(weight(ty::CONTROL, 560.0)).color(k.c.danger.fg))
            .child(text(reason).font(ty::UI).color(i.muted).wrap().w_full())
            .child(row().ml(-12.0).child(again)),
    )
}

/// A quiet button that takes the person back to the address (signing in again from the start).
fn glyph_less_button(k: &Kit, key: &str, label: &str) -> El {
    let i = theme::ink(k.dark);
    k.interactive(
        row()
            .key(key.to_owned())
            .role("button")
            .label(label.to_owned())
            .h(30.0)
            .px(12.0)
            .center()
            .radius(8.0)
            .fill(i.chip)
            .focusable(true)
            .focus_ring(2.0, 1.0, i.accent)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
            .cursor(Cursor::Pointer)
            .child(text(label.to_owned()).font(ty::UI_MEDIUM).color(i.text).a11y_hidden()),
    )
    .on_press_tx(|s: &mut App, tx: &mut Tx| s.account(crate::accounts::Action::FailedSignInAgain, tx))
}

/// A sentence's first clause, ended with a full stop: "Your organization blocks this client."
fn first_clause(s: &str) -> String {
    let end = s.find([':', '.']).unwrap_or(s.len());
    format!("{}.", s[..end].trim_end())
}

/// Before any account exists: no panes, no sidebar, no rules: one calm column on the page's
/// optical centre (the app's name, the address, Continue, and the steps after it), Settings in
/// the corner (appearance 75, 77). It becomes the app once there's mail.
pub fn welcome(s: &App, k: &Kit, chrome: Chrome) -> El {
    let i = theme::ink(k.dark);
    let band = row()
        .key("welcome-band")
        .w_full()
        .h(BAND)
        .pl(chrome.lights.max(12.0))
        .pr(12.0 + chrome.trailing)
        .center_y()
        .window_drag()
        .child(el().grow(1.0).a11y_hidden())
        .child(glyph_button(k, "open-settings", &icons::SLIDERS, "Settings", Some(keys::label(&inbox_core::Hotkey::primary(inbox_core::Key::Char(',')))), *s.mail.overlay() == Overlay::Settings, Event::OpenSettings));
    let width = (chrome.width - 48.0).clamp(280.0, 460.0);
    // A short window: the column starts under the band (not centred past the top), with a
    // small gap below, and the form gets what's left after the name.
    let short = chrome.height < 620.0;
    let below = if short { 16.0 } else { BAND + 60.0 };
    let room = chrome.height - BAND - below - 40.0;
    let column = col()
        .key("welcome")
        .role("main")
        .label("Crypt")
        .w(width)
        .gap(6.0)
        .child(row().key("welcome-name").w_full().px(24.0).pb(10.0).child(text("Crypt").font(ty::TITLE).color(i.text).role("heading")))
        // One way on (116): the failure and Sign in again, then the address step.
        .children(match failed_sign_in(s, k) {
            Some(block) => vec![block],
            None => vec![crate::parts::accounts::form_on_page::<App>(k, &s.accounts, room)],
        });
    col()
        .key("split")
        .w_full()
        .h_full()
        .fill(i.page)
        // The column first, then the band over its top: VoiceOver reads the heading and the
        // field before Settings in the corner (appearance 101); where they sit is unchanged.
        .child(if short { col().key("welcome-room").w_full().grow(1.0).min_h(0.0).center_y().pt(BAND).pb(below).child(column) } else { col().key("welcome-room").w_full().grow(1.0).min_h(0.0).center().pt(BAND).pb(below).child(column) })
        .child(band.absolute(0.0, 0.0))
}
