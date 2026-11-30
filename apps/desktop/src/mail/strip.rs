//! The tabs across the top: the inbox's splits, then the labels the person pinned. The splits'
//! counts are shown only while they're on screen (from the list the engine just gave); from a
//! pinned label they're names to go back by.

use super::*;

/// A tab in the band.
#[derive(Clone, Debug, PartialEq)]
pub struct Tabbed {
    pub key: String,
    pub name: String,
    pub active: bool,
    pub unread: usize,
    pub event: Event,
}

impl Mail {
    /// The tabs in sight, or none where the place isn't an inbox or a pinned label.
    pub fn tabs(&self) -> Vec<Tabbed> {
        let pins = self.pins();
        let here = match &self.route.scope {
            MailScope::Mailbox(id) => Some(id.as_str()),
            _ => None,
        };
        let on_pin = pins.iter().any(|b| Some(b.id.as_str()) == here);
        // While an account's first download is under way counts are still climbing: none.
        let counts = !self.dir.unsettled(&self.route.scope);
        let mut out: Vec<Tabbed> = if self.splits_here() {
            let splits = self.splits();
            if splits.is_empty() {
                // An inbox with nothing in it, or not here yet: its own name, where there are
                // pinned labels to step to.
                if pins.is_empty() || !self.ready() {
                    return Vec::new();
                }
                vec![Tabbed { key: "split-inbox".into(), name: self.title(), active: true, unread: 0, event: Event::SetScope(self.route.scope.clone()) }]
            } else {
                splits.into_iter().map(|s| Tabbed { key: format!("split-{}", s.id), name: s.name.to_owned(), active: s.active, unread: if counts { s.count.unread } else { 0 }, event: Event::SetTab(s.id) }).collect()
            }
        } else if on_pin {
            // The Feed is named where it holds something, and from a label that's unknown.
            PresetId::Splits.spec().sections.iter().filter(|s| s.id != "feed").map(|s| Tabbed { key: format!("split-{}", s.id), name: s.name.to_owned(), active: false, unread: 0, event: Event::SetTab(s.id) }).collect()
        } else {
            return Vec::new();
        };
        self.own_tabs(&mut out, counts && self.splits_here());
        for b in pins {
            let scope = MailScope::Mailbox(m::MailboxId::new(b.id.clone()));
            let name = if b.leaf.trim().is_empty() { b.name.clone() } else { b.leaf.clone() };
            out.push(Tabbed { key: format!("pin-{}", b.id), name, active: Some(b.id.as_str()) == here, unread: self.dir.shown_unread(&scope), event: Event::SetScope(scope) });
        }
        out
    }

    /// The pinned labels that belong to the inbox in view (every account's in All inboxes), in
    /// the order they were pinned.
    fn pins(&self) -> Vec<&inbox_api::BoxInfo> {
        let home = if self.splits_here() { &self.route.scope } else { &self.home };
        let account = self.dir.account_of(home).map(|a| a.info.id.as_str());
        self.labels.pinned.iter().filter_map(|id| self.dir.boxes.iter().find(|b| b.id == *id)).filter(|b| account.is_none_or(|a| a == b.account)).collect()
    }

    /// A label or folder of the person's own that can be pinned.
    pub fn can_pin(&self, id: &str) -> bool {
        self.dir.boxes.iter().any(|b| b.id == id && dir::Role::of(&b.role) == dir::Role::Other)
    }
    pub fn is_pinned(&self, id: &str) -> bool {
        self.labels.pinned.iter().any(|p| p == id)
    }
    pub(super) fn toggle_pin(&mut self, id: String, fx: &mut Effects) {
        if self.is_pinned(&id) {
            self.labels.pinned.retain(|p| *p != id);
        } else if self.can_pin(&id) {
            self.labels.pinned.push(id);
        }
        self.revs.list += 1;
        fx.push(Effect::SavePanes);
    }

    /// A conversation opened from the inbox's Feed is on screen: it's set to be read (the Feed's
    /// reading layout), with no reply box at its end (R still replies).
    pub fn on_feed(&self) -> bool {
        self.splits_here() && self.list.active_tab == Some("feed") && self.open_key().is_some() && self.split_shown().is_none()
    }

    /// Tab and Shift-Tab: the tab before or after, round the ends.
    pub(super) fn step_tab(&mut self, delta: i32, now: f64, fx: &mut Effects) {
        let tabs = self.tabs();
        if tabs.len() < 2 {
            return;
        }
        let at = tabs.iter().position(|t| t.active).unwrap_or(0) as i32;
        let next = &tabs[(at + delta).rem_euclid(tabs.len() as i32) as usize];
        let event = next.event.clone();
        // A pinned label's tab has no event of its own to show it: the row scrolls to it here
        // (the engine's splits and the person's show themselves as they change).
        if let Event::SetScope(_) = event {
            fx.push(Effect::RevealTab(next.key.clone()));
        }
        fx.extend(self.step_inner(event, now));
    }
}
