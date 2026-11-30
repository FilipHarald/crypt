//! Sending from the start: the send check runs by itself, to the account's own address, as soon as
//! an account can send (signed in, changes allowed, a verified From; or an outgoing server), and
//! before anything of the person's goes. Their messages are frozen and held as ever and wait for
//! it ("Waiting to send"); nothing goes unchecked. An IMAP account's outgoing server is set up
//! with its own sign-in as it is added (its own server only). A check that doesn't pass is said
//! once (Account.send_check_failed) and tried again by itself, and at once when the person sends.
use super::*;
use inbox_store::submission::SmtpSettings;

/// A check that didn't pass is tried again after 30 s, doubling to 30 minutes.
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_secs(1800);

#[derive(Default)]
pub(super) struct Setup {
    /// Something changed that may let a check run (an account, its sign-in, its server, the
    /// network): looked at on the next turn, at most once a second.
    due: bool,
    looked: Option<Instant>,
    /// Accounts that can send but whose check hasn't passed: the person's messages wait.
    waiting: BTreeSet<String>,
    checks: BTreeMap<String, Check>,
    /// Tries so far of the check (or the server's set-up) under way.
    tries: BTreeMap<String, u32>,
    /// An IMAP account's outgoing server as its discovery named it when it was added (taken once),
    /// and the accounts whose server this run has tried to set up.
    pub(super) hints: BTreeMap<String, inbox_api::SmtpServer>,
    smtp_tried: BTreeSet<String>,
    /// Checks that passed: their test messages go to Trash once a sync has brought them here.
    tidy: BTreeSet<String>,
}
enum Check {
    Running,
    Failed { retry: Instant, tries: u32 },
}
impl Setup {
    /// The person's own messages of this account wait for its send check.
    pub(super) fn waits(&self, a: &str) -> bool {
        self.waiting.contains(a)
    }
    fn retry_due(&self, a: &str) -> bool {
        matches!(self.checks.get(a), Some(Check::Failed { retry, .. }) if *retry <= Instant::now())
    }
}
impl Worker {
    pub(super) fn send_setup_soon(&mut self) {
        self.send_setup.due = true;
    }
    /// The person's own messages of this account wait for its send check.
    pub(super) fn awaits_check(&self, a: &str) -> bool {
        self.send_setup.waits(a)
    }
    /// When the check is tried again (UTC ms), for a waiting message.
    pub(super) fn check_retry_ms(&self, a: &str) -> Option<i64> {
        match self.send_setup.checks.get(a) {
            Some(Check::Failed { retry, .. }) => Some(submission::now() + retry.saturating_duration_since(Instant::now()).as_millis() as i64),
            _ => None,
        }
    }
    /// The person sent from an account whose check hasn't passed: a check that didn't pass goes
    /// again now (their message waits for it either way).
    pub(super) fn check_again(&mut self, a: &str) {
        if let Some(Check::Failed { retry, .. }) = self.send_setup.checks.get_mut(a) {
            *retry = Instant::now();
        }
        self.send_setup.due = true;
    }
    /// A turn of the worker's loop: when something changed, or a check's retry is due.
    pub(super) fn send_setup_tick(&mut self) {
        let retry = self.send_setup.checks.keys().any(|a| self.send_setup.retry_due(a));
        if !self.send_setup.due && !retry || self.send_setup.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.send_setup.due = false;
        self.send_setup.looked = Some(Instant::now());
        // A copy of a profile contacts no server.
        if crate::api::PROFILE_COPY.lock().unwrap_or_else(|p| p.into_inner()).is_some() {
            return;
        }
        for a in self.accounts.keys().cloned().collect::<Vec<_>>() {
            crate::log::ok_or_note("send check", self.set_up_sending(&a));
        }
    }
    fn set_up_sending(&mut self, a: &str) -> Result<()> {
        let was = self.send_setup.waiting.contains(a);
        let enabled = self.store.send_enabled(a)?;
        // No sign-in here: the server that has one sends its messages (relayed).
        let here = self.peers.is_none() || self.has_sign_in(a);
        let ready = !enabled && here && self.store.transport_ready(a)?;
        if ready {
            self.send_setup.waiting.insert(a.to_owned());
        } else {
            self.send_setup.waiting.remove(a);
            // Not able to send yet (an outgoing server to set up first): its retries stay.
            if enabled {
                self.send_setup.checks.remove(a);
                self.said_check(a, None);
            }
        }
        if was && enabled {
            // Passed: what the person sent meanwhile goes now.
            if let Some(w) = self.accounts.get_mut(a) {
                w.due = Instant::now();
            }
            self.changed(vec![a.to_owned()], vec![], true, false, false, false)?;
        }
        if !ready {
            if !enabled && here {
                self.set_up_smtp(a)?;
            }
            return Ok(());
        }
        match self.send_setup.checks.get(a) {
            Some(Check::Running) => return Ok(()),
            Some(Check::Failed { .. }) if !self.send_setup.retry_due(a) => return Ok(()),
            _ => {}
        }
        if self.path == NetworkPath::Offline || self.accounts.get(a).is_none_or(|w| w.state == SyncState::SignInNeeded) {
            return Ok(());
        }
        self.start_auto_check(a);
        Ok(())
    }
    fn start_auto_check(&mut self, a: &str) {
        let tries = match self.send_setup.checks.get(a) {
            Some(Check::Failed { tries, .. }) => *tries,
            _ => 0,
        };
        self.send_setup.checks.insert(a.to_owned(), Check::Running);
        self.send_setup.tries.insert(a.to_owned(), tries);
        crate::log::note("send check", format!("{a}: checking sending by itself (a test message to its own address)"));
        let (push, account) = (self.push.clone(), a.to_owned());
        self.jobs.spawn(async move {
            let result = check::run_auto(account.clone(), push).await;
            Done::AutoCheck { a: account, result }
        });
    }
    /// The check's message, frozen to the account's own address with no hold (nobody takes it
    /// back), whatever else waits or is under way for the account.
    pub(super) fn begin_auto_check(&mut self, a: &str) -> Result<Answer> {
        Ok(Answer::Submission(self.begin_send_check(a, a, false, true)?))
    }
    pub(super) fn auto_check_done(&mut self, a: String, result: Result<Answer>) {
        let tries = self.send_setup.tries.remove(&a).unwrap_or(0);
        match result {
            Ok(Answer::SendCheck { sent: true, inbox: true, threads: true }) => {
                crate::log::note("send check", format!("{a}: passed: sending is on"));
                self.send_setup.checks.remove(&a);
                self.send_setup.tidy.insert(a.clone());
                self.said_check(&a, None);
            }
            other => {
                let fault = match other {
                    Err(f) => f,
                    Ok(_) => Fault::Provider(s::ProviderFailure::local(s::FailureKind::Unavailable, "deliveryNotConfirmed")),
                };
                let tries = tries.saturating_add(1);
                let wait = (FIRST_RETRY * 2u32.saturating_pow(tries - 1)).min(LAST_RETRY);
                crate::log::note("send check", format!("{a}: didn't pass ({fault:?}); again in {} s", wait.as_secs()));
                self.send_setup.checks.insert(a.clone(), Check::Failed { retry: Instant::now() + wait, tries });
                self.said_check(&a, Some(fault));
            }
        }
        self.send_setup.due = true;
        crate::log::ok_or_note("change not announced", self.changed(vec![a], vec![], true, false, false, false));
    }
    /// What the directory says of the account's check (Account.send_check_failed).
    fn said_check(&mut self, a: &str, fault: Option<Fault>) {
        let mut m = self.meta.send_check.write().unwrap_or_else(|p| p.into_inner());
        match fault {
            Some(f) => m.insert(a.to_owned(), f),
            None => m.remove(a),
        };
    }
    /// After a round that read the account to its end: a passed check's test messages go to
    /// Trash once they are here.
    pub(super) fn tidy_after_check(&mut self, a: &str) {
        if self.send_setup.tidy.remove(a) {
            crate::log::ok_or_note("check messages", self.tidy_checks());
        }
    }
    /// An IMAP account with no outgoing server: the one its discovery names (as it was added, or
    /// looked up again), on the account's own server only and with its own sign-in, tested as
    /// TestSmtp tests it and kept; then the check runs. Once a run, or when a retry is due.
    fn set_up_smtp(&mut self, a: &str) -> Result<()> {
        if self.google_config(a)?.is_some() || self.store.smtp(a)?.is_some() {
            return Ok(());
        }
        let Ok(c) = self.config(a) else { return Ok(()) };
        // Microsoft accounts are given theirs as they sign in.
        if c.oauth.is_some() {
            return Ok(());
        }
        let hint = self.send_setup.hints.get(a).cloned();
        let retry = self.send_setup.retry_due(a);
        if matches!(self.send_setup.checks.get(a), Some(Check::Running)) || hint.is_none() && !retry && self.send_setup.smtp_tried.contains(a) {
            return Ok(());
        }
        if self.path == NetworkPath::Offline {
            return Ok(());
        }
        let (Some(address), Ok(sent)) = (self.store.own_address(a)?, self.store.collection_role(a, "sent")) else {
            // No Sent folder named yet (the folder step): tried again once it is.
            return Ok(());
        };
        self.send_setup.hints.remove(a);
        self.send_setup.smtp_tried.insert(a.to_owned());
        let tries = match self.send_setup.checks.get(a) {
            Some(Check::Failed { tries, .. }) => *tries,
            _ => 0,
        };
        self.send_setup.checks.insert(a.to_owned(), Check::Running);
        self.send_setup.tries.insert(a.to_owned(), tries);
        let (dir, fixture, epoch, account) = (self.dir.clone(), self.fixture, self.accounts.get(a).map_or(0, |w| w.epoch), a.to_owned());
        crate::log::note("send check", format!("{a}: setting up its outgoing server"));
        self.jobs.spawn(async move {
            let result = async {
                let found: Vec<(String, u16, bool)> = match hint {
                    Some(h) => vec![(h.host, h.port, matches!(h.tls, Tls::Starttls))],
                    None if fixture => vec![],
                    None => source_gmail::discover::discover(&address, true)
                        .await
                        .smtp
                        .into_iter()
                        .map(|s| (s.host, s.port, s.security == source_gmail::discover::Security::Starttls))
                        .collect(),
                };
                let mut last = Fault::Provider(s::ProviderFailure::local(s::FailureKind::NotFound, "smtpNotFound"));
                for (host, port, starttls) in found.into_iter().filter(|(h, ..)| submission::own_server(&c, None, h)).take(3) {
                    if fixture && !source_imap::loopback(&host) {
                        continue;
                    }
                    let settings = SmtpSettings { host, port, starttls, user: c.user.clone(), credential: None, sent: sent.clone(), append: false };
                    let tried = async {
                        let client = submission::smtp(&c, &settings, &dir, fixture, None, None)?;
                        client.test().await?;
                        let size = client.size_limit().await.ok().flatten();
                        let imap = connect(c.clone(), dir.clone(), fixture, vec![], false).await?;
                        imap.validate_sent(&settings.sent, false).await?;
                        Ok::<_, Fault>(size)
                    }
                    .await;
                    match tried {
                        Ok(size) => return Ok((settings, size)),
                        Err(f) => last = f,
                    }
                }
                Err(last)
            }
            .await;
            Done::SmtpSetUp { a: account, epoch, result }
        });
        Ok(())
    }
    /// An outgoing server tested as the account was added: kept with it, before it is said to be
    /// here, so that it can send at once.
    pub(super) fn smtp_with_add(&mut self, a: &str, tested: Option<(SmtpSettings, Option<u64>)>) {
        let Some((settings, size)) = tested else { return };
        let epoch = self.accounts.get(a).map_or(0, |w| w.epoch);
        let r = self.save_smtp(a, epoch, false, settings, None).and_then(|()| Ok(self.store.set_smtp_size(a, size, submission::now())?));
        match r {
            Ok(()) => {
                self.send_setup.hints.remove(a);
                crate::log::note("send check", format!("{a}: outgoing server set up with the account"));
            }
            Err(f) => crate::log::note("send check", format!("{a}: its outgoing server wasn't kept ({f:?}): set up again after the add")),
        }
    }
    pub(super) fn smtp_set_up(&mut self, a: String, epoch: u64, result: Result<(SmtpSettings, Option<u64>)>) {
        let r = result.and_then(|(settings, size)| {
            self.save_smtp(&a, epoch, false, settings, None)?;
            self.store.set_smtp_size(&a, size, submission::now())?;
            Ok(())
        });
        let tries = self.send_setup.tries.remove(&a).unwrap_or(0);
        match r {
            Ok(()) => {
                crate::log::note("send check", format!("{a}: outgoing server set up"));
                self.send_setup.checks.remove(&a);
            }
            Err(f) => {
                let tries = tries.saturating_add(1);
                let wait = (FIRST_RETRY * 2u32.saturating_pow(tries - 1)).min(LAST_RETRY);
                crate::log::note("send check", format!("{a}: no outgoing server set up ({f:?}); again in {} s", wait.as_secs()));
                self.send_setup.checks.insert(a.clone(), Check::Failed { retry: Instant::now() + wait, tries });
                self.said_check(&a, Some(f));
                crate::log::ok_or_note("change not announced", self.changed(vec![a], vec![], true, false, false, false));
            }
        }
        self.send_setup.due = true;
    }
}
