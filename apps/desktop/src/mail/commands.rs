//! Every action and its shortcut, in one list: the keyboard and the command menu both read it,
//! so a shortcut the menu shows is a shortcut that works. Actions an account refuses (a
//! read-only account's read, star, archive and delete) aren't offered, by key or menu.

use inbox_core::views::{NavigatorRule, Presentation, Scope};
use inbox_core::{Accent, COMMAND_MENU, Group, Hotkey, Key, MailScope, TextSize};

use super::{Event, Item, Mail, Overlay, Reply, Selection};
use crate::words as w;

const fn ch(c: char) -> Hotkey {
    Hotkey::plain(Key::Char(c))
}

const OPEN: &[Hotkey] = &[Hotkey::plain(Key::Enter), ch('o')];
const REPLY: &[Hotkey] = &[ch('r')];
const REPLY_ALL: &[Hotkey] = &[ch('a')];
/// In an open conversation Return answers everyone.
const REPLY_ALL_HERE: &[Hotkey] = &[Hotkey::plain(Key::Enter), ch('a')];
const FORWARD: &[Hotkey] = &[ch('f')];
/// Draft with OpenCode (write.rs), in the reader and the composer alike.
const WRITE: &[Hotkey] = &[Hotkey::primary(Key::Char('j'))];
/// Reply chips (mail/chips.rs): one key each, in order.
const CHIPS: [&[Hotkey]; 3] = [&[ch('1')], &[ch('2')], &[ch('3')]];
const NEW_MESSAGE: &[Hotkey] = &[ch('c')];
const SEND: &[Hotkey] = &[Hotkey::primary(Key::Enter)];
const SEND_DONE: &[Hotkey] = &[Hotkey { key: Key::Enter, shift: true, primary: true }];
const ARCHIVE: &[Hotkey] = &[ch('e')];
const UNARCHIVE: &[Hotkey] = &[Hotkey::shift(Key::Char('e'))];
/// H, and B as in Gmail.
const REMIND: &[Hotkey] = &[ch('h'), ch('b')];
const SPAM: &[Hotkey] = &[ch('!')];
/// In Spam the same key takes it back out, as moving back to the inbox does.
const NOT_SPAM: &[Hotkey] = &[ch('!'), Hotkey::shift(Key::Char('e'))];
const DELETE: &[Hotkey] = &[ch('#'), Hotkey::plain(Key::Delete), Hotkey::plain(Key::Backspace)];
const STAR: &[Hotkey] = &[ch('s')];
const READ: &[Hotkey] = &[ch('u'), Hotkey::shift(Key::Char('u'))];
const UNDO: &[Hotkey] = &[ch('z'), Hotkey::primary(Key::Char('z'))];
const REDO: &[Hotkey] = &[Hotkey { key: Key::Char('z'), shift: true, primary: false }, Hotkey { key: Key::Char('z'), shift: true, primary: true }];
const NEXT: &[Hotkey] = &[ch('j'), Hotkey::plain(Key::Down)];
const PREVIOUS: &[Hotkey] = &[ch('k'), Hotkey::plain(Key::Up)];
const BACK: &[Hotkey] = &[Hotkey::plain(Key::Escape)];
// The list takes these itself (parts/list.rs): Tab elsewhere moves the keyboard's focus.
const NEXT_TAB: &[Hotkey] = &[Hotkey::plain(Key::Tab)];
const PREVIOUS_TAB: &[Hotkey] = &[Hotkey::shift(Key::Tab)];
const SETTINGS: &[Hotkey] = &[Hotkey::primary(Key::Char(','))];
/// G starts a pair: the letter after it says where to go (`place_key`).
const GO: Hotkey = ch('g');
/// The folders' drawer, from the list.
const FOLDERS: &[Hotkey] = &[Hotkey::plain(Key::Left)];
const SIDEBAR: &[Hotkey] = &[Hotkey::primary(Key::Char('\\'))];
const LABEL: &[Hotkey] = &[ch('l')];
const FIND: &[Hotkey] = &[ch('/')];
const MOVE: &[Hotkey] = &[ch('v')];
/// A folder account's conversation has no labels: L files it too, as V does (round 18: "Move
/// to…" and no "Label" for these accounts); the menu shows V.
const MOVE_OR_LABEL: &[Hotkey] = &[ch('v'), ch('l')];
// The composer's own key for it (⌥⌘C there too); the menu shows this one.
const ADD_CC: &[Hotkey] = &[Hotkey { key: Key::Char('c'), shift: true, primary: true }];
// Picking several conversations (mail/pick.rs).
const PICK: &[Hotkey] = &[ch('x')];
const EXTEND_DOWN: &[Hotkey] = &[Hotkey::shift(Key::Char('j')), Hotkey::shift(Key::Down)];
const EXTEND_UP: &[Hotkey] = &[Hotkey::shift(Key::Char('k')), Hotkey::shift(Key::Up)];
const SELECT_ALL: &[Hotkey] = &[Hotkey::primary(Key::Char('a'))];
const CLEAR_PICKS: &[Hotkey] = &[Hotkey::plain(Key::Escape)];
const CHECK_MAIL: &[Hotkey] = &[Hotkey { key: Key::Char('n'), shift: true, primary: true }];
// Reading a conversation by keys (the reader's).
const NEXT_MESSAGE: &[Hotkey] = &[ch('n')];
const PREVIOUS_MESSAGE: &[Hotkey] = &[ch('p')];
const FOLD_MESSAGE: &[Hotkey] = &[ch('o')];
const MESSAGE_DETAILS: &[Hotkey] = &[ch('i')];
const QUOTED_TEXT: &[Hotkey] = &[ch('q')];
const COPY_SENDER: &[Hotkey] = &[Hotkey::shift(Key::Char('c'))];
const FIND_HERE: &[Hotkey] = &[Hotkey::primary(Key::Char('f'))];
/// ⌘P is the Mac menu's File > Print… there (an offscreen web view and the system's print
/// panel); elsewhere the command takes it, printing through the browser.
#[cfg(not(target_os = "macos"))]
const PRINT: &[Hotkey] = &[Hotkey::primary(Key::Char('p'))];
#[cfg(target_os = "macos")]
const PRINT: &[Hotkey] = &[];
const FIRST_NEW: &[Hotkey] = &[Hotkey::shift(Key::Char('n'))];
const NEWEST: &[Hotkey] = &[Hotkey::shift(Key::Char('l'))];
/// "?" types as itself (Shift-/ on a US layout), as "#" and "!" do.
const SHORTCUTS: &[Hotkey] = &[ch('?')];
/// Leaving a list from the conversation (⌘U, as other mail apps have it).
pub(crate) const UNSUBSCRIBE: &[Hotkey] = &[Hotkey::primary(Key::Char('u'))];

/// Every single-letter command, whether or not it can run where the keys are: the keyboard
/// tells a refused command (its letters after it mustn't act) from a letter that's no command.
const LETTERS: &[&[Hotkey]] = &[OPEN, REPLY, REPLY_ALL, FORWARD, NEW_MESSAGE, ARCHIVE, DELETE, STAR, READ, UNDO, REDO, NEXT, PREVIOUS, BACK, UNARCHIVE, REMIND, SPAM, LABEL, FIND, MOVE, NEXT_MESSAGE, PREVIOUS_MESSAGE, MESSAGE_DETAILS, QUOTED_TEXT, COPY_SENDER, SHORTCUTS];

/// Whether `key` is a single-letter command somewhere (not a ⌘ chord, not a named key).
pub fn is_letter_command(key: Hotkey) -> bool {
    key == GO || !key.primary && matches!(key.key, Key::Char(_)) && LETTERS.iter().any(|keys| keys.contains(&key)) || !key.primary && crate::contributed::is_key(key)
}

/// Why a letter command that opens a field (a menu with words to type) can't run here, in one
/// line; None for the rest, which are refused quietly.
pub fn refused_why(key: Hotkey, anything: bool) -> Option<&'static str> {
    if key.primary {
        return None;
    }
    Some(match key.key {
        Key::Char('l') if !anything => "Pick a conversation to label first.",
        Key::Char('v') if !anything => "Pick a conversation to move first.",
        Key::Char('v') => "This conversation can't be moved from here.",
        Key::Char('r' | 'a') if !anything => "Pick a conversation to reply to first.",
        Key::Char('f') if !anything => "Pick a conversation to forward first.",
        // Offered only where the account can send: here it can't, and the reason is the same.
        Key::Char('r' | 'a' | 'f') => crate::compose::CANT_SEND,
        // No account can send yet (C isn't offered then): why, and where to change it.
        Key::Char('c') => crate::words::NO_ACCOUNT_SENDS,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub group: Group,
    pub label: String,
    pub event: Event,
    /// Keys that run it; the first is the one the menu shows.
    pub keys: &'static [Hotkey],
    /// Two keys one after the other that run it, as they're shown ("G I").
    pub chord: Option<&'static str>,
    /// Some for a choice among several: whether it's the current one.
    pub checked: Option<bool>,
}

fn cmd(group: Group, label: impl Into<String>, event: Event, keys: &'static [Hotkey]) -> Command {
    Command { group, label: label.into(), event, keys, chord: None, checked: None }
}

fn choice(group: Group, label: impl Into<String>, event: Event, checked: bool) -> Command {
    Command { group, label: label.into(), event, keys: &[], chord: None, checked: Some(checked) }
}

/// The letter after G that goes to a place, by its role in the directory.
pub fn place_key(role: super::dir::Role) -> Option<char> {
    use super::dir::Role as R;
    Some(match role {
        R::Inbox => 'i',
        R::Starred => 's',
        R::Drafts => 'd',
        R::Sent => 't',
        R::All | R::Archive => 'e',
        R::Junk => '!',
        R::Trash => '#',
        R::Other => return None,
    })
}

/// The pair as it's shown.
pub fn place_chord(key: char) -> &'static str {
    match key {
        'i' => "G I",
        's' => "G S",
        'd' => "G D",
        't' => "G T",
        'e' => "G E",
        '!' => "G !",
        '#' => "G #",
        'h' => "G H",
        'l' => "G L",
        _ => "",
    }
}

pub(super) fn build(s: &Mail) -> Vec<Command> {
    use Group::*;
    let view = s.view();
    let spec = view.spec;
    let mut out = Vec::new();
    // The attachment browser's own, first: they take the keys while it has them (browse.rs).
    out.extend(super::browse::commands(s));
    // Cleanup on screen: its own for the cursor's sender, and nothing done to the list behind it.
    if s.cleaning() {
        return clean_commands(s);
    }
    if s.screening() {
        return screen_commands(s);
    }
    // Drafts lists the drafts themselves: open one, delete one (the app's own), move.
    if s.in_drafts()
        && s.list_shown()
        && !s.browsing()
        && s.finder().is_none()
        && let Some(d) = s.draft_rows().get(s.draft_at())
    {
        out.push(cmd(Conversation, "Open draft", Event::OpenCursor, OPEN));
        if d.local {
            out.push(cmd(Conversation, "Delete draft", Event::Delete, DELETE));
        }
    }
    // Scheduled lists the scheduled messages: Return opens the cursor's.
    if s.in_scheduled() && !s.composing_new() && !s.browsing() && s.finder().is_none() && !s.sched_open() && !s.scheduled().is_empty() {
        out.push(cmd(Conversation, w::OPEN, Event::OpenCursor, OPEN));
    }
    // Label… or Move to… for an unpicked row (a right-click while others are picked): that row's
    // labels and rights, not the cursor's.
    // A new message covers the list: nothing is done to the row behind it. So does the
    // attachment browser.
    let covered = s.composing_new() || s.browsing();
    match s.alone_target().map(|k| Item::Thread(k.clone())).or_else(|| s.cursor()).filter(|_| !covered && !(s.in_drafts() && s.finder().is_none() && s.list_shown())) {
        Some(Item::Thread(key)) => {
            if let Some(t) = s.summary(&key) {
                let rights = s.rights(&key);
                if !matches!(s.selection(), Selection::Reading { .. }) {
                    out.push(cmd(Conversation, w::OPEN, Event::OpenCursor, OPEN));
                }
                // Writing from an account that can't send isn't offered (a read-only Google
                // account offers it, and asks to allow changes).
                // Not while several are picked: a reply is to one (R says why: 4R1).
                if !s.picking() && !matches!(s.reply(), Reply::Open { thread } if *thread == key) && crate::compose::can_compose(s.directory(), &key.account) != crate::compose::Can::No {
                    out.push(cmd(Conversation, w::REPLY, Event::Compose(crate::compose::Mode::Reply), REPLY));
                    out.push(cmd(Conversation, w::REPLY_ALL, Event::Compose(crate::compose::Mode::ReplyAll), if matches!(s.selection(), Selection::Reading { .. }) && *s.reply() == Reply::Closed { REPLY_ALL_HERE } else { REPLY_ALL }));
                    out.push(cmd(Conversation, w::FORWARD, Event::Compose(crate::compose::Mode::Forward), FORWARD));
                    out.push(cmd(Conversation, w::WRITE_DRAFT, Event::Write(crate::write::Act::Start), WRITE));
                    for (n, words) in s.chips().iter().enumerate().take(CHIPS.len()) {
                        out.push(cmd(Conversation, w::chip_label(words), Event::Chip(n), CHIPS[n]));
                    }
                    if crate::native::forward_attachment::target(s).is_some() {
                        out.push(cmd(Conversation, w::FORWARD_ATTACHMENT, Event::ForwardAttachment, &[]));
                    }
                }
                // An account that can't change its mail (IMAP and Microsoft until the engine's
                // writes) keeps the keys: E, #, S and U say so once instead of doing nothing
                // (round 17: never a dead key). Its rows offer none of them on hover.
                let says = !(rights.archive || rights.trash || rights.star || rights.read);
                // An IMAP or Microsoft account that can change mail but has no Archive folder yet:
                // E says so and offers to choose one.
                // Or no Trash folder: # says so likewise.
                let folder_missing = !says && s.directory().account(&key.account).is_some_and(|a| a.info.kind != "google");
                // In Trash and Spam only what's true there (event_for_key says why not).
                let in_spam = s.in_spam(&key);
                let in_trash = s.in_trash(&key);
                let held = in_trash || in_spam;
                if rights.archive || says || (folder_missing && !held) {
                    out.push(cmd(Conversation, w::ARCHIVE, Event::Archive, ARCHIVE));
                }
                if (!s.picking() || in_trash) && !in_spam && s.can_unarchive(&key) {
                    out.push(cmd(Conversation, w::UNARCHIVE, Event::Unarchive, UNARCHIVE));
                }
                // Reminders: the conversation leaves the inbox and comes back at a time. Its
                // command isn't offered while a verb has the field: it would list itself.
                if (s.can_remind(&key) || s.picking() && !held) && s.command_verb().is_empty() {
                    out.push(cmd(Conversation, w::asking(w::REMIND), Event::CommandsWith(REMIND_VERB.into()), REMIND));
                }
                // Remind me if no reply (a Gmail account's conversation), or no longer. While
                // writing it's the message's, below.
                if !s.picking() && !held && *s.reply() == Reply::Closed && s.can_follow_up(&key) {
                    out.push(cmd(Conversation, w::asking(w::FOLLOW_UP), Event::CommandsWith(FOLLOW_VERB.into()), &[]));
                    if s.followup_of(&key).is_some() {
                        out.push(cmd(Conversation, w::UNFOLLOW, Event::Unfollow, &[]));
                    }
                }
                // Mute and block (mail of the person's own).
                if !s.picking() && s.can_quiet(&key.account) {
                    let muted = s.is_muted(&key);
                    if muted || rights.archive {
                        out.push(cmd(Conversation, if muted { w::UNMUTE } else { w::MUTE }, Event::Mute(!muted), &[]));
                    }
                    if let Some((name, address)) = s.block_target(&key) {
                        let blocked = s.is_blocked(&address);
                        out.push(cmd(Conversation, if blocked { w::unblock(&name) } else { w::block(&name) }, Event::Block(!blocked), &[]));
                    }
                }
                out.push(if in_spam { cmd(Conversation, w::NOT_SPAM, Event::Spam(false), NOT_SPAM) } else { cmd(Conversation, w::SPAM, Event::Spam(true), SPAM) });
                if rights.trash || says || (folder_missing && !held) {
                    out.push(cmd(Conversation, w::DELETE, Event::Delete, DELETE));
                }
                if rights.star || says {
                    out.push(cmd(Conversation, if t.facts.starred { w::UNSTAR } else { w::STAR }, Event::ToggleStar, STAR));
                }
                if rights.read || says {
                    out.push(cmd(Conversation, if t.facts.unread { w::MARK_READ } else { w::MARK_UNREAD }, Event::ToggleRead, READ));
                }
                // The account's labels or folders, by name, in this menu with the words typed.
                // Offered even where the account can't label: L opens the menu, which says why
                // and takes the typing that follows (the label's name), rather than the letters
                // running as commands (appearance 32).
                // A folder account (IMAP, Microsoft) has no labels: "Move to…" alone, on V and L,
                // offered even where it can't move (the menu says why), never "Label…".
                let folders = s.directory().folders(&key.account);
                if s.command_query().is_empty() && !folders {
                    out.push(cmd(Conversation, w::asking(w::LABEL), Event::CommandsWith("Label as ".into()), LABEL));
                }
                // Move to: an IMAP account's folders; on Gmail (labels, no folders) its labels,
                // where moving adds the label and takes off the one in view (3B2).
                let labels_move = !rights.move_to && rights.label;
                if s.command_query().is_empty() && folders {
                    out.push(cmd(Conversation, w::asking(w::MOVE_TO), Event::CommandsWith("Move to ".into()), MOVE_OR_LABEL));
                } else if (rights.move_to || labels_move) && s.command_query().is_empty() {
                    out.push(cmd(Conversation, w::asking(w::MOVE_TO), Event::CommandsWith("Move to ".into()), MOVE));
                }
                // An account's labels and folders, by name, once the menu has words to find them.
                // Not for conversations picked in several accounts: a label is one account's, so
                // it would change some of them and not the others (7W1); the menu says why.
                let across = s.picking() && s.alone_target().is_none() && s.picks_span_accounts();
                if !s.command_query().is_empty()
                    && !across
                    && let Some(acct) = s.directory().account(&key.account)
                {
                    let dir = s.directory();
                    // The special folders by their plain names ("Inbox", not "INBOX").
                    let name = |id: &str| dir.boxes.iter().find(|b| b.id == id).map(|b| super::nav_name(b).to_owned());
                    // Where it is: the mailbox in view, or (a folder account seen from All
                    // inboxes, Starred or a search) the one folder it's in, so that folder isn't
                    // offered as where to move it.
                    let here = match &s.route().scope {
                        MailScope::Mailbox(id) if dir.mailbox(id).is_some_and(|b| !b.account.is_empty()) => Some(id.as_str().to_owned()),
                        MailScope::Mailbox(id) if !folders => Some(id.as_str().to_owned()),
                        _ if folders => s.folder_of(&key),
                        _ => None,
                    };
                    if rights.label {
                        for id in &acct.write_rights.labels {
                            if let Some(n) = name(id) {
                                out.push(cmd(Conversation, format!("Label as {n}"), Event::Label { collection: id.clone(), apply: true }, &[]));
                                if here.as_deref() == Some(id.as_str()) {
                                    out.push(cmd(Conversation, format!("Remove label {n}"), Event::Label { collection: id.clone(), apply: false }, &[]));
                                }
                            }
                        }
                    }
                    if labels_move {
                        for id in acct.write_rights.labels.iter().filter(|id| here.as_deref() != Some(id.as_str())) {
                            if let Some(n) = name(id) {
                                out.push(cmd(Conversation, format!("Move to {n}"), Event::MoveTo(id.clone()), &[]));
                            }
                        }
                    }
                    if rights.move_to {
                        for id in acct.write_rights.folders.iter().filter(|id| here.as_deref() != Some(id.as_str())) {
                            if let Some(n) = name(id) {
                                out.push(cmd(Conversation, format!("Move to {n}"), Event::MoveTo(id.clone()), &[]));
                            }
                        }
                    }
                    // Back to the inbox from a label or folder (4W2): the account's inbox, where
                    // the engine can put it there (a folder; on Gmail the Inbox label added and
                    // the one in view taken off, round 5) and it isn't already offered.
                    let inbox = dir.boxes.iter().find(|b| b.account == key.account && crate::mail::dir::Role::of(&b.role) == crate::mail::dir::Role::Inbox).map(|b| b.id.clone());
                    let writable = |id: &str| acct.write_rights.folders.iter().chain(acct.write_rights.labels.iter()).any(|x| x == id);
                    // On Gmail only from one of the person's labels (round 5): from Trash or Spam
                    // adding the Inbox label wouldn't take it out of there.
                    let in_label = here.as_deref().and_then(|h| dir.boxes.iter().find(|b| b.id == h)).is_some_and(|b| crate::mail::dir::Role::of(&b.role) == crate::mail::dir::Role::Other);
                    if (labels_move || rights.move_to)
                        && let Some(inbox) = inbox.filter(|i| if labels_move { in_label } else { writable(i) })
                        && here.as_deref().is_some_and(|h| h != inbox)
                        && !out.iter().any(|c| c.event == Event::MoveTo(inbox.clone()))
                    {
                        out.push(cmd(Conversation, "Move to Inbox", Event::MoveTo(inbox), &[]));
                    }
                }
            }
        }
        Some(Item::More(_)) => out.push(cmd(Conversation, "Show all", Event::OpenCursor, OPEN)),
        Some(Item::Stack(id)) => {
            let name = spec.sections.iter().find(|x| x.id == id).map_or(id, |x| x.name);
            let open = spec.presentation == Presentation::Shelf && s.route().open.contains(&id);
            out.push(cmd(Conversation, format!("{} {name}", if open { "Close" } else { "Open" }), Event::OpenCursor, OPEN));
            if s.list().stack(id).is_some_and(|st| st.archivable) {
                out.push(cmd(Conversation, format!("Mark all in {name} done"), Event::Archive, ARCHIVE));
            }
        }
        None => {}
    }
    // Contributed commands (contributed.rs): on the picks, else the one conversation in question,
    // listed with the conversation's own commands; none on a draft's row or under a new message.
    let one = s.alone_target().map(|k| Item::Thread(k.clone())).or_else(|| s.cursor()).filter(|_| !covered && !(s.in_drafts() && s.finder().is_none() && s.list_shown()));
    let n = if covered || s.picking_everything() { 0 } else if s.picking() && s.alone_target().is_none() { s.picked_count() } else { usize::from(matches!(one, Some(Item::Thread(_)))) };
    for e in crate::contributed::offered(s, n, |at| at.menu) {
        out.push(cmd(Conversation, e.name.into_owned(), Event::Contributed(e.id.into_owned()), crate::contributed::keys_of(e.key)));
    }
    if *s.reply() != Reply::Closed || s.composing_new() {
        out.push(cmd(Conversation, "Add Cc and Bcc", Event::ShowCc, ADD_CC));
    }
    if *s.reply() != Reply::Closed {
        out.push(cmd(Conversation, w::SEND, Event::SendMessage, SEND));
        if matches!(s.reply(), Reply::Open { .. }) {
            out.push(cmd(Conversation, w::SEND_DONE, Event::SendAndDone, SEND_DONE));
        }
        // Send later, as ⌥⌘↩ in the composer: the demo's mail has no outbox to wait in.
        if !s.directory().demo() {
            out.push(cmd(Conversation, w::asking(w::SEND_LATER), Event::CommandsWith(LATER_VERB.into()), &[]));
        }
        // Remind me if no reply, once it has gone (a Gmail account's).
        if s.directory().accounts.iter().any(|a| a.info.kind == "google") {
            out.push(cmd(Conversation, w::asking(w::FOLLOW_UP), Event::CommandsWith(FOLLOW_VERB.into()), &[]));
        }
        out.push(cmd(Conversation, w::DISCARD_DRAFT, Event::DiscardDraft, &[]));
        out.push(cmd(Conversation, w::WRITE_DRAFT, Event::Write(crate::write::Act::Start), WRITE));
        for (n, snippet) in s.settings().snippets.iter().enumerate().filter(|(_, x)| !x.text.trim().is_empty()) {
            out.push(cmd(Conversation, w::insert_snippet(&snippet.name), Event::Snippet(crate::parts::snippets::Act::Insert(n)), &[]));
        }
    } else if s.directory().accounts.iter().any(|a| crate::compose::can_compose(s.directory(), &a.info.id) == crate::compose::Can::Yes) {
        out.push(cmd(Conversation, "New message", Event::Compose(crate::compose::Mode::New), NEW_MESSAGE));
    }
    for (id, label) in s.new_drafts() {
        out.push(cmd(GoTo, format!("Draft: {label}"), Event::OpenDraft(id.clone()), &[]));
    }
    // A message whose sending isn't known, wherever it was written from (a new message has no
    // conversation to show it in).
    for (id, label, again) in s.unclear() {
        out.push(cmd(Conversation, format!("Check again: {label}"), Event::CheckAgain(*id), &[]));
        if *again {
            out.push(cmd(Conversation, format!("Send again: {label}"), Event::SendAgain(*id), &[]));
        }
    }
    // Reading the open conversation by keys: message to message, unfold, details, quoted text,
    // the sender's address.
    if matches!(s.selection(), Selection::Reading { .. })
        && s.reader().page.as_ref().is_some_and(|p| !p.messages.is_empty())
    {
        out.push(cmd(Conversation, w::NEXT_MESSAGE, Event::MessageStep(1), NEXT_MESSAGE));
        out.push(cmd(Conversation, w::PREVIOUS_MESSAGE, Event::MessageStep(-1), PREVIOUS_MESSAGE));
        if s.reader_at().is_some() {
            out.push(cmd(Conversation, w::FOLD, Event::ToggleAt, FOLD_MESSAGE));
        }
        out.push(cmd(Conversation, w::MESSAGE_DETAILS, Event::DetailsAt, MESSAGE_DETAILS));
        out.push(cmd(Conversation, w::QUOTED, Event::QuoteAt, QUOTED_TEXT));
        out.push(cmd(Conversation, w::COPY_SENDER, Event::CopySender, COPY_SENDER));
        out.push(cmd(Conversation, "Find in conversation", Event::FindHere, FIND_HERE));
        out.push(cmd(Conversation, "Print conversation…", Event::Print, PRINT));
        out.push(cmd(Conversation, "Print all messages…", Event::PrintAll, &[]));
        if s.first_new().is_some() {
            out.push(cmd(Conversation, w::FIRST_NEW, Event::FirstNew, FIRST_NEW));
        }
        out.push(cmd(Conversation, w::NEWEST, Event::Newest, NEWEST));
        if s.invitation_target().is_some() {
            use crate::mail::invite::Partstat;
            out.push(cmd(Conversation, "Accept invitation", Event::AnswerInvitationAt(Partstat::Accepted), &[]));
            out.push(cmd(Conversation, "Maybe to invitation", Event::AnswerInvitationAt(Partstat::Tentative), &[]));
            out.push(cmd(Conversation, "Decline invitation", Event::AnswerInvitationAt(Partstat::Declined), &[]));
        }
        if let Some(id) = s.reader().page.as_ref().and_then(|p| p.messages.iter().rev().find(|m| s.unsubscribe_of(&m.header.id).is_some() && s.unsub_state(&m.header.id).is_none_or(|st| matches!(st, crate::mail::UnsubState::Failed(_))))).map(|m| m.header.id.clone()) {
            out.push(cmd(Conversation, w::UNSUBSCRIBE, Event::Unsubscribe(id), UNSUBSCRIBE));
        }
    }
    // The open conversation's HTML message, as plain text or in the browser.
    if matches!(s.selection(), Selection::Reading { .. })
        && let Some(id) = s.html_target()
    {
        out.push(cmd(Conversation, if s.is_plain(&id) { w::SHOW_FORMATTED } else { w::SHOW_PLAIN }, Event::TogglePlain, &[]));
        out.push(cmd(Conversation, w::OPEN_IN_BROWSER, Event::OpenInBrowser, &[]));
    }
    // A sign-in code: the open conversation's, or the cursor's row's while it's fresh.
    if let Some((key, code)) = s.code_target().filter(|_| !covered) {
        out.push(cmd(Conversation, format!("{} {code}", crate::parts::glance::COPY_CODE), Event::Glance(crate::mail::smart::Act::CopyCode(key, code.clone())), &[]));
    }
    if s.can_undo() {
        out.push(cmd(Conversation, "Undo", Event::Undo, UNDO));
    }
    if s.can_redo() {
        out.push(cmd(Conversation, "Redo", Event::Redo, REDO));
    }

    // Picking: X, Shift-J/K, Cmd-A. In the list Escape lets them go; reading a conversation, it
    // goes back to the list and keeps them (Back takes Escape there).
    if s.picking() && !covered {
        let keys = if matches!(s.selection(), Selection::Reading { .. }) { &[] } else { CLEAR_PICKS };
        out.push(cmd(Conversation, format!("Clear selection ({})", s.picked_count()), Event::ClearPicks, keys));
        // Worded as the band words it: in search, the results (5R3: "Select all 74 in Inbox").
        if let Some(words) = s.more_to_pick_words() {
            out.push(cmd(Conversation, words, Event::PickEverything, &[]));
        }
    }
    // One group, together, so the menu shows one heading for them.
    if let Some(Item::Thread(key)) = s.cursor().filter(|_| !covered) {
        out.push(cmd(Conversation, if s.is_picked(&key) { "Unselect" } else { "Select" }, Event::TogglePick, PICK));
        out.push(cmd(Conversation, "Select down", Event::ExtendPick(1), EXTEND_DOWN));
        out.push(cmd(Conversation, "Select up", Event::ExtendPick(-1), EXTEND_UP));
    }
    if !covered && ((s.list_shown() && !s.in_scheduled()) || s.finder().is_some()) {
        out.push(cmd(Conversation, "Select all", Event::PickAll, SELECT_ALL));
    }
    if !covered {
        out.push(cmd(Move, w::NEXT_CONVERSATION, Event::Move(1), NEXT));
        out.push(cmd(Move, w::PREVIOUS_CONVERSATION, Event::Move(-1), PREVIOUS));
    }
    if s.can_go_back() {
        out.push(cmd(Move, "Back", Event::Back, BACK));
    }
    if s.has_tabs() {
        // Not over the attachment browser: those tabs are the list's, not what's seen.
        if !s.browsing() {
            out.push(cmd(Move, w::NEXT_TAB, Event::StepTab(1), NEXT_TAB));
            out.push(cmd(Move, w::PREVIOUS_TAB, Event::StepTab(-1), PREVIOUS_TAB));
        }
        for t in s.tabs() {
            out.push(choice(GoTo, t.name, t.event, t.active));
        }
    }
    if spec.scope == Scope::Navigator {
        if s.has_switcher() {
            out.push(cmd(GoTo, w::FOLDERS, Event::ToggleSwitcher, if s.list_shown() { FOLDERS } else { &[] }));
        }
        let route = s.route();
        let current = &route.scope;
        let dir = s.directory();
        // The places G goes to, with the pair that does.
        for (c, e) in s.go_places() {
            out.push(Command { chord: Some(place_chord(c)), ..choice(GoTo, e.label.clone(), Event::SetScope(e.scope.clone()), *current == e.scope) });
        }
        for a in dir.accounts.iter().filter(|_| dir.accounts.len() > 1) {
            if let Some(b) = dir.inbox_of(&a.info.id) {
                let scope = MailScope::Mailbox(inbox_core::model::MailboxId::new(b.id.clone()));
                let checked = *current == scope;
                out.push(choice(GoTo, format!("{} inbox", a.info.name), Event::SetScope(scope), checked));
            }
        }
        // Every other mailbox, by name, once the search has words, so the empty menu stays short.
        if !s.command_query().is_empty() {
            for a in &dir.accounts {
                // Starred is offered once, above; with one account a place needs no "in …".
                for b in dir.boxes_of(&a.info.id).filter(|b| !matches!(super::dir::Role::of(&b.role), super::dir::Role::Inbox | super::dir::Role::Starred)) {
                    let scope = MailScope::Mailbox(inbox_core::model::MailboxId::new(b.id.clone()));
                    let checked = *current == scope;
                    let words = if dir.accounts.len() > 1 { format!("{} in {}", super::nav_name(b), a.info.name) } else { super::nav_name(b).to_owned() };
                    out.push(choice(GoTo, words, Event::SetScope(scope), checked));
                }
            }
            // Cleanup, from the inbox (mail/clean.rs); the screener (mail/screen.rs).
            out.push(cmd(GoTo, CLEAN_UP, Event::Clean(super::clean::Act::Open), &[]));
            if s.screener_on() && !s.screened().is_empty() {
                out.push(cmd(GoTo, "Review new senders", Event::Screen(super::screen::Act::Open), &[]));
            }
            out.push(cmd(Settings, if s.screener_on() { "Stop screening new senders" } else { "Screen new senders" }, Event::Screen(super::screen::Act::Turn(!s.screener_on())), &[]));
            // Scheduled, while something is (the app's own place, not the directory's).
            if !s.scheduled().is_empty() {
                out.push(choice(GoTo, w::SCHEDULED, Event::SetScope(MailScope::Mailbox(inbox_core::model::MailboxId::new(crate::mail::SCHEDULED_PLACE.to_owned()))), s.in_scheduled()));
            }
        }
    }
    // The default layout's list is already all of the mailbox.
    if spec.all_view && !s.plain() {
        out.push(choice(GoTo, "All mail", Event::SetAll(true), s.route().all));
    }

    // Runway, Editorial and Shelf left the interface (the default layout is the product), and
    // a lone "Column layout" would switch nothing.
    if spec.readers.len() > 1 {
        for r in spec.readers {
            out.push(choice(Layout, format!("Reading pane: {}", r.name().to_lowercase()), Event::SetReader(*r), view.reader == *r));
        }
    }
    // "/" opens search, and from its results goes back to its field.
    if s.plain() {
        out.push(cmd(GoTo, if s.finder().is_some() { "Back to the search field" } else { "Search this mailbox" }, Event::FindOpen, FIND));
    }
    if s.plain() {
        let bundles = if s.bundles() { "Turn bundles off" } else { "Turn bundles on" };
        out.push(cmd(Layout, bundles, Event::SetBundles(!s.bundles()), &[]));
        let label = if s.nav_hidden() { w::SHOW_ASIDE } else { w::HIDE_ASIDE };
        out.push(cmd(Layout, label, Event::SetNavigator(s.nav_hidden()), SIDEBAR));
    } else if spec.navigator_rule == NavigatorRule::Optional {
        let label = if view.navigator { "Hide sidebar" } else { "Show sidebar" };
        out.push(cmd(Layout, label, Event::SetNavigator(!view.navigator), SIDEBAR));
    }
    for d in inbox_core::Density::ALL {
        out.push(choice(Group::Density, d.name(), Event::SetDensity(d), view.density == d));
    }
    let settings = s.settings();
    for a in inbox_core::Appearance::ALL {
        out.push(choice(Group::Appearance, a.name(), Event::SetAppearance(a), settings.appearance == a));
    }
    for a in Accent::ALL {
        out.push(choice(Group::Appearance, format!("Accent: {}", a.name()), Event::SetAccent(a), settings.accent == a));
    }
    for t in TextSize::ALL {
        out.push(choice(Group::Appearance, format!("Text size: {}", t.name()), Event::SetTextSize(t), settings.text_size == t));
    }
    if *s.overlay() != Overlay::Settings {
        out.push(cmd(Group::Settings, "Open settings", Event::OpenSettings, SETTINGS));
    }
    // Each section of Settings by name (round 17): the sheet opens scrolled to it.
    for (words, heading) in [("Settings: Accounts", "accounts-heading"), ("Settings: Addresses you send from", "signatures"), (w::SETTINGS_THIS_COMPUTER, "mac-heading"), ("Settings: Appearance", "appearance-heading"), ("Settings: Inbox", "inbox-heading"), ("Settings: Always show images from", "images"), ("Settings: Rules", super::rules::SECTION)] {
        out.push(cmd(Group::Settings, words, Event::OpenSettingsAt(heading), &[]));
    }
    // Nothing to check before there's an account (the Mac's Mailbox menu reads this too).
    if !s.directory().demo() && !s.directory().none() {
        out.push(cmd(GoTo, w::CHECK_MAIL, Event::CheckMail, CHECK_MAIL));
        // Unread mail everywhere: Search for "is:unread", without typing it.
        out.push(cmd(GoTo, w::UNREAD_SEARCH, Event::FindWith("is:unread".into()), &[]));
    }
    // Somewhere in a long mailbox by its date (the picker takes a month and year).
    // Not in the bundled inbox: the engine lands a sectioned layout at its end, and not over
    // the attachment browser: that date is the hidden list's.
    if s.finder().is_none() && !s.browsing() && s.list().total() > 0 && !s.bundled_here() {
        out.push(cmd(GoTo, w::asking("Go to date"), Event::CommandsWith(DATE_VERB.into()), &[]));
    }
    // The sidebar's Mark All as Read, by the keys too (review 9), for the mailbox in view. Not
    // while the attachment browser covers it: it would mark mail the person can't see.
    if s.finder().is_none() && !s.browsing() && s.directory().unread(&s.route().scope) > 0 {
        // In a split, the split's (its row in the drawer marks the whole mailbox).
        let event = if s.splits().len() > 1 { Event::MarkSplitRead } else { Event::MarkAllRead(s.route().scope.clone()) };
        out.push(cmd(GoTo, w::MARK_ALL_READ, event, &[]));
    }
    // Gmail labels (round 5): a new one in the account in view (each Gmail account's, where
    // the view spans several), and Rename and Delete for the label in view.
    if s.finder().is_none() {
        let dir = s.directory();
        let gmail = |a: &&inbox_api::Account| a.info.kind == "google" && !super::dir::Rights::of(a).read_only();
        let here = match &s.route().scope {
            MailScope::Mailbox(id) => dir.mailbox(id),
            _ => None,
        };
        // A place of one account: its own; one that spans them (Inboxes, Sent, Spam…: no
        // account of its own), every Gmail account's.
        let accounts: Vec<&inbox_api::Account> = match here.filter(|b| !b.account.is_empty()) {
            Some(b) => dir.accounts.iter().filter(|a| a.info.id == b.account).filter(gmail).collect(),
            None => dir.accounts.iter().filter(gmail).collect(),
        };
        for a in &accounts {
            let label = if accounts.len() > 1 { format!("New label in {}…", a.info.name) } else { "New label…".to_owned() };
            out.push(cmd(Group::Settings, label, Event::LabelNew(a.info.id.clone()), &[]));
        }
        if let Some(b) = here.filter(|b| super::dir::Role::of(&b.role) == super::dir::Role::Other)
            && accounts.iter().any(|a| a.info.id == b.account)
        {
            out.push(cmd(Group::Settings, format!("Rename label “{}”…", b.name), Event::LabelRenameAsk { account: b.account.clone(), label: b.id.clone(), name: b.name.clone() }, &[]));
            out.push(cmd(Group::Settings, format!("Delete label “{}”…", b.name), Event::LabelDeleteAsk { account: b.account.clone(), label: b.id.clone(), name: b.name.clone() }, &[]));
        }
    }
    out.push(cmd(Group::Settings, "Add account", Event::AddAccount, &[]));
    out.push(cmd(Group::Settings, "New rule", Event::Rule(super::rules::Act::New(String::new())), &[]));
    if let MailScope::Mailbox(id) = &s.route().scope
        && s.can_pin(id.as_str())
    {
        let words = if s.is_pinned(id.as_str()) { w::UNPIN } else { w::PIN };
        out.push(cmd(Layout, format!("{words} “{}”", s.title()), Event::TogglePin(id.as_str().to_owned()), &[]));
    }
    if !settings.is_preset_default() {
        out.push(cmd(Group::Settings, format!("Reset to {}", spec.name), Event::ResetPreset, &[]));
    }
    if !settings.is_appearance_default() {
        out.push(cmd(Group::Settings, "Reset appearance", Event::ResetAppearance, &[]));
    }
    out.extend(s.split_commands());
    // The ways into the attachment browser from here (browse.rs).
    out.extend(super::browse::entries(s));
    out.push(cmd(Group::Settings, w::KEYBOARD_SHORTCUTS, Event::ToggleShortcuts, SHORTCUTS));
    out
}

/// The verb "Go to date…" puts before the field.
pub const DATE_VERB: &str = "Go to date ";

/// The verb "Remind me…" puts before the field.
pub const REMIND_VERB: &str = "Remind me ";

/// "Remind me …": the times it offers, narrowed by what's typed ("tomorrow", "in 3 days").
pub(super) fn remind_matches(s: &Mail, query: &str) -> Option<Vec<Command>> {
    let rest = query.strip_prefix(REMIND_VERB)?.trim().to_lowercase();
    let clock = s.clock();
    let mut times: Vec<(String, i64)> = Vec::new();
    // Three hours on, while that's still today's working hours.
    let soon = clock.now_ms + 3 * 3_600_000;
    if soon < clock.at(0, 20, 0) {
        times.push(("Later today".into(), soon));
    }
    for (words, at) in crate::compose::later_choices(clock) {
        times.push((words.to_owned(), at));
    }
    times.push(("In a week".into(), clock.at(7, 8, 0)));
    times.push(("In a month".into(), clock.at(30, 8, 0)));
    times.retain(|(t, _)| rest.is_empty() || t.to_lowercase().contains(&rest));
    // A time typed as send later takes it ("friday 3pm", "in 4 hours"), with the presets it names.
    if let Some(at) = clock.parse_when(&rest).filter(|at| times.iter().all(|t| t.1 != *at)) {
        let mut out = vec![cmd(Group::Conversation, format!("{REMIND_VERB}{}", clock.when(at)), Event::Remind(at), &[])];
        times.sort_by_key(|t| t.1);
        out.extend(times.into_iter().map(|(t, at)| cmd(Group::Conversation, format!("{REMIND_VERB}{t} · {}", clock.time(at)), Event::Remind(at), &[])));
        return Some(out);
    }
    times.sort_by_key(|t| t.1);
    times.dedup_by_key(|t| t.1);
    Some(times.into_iter().map(|(t, at)| cmd(Group::Conversation, format!("{REMIND_VERB}{t} · {}", if t.starts_with("In a") { clock.when(at) } else { clock.time(at) }), Event::Remind(at), &[])).collect())
}

/// The verb "Remind me if no reply…" puts before the field.
pub const FOLLOW_VERB: &str = "Remind me if no reply ";

/// "Remind me if no reply …": in two days, three or a week (each at 8:00 AM), or a time typed as
/// Remind me reads it. Set while writing, it's counted from when the message goes.
pub(super) fn followup_matches(s: &Mail, query: &str) -> Option<Vec<Command>> {
    let rest = query.strip_prefix(FOLLOW_VERB)?.trim().to_lowercase();
    // The presets follow the command (commands::build): on a conversation, only where the person
    // wrote last; while writing, the message will be the newest.
    let writing = s.composing_new() || matches!(s.reply(), Reply::Open { .. });
    if !writing && !matches!(s.cursor(), Some(Item::Thread(key)) if s.can_follow_up(&key)) {
        return Some(Vec::new());
    }
    let clock = s.clock();
    let mut times: Vec<(&str, i64)> = vec![("In 2 days", clock.at(2, 8, 0)), ("In 3 days", clock.at(3, 8, 0)), ("In a week", clock.at(7, 8, 0))];
    times.retain(|(t, _)| rest.is_empty() || t.to_lowercase().contains(&rest));
    let mut out = Vec::new();
    if let Some(at) = typed_when(clock, &rest).filter(|at| times.iter().all(|t| t.1 != *at)) {
        out.push(cmd(Group::Conversation, format!("{FOLLOW_VERB}{}", clock.when(at)), Event::FollowUp(at), &[]));
    }
    out.extend(times.into_iter().map(|(t, at)| cmd(Group::Conversation, format!("{FOLLOW_VERB}{t} · {}", clock.when(at)), Event::FollowUp(at), &[])));
    Some(out)
}

/// A time typed so far, as the clock reads it, or with its last word read as the unit of time it
/// starts ("in 2 mi" is two minutes on): the choice holds while a word is typed, not gone for a
/// keystroke and back.
fn typed_when(clock: &inbox_core::LocalClock, rest: &str) -> Option<i64> {
    clock.parse_when(rest).or_else(|| {
        let (head, last) = rest.rsplit_once(' ')?;
        ["minutes", "hours", "days", "weeks"].into_iter().filter(|unit| !last.is_empty() && unit.starts_with(last)).find_map(|unit| clock.parse_when(&format!("{head} {unit}")))
    })
}

/// The verb "Send later…" puts before the field.
pub const LATER_VERB: &str = "Send later ";

/// "Send later …" while writing: later today, the composer's two mornings, and a time typed as
/// Remind me reads it ("friday 3pm", "in 4 hours"). The engine takes a time at least a minute on.
pub(super) fn later_matches(s: &Mail, query: &str) -> Option<Vec<Command>> {
    let rest = query.strip_prefix(LATER_VERB)?.trim().to_lowercase();
    let clock = s.clock();
    let mut times: Vec<(String, i64)> = Vec::new();
    let soon = clock.now_ms + 3 * 3_600_000;
    if soon < clock.at(0, 20, 0) {
        times.push(("Later today".into(), soon));
    }
    for (words, at) in crate::compose::later_choices(clock) {
        times.push((words.to_owned(), at));
    }
    times.retain(|(t, _)| rest.is_empty() || t.to_lowercase().contains(&rest));
    times.sort_by_key(|t| t.1);
    let mut out = Vec::new();
    if let Some(at) = typed_when(clock, &rest).filter(|at| times.iter().all(|t| t.1 != *at)) {
        out.push(cmd(Group::Conversation, format!("{LATER_VERB}{}", clock.when(at)), Event::SendLater(at), &[]));
    }
    out.extend(times.into_iter().map(|(t, at)| cmd(Group::Conversation, format!("{LATER_VERB}{t} · {}", clock.when(at)), Event::SendLater(at), &[])));
    Some(out)
}

/// "March 2019", "mar 2019", "2019-03", "3/2019", "2019": the start of the month (or year)
/// after the one named, in the person's zone, and how to say it ("March 2019").
pub fn parse_month(words: &str) -> Option<(i64, String)> {
    const NAMES: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let lower = words.trim().to_lowercase();
    let parts: Vec<&str> = lower.split(|ch: char| ch.is_whitespace() || ch == '-' || ch == '/' || ch == ',' || ch == '.').filter(|p| !p.is_empty()).collect();
    // Every word is a month's name (three letters or more), a month's number or a year: a
    // word that's neither ("Smarch") isn't a date it understands (6W3), not a year alone.
    let month_word = |p: &str| p.len() >= 3 && NAMES.iter().any(|name| name.starts_with(p));
    if parts.iter().any(|p| p.chars().any(char::is_alphabetic) && !month_word(p)) {
        return None;
    }
    let year = parts.iter().find_map(|p| (p.len() == 4).then(|| p.parse::<i16>().ok()).flatten())?;
    let month = parts.iter().find_map(|p| {
        if let Ok(n) = p.parse::<i8>() { (1..=12).contains(&n).then_some(n) } else { NAMES.iter().position(|name| p.len() >= 3 && name.starts_with(p)).map(|i| i as i8 + 1) }
    });
    let (to_y, to_m) = match month { Some(12) => (year + 1, 1), Some(mm) => (year, mm + 1), None => (year + 1, 1) };
    let start = jiff::civil::Date::new(to_y, to_m, 1).ok()?.to_zoned(inbox_core::time::zone()).ok()?.timestamp().as_millisecond();
    let label = match month { Some(mm) => format!("{} {year}", { let n = NAMES[mm as usize - 1]; let mut s = n[..1].to_uppercase(); s.push_str(&n[1..]); s }), None => year.to_string() };
    Some((start, label))
}

/// New label… and Rename…: the words typed after the verb as the one command, or nothing yet.
pub(super) fn label_matches(s: &Mail, query: &str) -> Option<Vec<Command>> {
    let (account, target) = s.label_for()?;
    let verb = match target {
        None => super::NEW_LABEL_VERB.to_owned(),
        Some((_, name)) => format!("Rename “{name}” to "),
    };
    let rest = query.strip_prefix(&verb)?.trim();
    if rest.is_empty() {
        return Some(Vec::new());
    }
    Some(vec![match target {
        None => cmd(Group::Settings, format!("Create label “{rest}”"), Event::LabelCreate { account: account.clone(), name: rest.to_owned() }, &[]),
        Some((label, from)) => cmd(Group::Settings, format!("Rename to “{rest}”"), Event::LabelRename { account: account.clone(), label: label.clone(), name: rest.to_owned(), from: from.clone() }, &[]),
    }])
}

/// "Go to date …" as typed: the one place it would go, or nothing yet.
pub(super) fn date_matches(_s: &Mail, query: &str) -> Option<Vec<Command>> {
    let lower = query.to_lowercase();
    let rest = lower.strip_prefix(&DATE_VERB.to_lowercase())?;
    Some(parse_month(rest).map(|(before_ms, label)| vec![cmd(Group::GoTo, format!("Go to {label}"), Event::GoToDate { before_ms, label }, &[])]).unwrap_or_default())
}

/// One search: the menu's words as a single row that opens search's place with them.
pub(super) fn mail_matches(_s: &Mail, query: &str) -> Vec<Command> {
    let q = query.trim();
    // L and V put "Label as " and "Move to " there: words for a label, not a search; "Go to
    // date " a month.
    let lower = q.to_lowercase();
    if q.is_empty() || lower.starts_with("label as") || lower.starts_with("move to") || lower.starts_with("go to date") || lower.starts_with("new label in") || lower.starts_with("remind me") || _s.label_for().is_some() {
        return Vec::new();
    }
    vec![cmd(Group::Mail, format!("Search mail for “{q}”"), Event::FindWith(q.to_owned()), &[])]
}

/// The commands whose group and label contain every word of `query`, case-insensitively. A
/// group's matches stay together, so the menu draws its heading once (B11): groups by their
/// best match's rank, Go to first where two rank the same, and within one as they rank now
/// (tier, then shorter name). An action on the conversation named after a label or folder
/// ("Label as Projects", "Move to Projects") only shows once the words start with its verb (as
/// L and V type them), so a person going to a place by its name never changes their mail (2B3).
pub(super) fn filter(commands: Vec<Command>, query: &str) -> Vec<Command> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return commands;
    }
    let first = words[0].as_str();
    let named_action = |label: &str| -> Option<&'static str> {
        [("label as ", "label"), ("remove label ", "remove"), ("move to ", "move")].into_iter().find(|(p, _)| label.to_lowercase().starts_with(p)).map(|(_, verb)| verb)
    };
    // What starts with the words comes first: the whole name, then one of its words ("arch":
    // Archive before Search this mailbox, 4R4).
    let typed = words.join(" ");
    let tier = |c: &Command| {
        let label = c.label.to_lowercase();
        if label.starts_with(&typed) {
            0
        } else if label.split(|ch: char| !ch.is_alphanumeric()).any(|w| w.starts_with(first)) {
            1
        } else {
            2
        }
    };
    // Within a tier the closest name first: "arch" is Archive before "Archive in Work".
    let rank = |c: &Command| (tier(c), if tier(c) < 2 { c.label.chars().count() } else { 0 });
    // A group's matches stay together, so the menu draws its heading once: groups by their best
    // match's rank, Go to first where two rank the same (a place still wins over acting on
    // mail), and each group's matches by rank, a tie keeping the build's order.
    let mut groups: Vec<(Group, Vec<Command>, (i32, usize))> = Vec::new();
    for c in commands.into_iter().filter(|c| {
        let hay = format!("{} {} {}", c.group.name(), c.label, alias(&c.event)).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str())) && named_action(&c.label).is_none_or(|verb| verb.starts_with(first))
    }) {
        let r = rank(&c);
        match groups.iter_mut().find(|(g, ..)| *g == c.group) {
            Some((_, list, best)) => {
                list.push(c);
                *best = (*best).min(r);
            }
            None => groups.push((c.group, vec![c], r)),
        }
    }
    groups.sort_by_key(|(g, _, best)| (*best, *g != Group::GoTo));
    let mut out = Vec::new();
    for (_, mut list, _) in groups {
        list.sort_by_key(|c| rank(c));
        out.extend(list);
    }
    out
}

/// How many commands, from the first, go above mail under a name: those with a word that starts
/// with what's typed, or, where it's how someone's name starts too, only a word that is it.
pub(super) fn called(commands: &[Command], query: &str, someone: bool) -> usize {
    let typed = query.trim().to_lowercase();
    let word = |w: &str| if someone { w == typed } else { w.starts_with(&typed) };
    let has = |hay: &str| word(hay) || hay.split(|c: char| !c.is_alphanumeric()).any(word);
    commands.iter().take_while(|c| has(&c.label.to_lowercase()) || has(alias(&c.event))).count()
}

/// Other words a person types for a command.
fn alias(event: &Event) -> &'static str {
    match event {
        Event::Archive => "archive done",
        Event::Unarchive => "not done unarchive archive",
        Event::CommandsWith(v) if v == REMIND_VERB => "snooze later",
        Event::CommandsWith(v) if v == LATER_VERB => "schedule",
        Event::CommandsWith(v) if v == FOLLOW_VERB => "follow up nudge",
        Event::Mute(_) => "silence ignore",
        Event::Block(_) => "sender spam",
        Event::Delete => "trash",
        Event::Clean(super::clean::Act::Open) => "cleanup tidy senders newsletters unsubscribe",
        Event::Screen(super::screen::Act::Turn(_)) => "screener new senders first-time unknown",
        Event::Screen(super::screen::Act::Open) => "screener new senders",
        Event::SetNavigator(_) => "sidebar column",
        Event::ToggleSwitcher => "folders switch mailbox sidebar menu",
        Event::Write(_) => "ai write reply compose opencode help",
        Event::Chip(_) => "quick short reply",
        Event::Snippet(_) => "snippet canned saved reply template",
        Event::Rule(super::rules::Act::New(_)) => "rule rules autopilot filter automate automation when if",
        Event::Split(_) => "tab split saved search filter tab",
        Event::Glance(crate::mail::smart::Act::CopyCode(..)) => "otp 2fa verification sign-in login passcode",
        Event::Contributed(id) => crate::contributed::words(id),
        Event::Files(_) => "attachments documents pictures photos",
        Event::ForwardAttachment => "eml original",
        _ => "",
    }
}

/// Cleanup's command, and its place's name.
pub const CLEAN_UP: &str = "Clean up inbox";
const CLEAN_DONE: &[Hotkey] = &[ch('e')];
const CLEAN_UNSUBSCRIBE: &[Hotkey] = &[ch('u'), Hotkey::primary(Key::Char('u'))];
const CLEAN_KEEP: &[Hotkey] = &[ch('y')];
const CLEAN_SHOW: &[Hotkey] = &[Hotkey::plain(Key::Enter)];
const CLEAN_CLOSE: &[Hotkey] = &[Hotkey::plain(Key::Escape)];

const SCREEN_YES: &[Hotkey] = &[ch('y')];
const SCREEN_NO: &[Hotkey] = &[ch('n')];

/// The screener's commands, for the sender under its cursor (mail/screen.rs keys them too).
fn screen_commands(s: &Mail) -> Vec<Command> {
    use super::screen::Act;
    use Group::*;
    let mut out = Vec::new();
    if let Some(g) = s.screened().get(s.screen_at()).copied() {
        out.push(cmd(Conversation, format!("Let {}'s mail into the inbox", g.name), Event::Screen(Act::Yes), SCREEN_YES));
        out.push(cmd(Conversation, format!("Keep {}'s mail out of the inbox", g.name), Event::Screen(Act::No), SCREEN_NO));
        out.push(cmd(Conversation, format!("Show mail from {}", g.name), Event::Screen(Act::Show), CLEAN_SHOW));
    }
    out.push(cmd(GoTo, "Back to the inbox", Event::Screen(Act::Close), CLEAN_CLOSE));
    out.push(cmd(Settings, "Stop screening new senders", Event::Screen(Act::Turn(false)), &[]));
    out.push(cmd(Settings, w::KEYBOARD_SHORTCUTS, Event::ToggleShortcuts, SHORTCUTS));
    out
}

/// Cleanup's commands, for the sender under its cursor (mail/clean.rs keys them too).
fn clean_commands(s: &Mail) -> Vec<Command> {
    use super::clean::Act;
    use Group::*;
    let mut out = Vec::new();
    if let Some(g) = s.clean_groups().and_then(|gs| gs.get(s.clean_at()).copied()) {
        out.push(cmd(Conversation, format!("Mark all from {} done", g.name), Event::Clean(Act::Done), CLEAN_DONE));
        if s.clean_way(g).is_some() {
            out.push(cmd(Conversation, format!("Unsubscribe from {} and mark all done", g.name), Event::Clean(Act::Unsubscribe), CLEAN_UNSUBSCRIBE));
        }
        out.push(cmd(Conversation, format!("Keep {}", g.name), Event::Clean(Act::Keep), CLEAN_KEEP));
        out.push(cmd(Conversation, format!("Show mail from {}", g.name), Event::Clean(Act::Show), CLEAN_SHOW));
    }
    out.push(cmd(GoTo, "Close Cleanup", Event::Clean(Act::Close), CLEAN_CLOSE));
    out.push(cmd(Settings, w::KEYBOARD_SHORTCUTS, Event::ToggleShortcuts, SHORTCUTS));
    out
}

impl Mail {
    /// What a key does, given the state: the command menu's own keys while it's open, Escape
    /// closing what's on top, then the command bound to the key. None leaves the key alone.
    pub fn event_for_key(&self, key: Hotkey) -> Option<Event> {
        if key == COMMAND_MENU {
            return Some(Event::ToggleCommands);
        }
        match self.overlay() {
            Overlay::Commands { .. } => {
                return match key {
                    Hotkey { key: Key::Escape, .. } => Some(Event::CloseOverlay),
                    Hotkey { key: Key::Up, .. } => Some(Event::CommandMove(-1)),
                    Hotkey { key: Key::Down, .. } => Some(Event::CommandMove(1)),
                    Hotkey { key: Key::Enter, .. } => Some(Event::CommandRun),
                    _ => None,
                };
            }
            // The first run's page has the Settings button: its key too.
            Overlay::AddAccount { .. } if self.directory().none() && SETTINGS.contains(&key) => return Some(Event::OpenSettings),
            Overlay::Settings | Overlay::AddAccount { .. } => return (key.key == Key::Escape).then_some(Event::CloseOverlay),
            // The rule sheet: Escape shrinks Delete's confirm back, else closes (to Settings when
            // it came from there); ⌘↩ presses its primary button.
            Overlay::Rule { .. } => {
                return match key {
                    Hotkey { key: Key::Escape, .. } if self.rules().sheet.as_ref().is_some_and(|s| s.confirm) => Some(Event::Rule(super::rules::Act::AskDelete(false))),
                    Hotkey { key: Key::Escape, .. } => Some(Event::CloseOverlay),
                    Hotkey { key: Key::Enter, primary: true, shift: false } => Some(Event::Rule(super::rules::Act::Primary)),
                    _ => None,
                };
            }
            // "Delete label?": Return deletes, Escape keeps it.
            Overlay::DeleteLabel { .. } => {
                return match key.key {
                    Key::Escape => Some(Event::CloseOverlay),
                    Key::Enter => Some(Event::LabelDeleteConfirm),
                    _ => None,
                };
            }
            Overlay::Switcher { .. } => {
                return match key {
                    Hotkey { key: Key::Escape | Key::Right, .. } => Some(Event::CloseOverlay),
                    Hotkey { key: Key::Up | Key::Char('k'), primary: false, .. } => Some(Event::SwitcherMove(-1)),
                    Hotkey { key: Key::Down | Key::Char('j'), primary: false, .. } => Some(Event::SwitcherMove(1)),
                    Hotkey { key: Key::Enter, .. } => Some(Event::SwitcherRun),
                    // G and a letter go as they do from the list.
                    Hotkey { key: Key::Char(c), primary: false, .. } if self.going() => Some(Event::Go(c)),
                    k if k == GO => Some(Event::GoNext),
                    _ => None,
                };
            }
            Overlay::None => {}
            // The keyboard shortcuts sheet: Escape or ? closes it; nothing else reaches the mail.
            Overlay::Shortcuts => {
                return match key.key {
                    Key::Escape => Some(Event::CloseOverlay),
                    _ if SHORTCUTS.contains(&key) => Some(Event::ToggleShortcuts),
                    _ => None,
                };
            }
        }
        // Cleanup or the screener on screen: their keys alone (mail/clean.rs, screen.rs).
        if self.cleaning() || self.screening() {
            if SHORTCUTS.contains(&key) {
                return Some(Event::ToggleShortcuts);
            }
            return if self.cleaning() { self.clean_key(key) } else { self.screen_key(key) };
        }
        // G, then where.
        if let Hotkey { key: Key::Char(c), primary: false, .. } = key
            && self.going()
        {
            return Some(Event::Go(c));
        }
        if key == GO {
            return Some(Event::GoNext);
        }
        if key.key == Key::Escape && *self.reply() != Reply::Closed {
            return Some(Event::CloseReply);
        }
        self.commands().into_iter().find(|c| c.keys.contains(&key)).map(|c| c.event).or_else(|| {
            // A key that does nothing in Trash or Spam says where the conversation is.
            let letters = [ARCHIVE, REMIND, DELETE];
            let here = matches!(self.cursor(), Some(Item::Thread(k)) if self.in_trash(&k) || self.in_spam(&k));
            (here && !self.composing_new() && *self.reply() == Reply::Closed && letters.iter().any(|l| l.contains(&key))).then_some(Event::HeldHere)
        })
    }
}
