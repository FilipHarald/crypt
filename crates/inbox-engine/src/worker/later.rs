//! Snooze and send later (round 11; docs/engine.md "Round 11: snooze" and "send later"):
//! the commands, and the tick that returns snoozed conversations and releases scheduled
//! messages when their time comes (at once at start for anything overdue).
use super::*;
use inbox_store::later::SNOOZE_LABEL;

impl Worker {
    /// The label (Gmail) or folder (IMAP) of the app's own a snoozed conversation waits in.
    fn snooze_label(&self, a: &str) -> Result<Option<String>> {
        Ok(self.store.catalog()?.boxes.into_iter().find(|b| b.account == a && b.name == SNOOZE_LABEL).map(|b| b.id))
    }
    /// Snooze: out of the inbox (moved to the app's label, made first if missing) until `until_ms`.
    pub(super) fn snooze(&mut self, id: u64, key: Key, until_ms: i64) -> Result<()> {
        self.space_ok()?;
        self.require_mail_writes(&key.account)?;
        if until_ms <= submission::now() {
            return Err(Fault::Invalid);
        }
        match self.snooze_label(&key.account)? {
            Some(label) => {
                let r = self.snooze_now(&key, until_ms, &label);
                self.reply(id, r);
            }
            None => {
                // Gmail: the label made first (IMAP needs the folder to exist on the server).
                if self.google_config(&key.account)?.is_none() {
                    return Err(Fault::Provider(s::ProviderFailure::local(s::FailureKind::Permission, "snoozeFolderMissing")));
                }
                let first = !self.snooze_waiting.contains_key(&key.account);
                self.snooze_waiting.entry(key.account.clone()).or_default().push((id, key.clone(), until_ms));
                if first {
                    self.label_command(LABEL_FOR_SNOOZE, key.account.clone(), labels::LabelJob::Create { name: SNOOZE_LABEL.into() })?;
                }
            }
        }
        Ok(())
    }
    fn snooze_now(&mut self, key: &Key, until_ms: i64, label: &str) -> Result<Answer> {
        let ids = self.store.scoped_targets("@inboxes", &key.account, &key.id)?;
        if ids.is_empty() {
            return Err(Fault::Stale);
        }
        let now = submission::now();
        let op = self.store.queue_mail(&key.account, &key.id, &ids, &MailAction::Move { collection: label.to_owned() }, now)?;
        self.store.snooze_add(&key.account, &key.id, until_ms, label, now)?;
        self.schedule_mail(&key.account)?;
        self.changed(vec![key.account.clone()], vec![key.clone()], true, true, true, false)?;
        Ok(op.map_or(Answer::NoChange, Answer::Action))
    }
    /// The snooze label was made (or making it failed): the snoozes waiting on it.
    pub(super) fn snooze_label_made(&mut self, a: &str, result: &Result<Answer>) {
        let waiting = self.snooze_waiting.remove(a).unwrap_or_default();
        for (id, key, until) in waiting {
            let r = match (result, self.snooze_label(a)) {
                (Ok(_), Ok(Some(label))) => self.snooze_now(&key, until, &label),
                (Err(f), _) => Err(*f),
                _ => Err(Fault::Stale),
            };
            self.reply(id, r);
        }
    }
    pub(super) fn unsnooze(&mut self, key: &Key) -> Result<Answer> {
        let z = self.store.snooze_of(&key.account, &key.id)?.ok_or(Fault::Stale)?;
        self.return_snoozed(&z, false)?;
        Ok(Answer::Configured)
    }
    /// Back to the inbox: the label off, Inbox on, unread (when its time came), at the top.
    fn return_snoozed(&mut self, z: &inbox_store::later::Snooze, unread: bool) -> Result<()> {
        let now = submission::now();
        let inbox = self.store.catalog()?.boxes.into_iter().find(|b| b.account == z.a && b.role == "inbox").map(|b| b.id);
        let ids = self.store.scoped_targets(&z.label, &z.a, &z.conversation)?;
        if let Some(inbox) = inbox.filter(|_| !ids.is_empty()) {
            self.store.queue_mail(&z.a, &z.conversation, &ids, &MailAction::Label { collection: inbox, apply: true }, now)?;
            self.store.queue_mail(&z.a, &z.conversation, &ids, &MailAction::Label { collection: z.label.clone(), apply: false }, now)?;
            if unread {
                self.store.queue_mail(&z.a, &z.conversation, &ids, &MailAction::Read(false), now)?;
            }
            self.schedule_mail(&z.a)?;
        }
        if unread {
            self.store.snooze_returned(&z.a, &z.conversation, now)?;
        } else {
            self.store.snooze_cancel(&z.a, &z.conversation)?;
        }
        self.changed(vec![z.a.clone()], vec![Key::new(&z.a, &z.conversation)], true, true, true, false)?;
        Ok(())
    }
    /// Send later: hold a message in the outbox until `at_ms`.
    pub(super) fn send_later(&mut self, id: &str, revision: i64, at_ms: i64) -> Result<Answer> {
        if at_ms <= submission::now() + 10_000 {
            return Err(Fault::Invalid);
        }
        let d = self.store.draft(id)?;
        if d.revision != revision {
            return Err(Fault::Stale);
        }
        let o = self.freeze_submission(&d, None)?;
        self.store.schedule_submission(o.id, at_ms)?;
        self.changed(vec![d.account.clone()], vec![], true, false, false, false)?;
        Ok(Answer::Submission(self.explained(self.store.outgoing(o.id)?)))
    }
    pub(super) fn reschedule(&mut self, op: i64, at_ms: i64) -> Result<Answer> {
        if at_ms <= submission::now() + 10_000 {
            return Err(Fault::Invalid);
        }
        self.store.schedule_submission(op, at_ms)?;
        let o = self.store.outgoing(op)?;
        self.changed(vec![o.account.clone()], vec![], true, false, false, false)?;
        Ok(Answer::Submission(self.explained(o)))
    }
    /// The next time something here is due (a snooze's return, a scheduled send).
    pub(super) fn next_later(&self) -> Option<i64> {
        let a = self.store.next_snooze().ok().flatten();
        let b = self.store.next_scheduled().ok().flatten();
        a.into_iter().chain(b).min()
    }
    /// What is due now: scheduled messages into the ordinary send (sent at once: due now), snoozes
    /// back to the inbox, snoozes moved back elsewhere forgotten. Each at most once.
    pub(super) fn later_tick(&mut self) -> Result<usize> {
        // What was due before this start waits until the others were listened for.
        if self.mesh_starting() {
            return Ok(0);
        }
        let now = submission::now();
        let mut n = 0;
        let mut accounts = BTreeSet::new();
        for op in self.store.scheduled_due(now)? {
            if self.store.release_scheduled(op, now)? {
                n += 1;
                accounts.insert(self.store.outgoing(op)?.account);
            }
        }
        for a in accounts {
            self.schedule_mail(&a)?;
        }
        for (a, c) in self.store.snoozes_ended_elsewhere()? {
            crate::log::note("snooze ended elsewhere", format!("{a} {c}"));
        }
        for z in self.store.snoozes(None)?.into_iter().filter(|z| z.until_ms <= now) {
            if self.require_mail_writes(&z.a).is_ok() {
                self.return_snoozed(&z, true)?;
                n += 1;
            }
        }
        if n > 0 {
            self.changed(vec![], vec![], true, true, true, false)?;
        }
        Ok(n)
    }
}
/// The label job a snooze started (its answer goes to the snoozes waiting, not to a request).
pub(super) const LABEL_FOR_SNOOZE: u64 = (1 << 62) + 11;
