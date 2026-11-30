use super::*;
pub(super) fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
impl Worker {
    pub(super) fn begin_draft(
        &mut self,
        a: &str,
        mode: ComposeMode,
        parent: Option<&str>,
        from: Option<&str>,
    ) -> Result<Draft> {
        let owners = self.store.own_addresses(a)?;
        let origin = parent
            .map(|e| self.store.origin(a, e))
            .transpose()?
            .flatten();
        // Round 12: the address it arrived at first (inbox_mail::arrived_at), then To, Cc and
        // the delivery headers, for select_from to take the first verified identity among them.
        let primary = self.store.identity(a).ok().map(|v| v.1);
        let addressed = origin
            .as_ref()
            .map(|o| {
                inbox_mail::arrived_at(&owners, primary.as_deref(), &o.delivery_addresses, &o.to, &o.cc)
                    .into_iter()
                    .chain(o.to.iter().cloned())
                    .chain(o.cc.iter().cloned())
                    .chain(o.delivery_addresses.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let selected = self.store.select_from(a, from, &addressed)?;
        // The quote's date in the person's zone at the time it was sent.
        let offset = origin.as_ref().and_then(|o| o.date_ms).map_or(0, |t| inbox_core::LocalClock::system(t).offset_s);
        let mut d = inbox_mail::make_draft_at(a, &owners, mode, origin, offset).ok_or(Fault::Invalid)?;
        d.from = Some(selected.address);
        self.store.save_new_draft(&d)?;
        // A forward carries the original's files.
        if mode == ComposeMode::Forward
            && let Some(p) = parent
        {
            return self.forward_files(d, a, p);
        }
        Ok(d)
    }
    pub(super) fn freeze_submission(
        &mut self,
        d: &Draft,
        check: Option<(&str, bool)>,
    ) -> Result<Outgoing> {
        self.freeze_held(d, check, 10_000)
    }
    /// As freeze_submission, held `hold_ms` (the check Inbox runs by itself: 0).
    pub(super) fn freeze_held(
        &mut self,
        d: &Draft,
        check: Option<(&str, bool)>,
        hold_ms: i64,
    ) -> Result<Outgoing> {
        // No sign-in here: the server that has one checks what it is given.
        let elsewhere = check.is_none() && self.sends_elsewhere(&d.account);
        if self.google_config(&d.account)?.is_some() {
            self.require_mail_writes(&d.account)?;
        }
        if !elsewhere && !self.store.transport_ready(&d.account)? {
            let reason = if self.google_config(&d.account)?.is_some() {
                "fromNotVerified"
            } else {
                "smtpTestRequired"
            };
            return Err(Fault::Provider(s::ProviderFailure::local(
                s::FailureKind::Permission,
                reason,
            )));
        }
        // The account's send check hasn't passed yet (it runs by itself as soon as the account can
        // send, sending.rs): the message is held as ever and waits for it; nothing goes before.
        if !elsewhere && check.is_none() && !self.store.send_enabled(&d.account)? {
            self.check_again(&d.account);
        }
        let sender = self.store.select_from(&d.account, d.from.as_deref(), &[])?;
        let (name, addr) = (sender.name, sender.address);
        // Date in the person's zone now, as every desktop client writes it.
        let clock = inbox_core::LocalClock::now();
        let files = self.out_files(d)?;
        // A Message-ID of the send's own (round 13: not the draft's, which a phone could send
        // too: the check of an uncertain send knows ours by it), and never the draft's revision
        // marker (freeze_at adds none).
        let f = inbox_mail::freeze_at(d, &name, &addr, clock.now_ms, clock.offset_s, &files).ok_or(Fault::Invalid)?;
        self.check_raw(&d.account, f.raw.len())?;
        let id = self.store.hold(d, f, &name, &addr, now(), check, hold_ms)?;
        self.changed(vec![d.account.clone()], vec![], true, false, false, false)?;
        Ok(self.store.outgoing(id)?)
    }
}

use inbox_store::submission::{Payload, SmtpSettings};
use source_gmail::Gmail;
use zeroize::Zeroizing;
pub(super) enum Delivery {
    Accepted {
        remote: Option<String>,
        thread: String,
        filing: &'static str,
    },
    Uncertain,
    /// Cancelled while uploading: nothing was sent.
    Canceled,
    Rejected(s::SendFailure),
    /// Already sent from another device (round 11): the sent message's entry.
    SentElsewhere(Option<String>),
    /// Round 12: a sent message only resembles it: "may already have been sent".
    MaybeSentElsewhere(Option<String>),
    /// Nothing was sent and nothing the person must fix (refused, not found, timed out before
    /// connecting, rate limited, a server's "try later"): it waits and goes again by itself
    /// with the account's backoff, at once when the network path returns.
    NotSent(Fault),
    Located(Option<s::FoundMail>),
    Filed(&'static str),
}
/// A message on its way out. Nothing of it leaves before `begin` and nothing after `withdraw`;
/// whichever is first settles it, so what was withdrawn is proved unsent.
#[derive(Clone, Default)]
pub(super) struct Sendoff(Arc<std::sync::atomic::AtomicU8>);
impl Sendoff {
    fn settle(&self, to: u8) -> bool {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        self.0.compare_exchange(0, to, AcqRel, Acquire).is_ok()
    }
    fn begin(&self) -> bool {
        self.settle(1)
    }
    fn withdraw(&self) -> bool {
        self.settle(2)
    }
}
pub(super) fn smtp(
    c: &ImapAccount,
    settings: &SmtpSettings,
    dir: &Path,
    fixture: bool,
    pw: Option<&str>,
    at: Option<std::net::IpAddr>,
) -> Result<source_imap::smtp::Smtp> {
    let stored;
    let pass = if let Some(p) = pw {
        p
    } else {
        let (key, host) = settings
            .credential
            .as_deref()
            .map_or((c.credential.as_str(), c.host.as_str()), |k| {
                (k, settings.host.as_str())
            });
        stored = secrets::open(dir, key, host, fixture, c.file)
            .and_then(|v| v.get())
            .map_err(|_| Fault::Credentials)?;
        &stored
    };
    Ok(source_imap::smtp::Smtp::new(
        &settings.host,
        settings.port,
        settings.starttls,
        &settings.user,
        pass,
        c.ca.as_deref().map(Path::new),
        fixture,
        c.oauth.is_some(),
        at,
    )?)
}
/// Whether `host` is the server `known` is: the same name, the same registrable domain
/// (imap.example.com and smtp.example.com), or both this computer (a bridge).
pub(super) fn same_server(host: &str, known: &str) -> bool {
    let (a, b) = (host.trim_end_matches('.'), known.trim_end_matches('.'));
    a.eq_ignore_ascii_case(b)
        || source_imap::loopback(a) && source_imap::loopback(b)
        || inbox_domain::registrable(a).is_some_and(|d| inbox_domain::registrable(b) == Some(d))
}
/// Whether the account's kept sign-in may go to `host`: only to its own servers. A sending server
/// already kept counts when it signs in with that same secret.
pub(super) fn own_server(c: &ImapAccount, kept: Option<&SmtpSettings>, host: &str) -> bool {
    same_server(host, &c.host)
        || kept.is_some_and(|k| k.credential.is_none() && k.host.eq_ignore_ascii_case(host))
        || c.oauth.is_some() && host.eq_ignore_ascii_case(source_gmail::microsoft::SMTP_HOST)
}
impl Worker {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn test_smtp(
        &mut self,
        id: u64,
        a: &str,
        host: String,
        port: u16,
        tls: Tls,
        user: Option<String>,
        password: Option<Zeroizing<String>>,
        sent: Option<String>,
        append: bool,
        asker: Asker,
    ) -> Result<()> {
        let refused = |reason| Fault::Provider(s::ProviderFailure::local(s::FailureKind::Permission, reason));
        let c = self.config(a)?;
        let a = c.name.clone();
        self.store.identity(&a)?;
        let kept = self.store.smtp(&a)?;
        let first = asker == Asker::AnotherDevice;
        if first && kept.is_some() {
            return Err(refused("smtpAlreadySet"));
        }
        if password.is_none() && !own_server(&c, kept.as_ref(), &host) {
            return Err(refused("smtpPasswordNeeded"));
        }
        if host.len() > 253
            || host.is_empty()
            || port == 0
            || host.contains(['/', ':', '@', '\r', '\n'])
                && host.parse::<std::net::IpAddr>().is_err()
            || self.fixture && !source_imap::loopback(&host)
        {
            return Err(Fault::Invalid);
        }
        let sent = if let Some(v) = sent {
            self.store.folder(&a, &v)?
        } else {
            self.store.collection_role(&a, "sent")?
        };
        if self.store.catalog()?.boxes.iter().any(|b| {
            b.account == a
                && b.id == sent
                && matches!(b.role.as_str(), "inbox" | "trash" | "junk" | "all")
        }) {
            return Err(Fault::Invalid);
        }
        let settings = SmtpSettings {
            host,
            port,
            starttls: matches!(tls, Tls::Starttls),
            user: user.unwrap_or_else(|| c.user.clone()),
            credential: password.as_ref().map(|_| uuid::Uuid::new_v4().to_string()),
            sent,
            append,
        };
        let dir = self.dir.clone();
        let fixture = self.fixture;
        let public = first && !fixture;
        let epoch = self.accounts[&a].epoch;
        self.jobs.spawn(async move {
            let result = async {
                let at = match public {
                    true => network::public_addresses(&settings.host, settings.port).await?.first().map(|v| v.ip()),
                    false => None,
                };
                // An OAuth account signs in with an access token, as it sends; what is kept is its
                // refresh token, which goes only to the token endpoint.
                let token = match (&password, c.oauth.is_some()) {
                    (None, true) => Some(super::microsoft::ms_access(&c, &dir, fixture).await?),
                    _ => None,
                };
                let given = password.as_deref().map(String::as_str).or(token.as_deref().map(String::as_str));
                let client = smtp(&c, &settings, &dir, fixture, given, at)?;
                client.test().await?;
                // The SIZE it advertises; a server that won't say is not a failed test.
                let size = client.size_limit().await.ok().flatten();
                let imap = connect(c, dir, fixture, vec![], false).await?;
                imap.validate_sent(&settings.sent, settings.append).await?;
                Ok(size)
            }
            .await;
            Done::SmtpTest {
                id,
                a,
                epoch,
                first,
                settings,
                password,
                result,
            }
        });
        Ok(())
    }
    pub(super) fn save_smtp(
        &mut self,
        a: &str,
        epoch: u64,
        first: bool,
        c: SmtpSettings,
        pw: Option<Zeroizing<String>>,
    ) -> Result<()> {
        if self.accounts.get(a).is_none_or(|w| w.epoch != epoch) {
            return Err(Fault::Stale);
        }
        if self.store.sends_pending(a)? {
            return Err(Fault::Full);
        }
        let old = self.store.smtp(a)?;
        if first && old.is_some() {
            return Err(Fault::Stale);
        }
        if let (Some(h), Some(p)) = (&c.credential, pw) {
            self.store.reserve_handle(h, &c.host, self.fixture)?;
            secrets::open(&self.dir, h, &c.host, self.fixture, self.fixture)
                .and_then(|v| v.put(&p))
                .map_err(|_| Fault::Credentials)?;
        }
        // The person at this computer decides for themselves where it may be.
        let public = first && !self.fixture;
        if public {
            self.store.set_smtp_public(a, true)?;
        }
        self.store.set_smtp(a, &c, old.as_ref())?;
        if !public {
            self.store.set_smtp_public(a, false)?;
        }
        if let Some(o) = old
            && let Some(h) = o.credential
        {
            secrets::open(&self.dir, &h, &o.host, self.fixture, self.fixture)
                .and_then(|v| v.remove())
                .map_err(|_| Fault::Credentials)?;
            self.store.forget_reservation(&h)?;
        }
        self.changed(vec![a.into()], vec![], true, false, false, false)
    }
    pub(super) fn start_delivery(
        &mut self,
        op: i64,
        req: Option<u64>,
        limit: Option<usize>,
        single: bool,
        retry: bool,
    ) -> Result<()> {
        if self.peers.is_some() && self.relays(op)? {
            return Ok(());
        }
        let mut p = self.store.payload(op)?;
        let a = p.status.account.clone();
        // Round 11: a draft begun elsewhere as a new message names no thread (Google refuses
        // its own draft's thread once that draft is gone).
        p.draft.thread = self.store.usable_thread(&a, p.draft.thread.as_deref())?;
        // Round 11: the draft's copies on the account, checked before anything is sent.
        let copies = self.store.submission_copies(op)?;
        let sent = self.store.sent_box(&a)?;
        let settings = self.store.smtp(&a)?;
        let fixture = self.fixture;
        let dir = self.dir.clone();
        if p.status.state == "held" {
            let validate = (|| -> Result<()> {
                if self.google_config(&a)?.is_some() {
                    self.require_mail_writes(&a)?;
                }
                self.store.select_from(&a, Some(&p.from), &[])?;
                if let Some(dest) = &p.status.check_to {
                    let (_, addr) = self.store.identity(dest)?;
                    if (dest == &a && p.status.reply) || p.envelope != [addr] {
                        return Err(Fault::Invalid);
                    }
                } else if !self.store.send_enabled(&a)? && !(crate::api::sends_for_run(&a) && self.store.transport_ready(&a)?) {
                    // Its account's check hasn't passed: it waits (sending.rs), never goes before.
                    return Err(if self.store.transport_ready(&a)? { Fault::Full } else { Fault::ReadOnly });
                }
                Ok(())
            })();
            if validate == Err(Fault::Full) {
                self.check_again(&a);
            }
            if let Err(f) = validate {
                if matches!(
                    f,
                    Fault::ReadOnly | Fault::Stale | Fault::Invalid | Fault::Provider(_)
                ) {
                    let why = match f {
                        Fault::AuthRequired => s::SendFailure::SignInNeeded,
                        Fault::Provider(p) if p.kind == s::FailureKind::Permission => {
                            s::SendFailure::SenderNotAllowed
                        }
                        _ => s::SendFailure::server(None, "Account or recipient no longer allowed"),
                    };
                    self.store.reject_submission(op, &why)?;
                    self.changed(vec![a.clone()], vec![], true, false, false, false)?;
                }
                return Err(f);
            }
        }
        // An offline or expired sign-in leaves an unsent hold durable.
        let remote = self.remote(&a)?;
        if p.status.state == "held"
            && !self.store.claim_submission(op, now())? {
                return Err(Fault::Stale);
            }
        if p.status.filing == "pending" {
            self.store.filing_state(op, "filing")?;
        }
        self.epoch += 1;
        let epoch = self.epoch;
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progress = self.progress_fn(op, a.clone(), cancel.clone());
        let sendoff = Sendoff::default();
        if p.status.state == "held" {
            self.sendoffs.insert(op, (a.clone(), sendoff.clone()));
        }
        let w = self.accounts.get_mut(&a).ok_or(Fault::Invalid)?;
        w.run = epoch;
        w.writing = true;
        w.deep = false;
        w.request = req;
        w.limit = limit;
        w.state = SyncState::Syncing { pages: 0 };
        w.job = Some(self.jobs.spawn(async move {
            let result = Lane::new(Priority::Interactive)
                .run(deliver(remote, settings, p, &sent, dir, fixture, &*progress, &cancel, copies, &sendoff))
                .await;
            Done::Delivery {
                a,
                epoch,
                op,
                single,
                retry,
                result,
            }
        }));
        Ok(())
    }
    pub(super) fn finish_delivery(
        &mut self,
        a: &str,
        epoch: u64,
        op: i64,
        single: bool,
        retry: bool,
        r: Result<Delivery>,
    ) {
        self.sending.lock().unwrap_or_else(|p| p.into_inner()).remove(&op);
        let sendoff = self.sendoffs.remove(&op);
        if self.accounts.get(a).is_none_or(|w| w.run != epoch) {
            return;
        }
        let result = (|| {
            let st = self.store.outgoing(op)?;
            match r? {
                Delivery::Accepted {
                    remote,
                    thread,
                    filing,
                } => {
                    let sent = self.store.sent_box(a)?;
                    self.store
                        .accepted(op, remote.as_deref(), &thread, &sent, filing, now())?;
                    crate::log::ok_or_note("clean_drafts failed", self.clean_drafts(a));
                    // Round 13: a send went through: whatever blocked sending is lifted.
                    if self.store.clear_send_blocked(a)? {
                        self.publish_account(a);
                        self.notify_account(a);
                    }
                }
                Delivery::Rejected(reason) => {
                    // Round 13: sending turned off by the organisation is the account's trouble
                    // too (reading works; an administrator has to allow it), until a send goes.
                    if reason == s::SendFailure::SubmissionDisabled {
                        self.store.set_send_blocked(a, now(), "submissionDisabled")?;
                        self.publish_account(a);
                        self.notify_account(a);
                    }
                    self.store.reject_submission(op, &reason)?
                }
                Delivery::SentElsewhere(entry) => self.store.refuse_sent_elsewhere(op, entry.as_deref())?,
                Delivery::MaybeSentElsewhere(entry) => self.store.refuse_maybe_sent(op, entry.as_deref())?,
                // Back to waiting; the round fails with why, so the account's backoff (and a
                // returning network path) decides when it goes again.
                Delivery::NotSent(f) => {
                    self.store.requeue_send(op, now())?;
                    self.changed(vec![a.into()], vec![], true, true, true, true)?;
                    return Err(f);
                }
                Delivery::Uncertain => self.store.send_state(op, "uncertain")?,
                Delivery::Canceled => {
                    self.store.cancel_submitting(op)?;
                }
                Delivery::Located(hit) => {
                    if let Some(h) = hit {
                        let sent = self.store.sent_box(a)?;
                        if st.state != "accepted" {
                            self.store.accepted(
                                op,
                                Some(&h.entry),
                                &h.thread,
                                &sent,
                                "confirmed",
                                now(),
                            )?
                        }
                        self.store.ingest_target(a, h.changes)?;
                        self.store.filing_state(op, "confirmed")?;
                    } else if st.state == "accepted" {
                        self.store.filing_state(op, "unconfirmed")?
                    } else if retry {
                        self.store.rehold(op, now())?
                    } else {
                        // Some of it may have left, and not found isn't proof it didn't arrive
                        // (Gmail can keep it under a Message-ID of its own): the person decides.
                        self.store.send_state(op, "unconfirmed")?
                    }
                }
                Delivery::Filed(state) => self.store.filing_state(op, state)?,
            }
            self.changed(vec![a.into()], vec![], true, true, true, true)?;
            // Sent (or back as a draft): copies nothing names any more go.
            crate::log::ok_or_note("store: collect_blobs failed", self.store.collect_blobs(&self.dir));
            Ok(())
        })();
        let Some(w) = self.accounts.get_mut(a) else { crate::log::note("account removed while its job ran", "finish"); return; };
        w.job = None;
        w.writing = false;
        let req = w.request;
        let limit = w.limit;
        if let Err(f) = result {
            // Nothing of it had left: it waits, and goes again by itself.
            let unsent = sendoff.is_some_and(|(_, s)| s.withdraw());
            let kept = if unsent { self.store.requeue_send(op, now()) } else { Ok(()) };
            if kept.and_then(|()| self.store.interrupt_submission(a)).is_err() {
                self.sync_end(a, Err(Fault::Storage))
            } else {
                self.sync_end(a, Err(f))
            }
            return;
        }
        if single {
            w.request = None;
            w.state = SyncState::Idle;
            w.due = Instant::now();
            self.notify_account(a);
            if let Some(id) = req {
                let r = self
                    .store
                    .outgoing(op)
                    .map(Answer::Submission)
                    .map_err(Into::into);
                self.reply(id, r)
            }
        } else if let Err(f) = self.start_sync(a, req, limit) {
            self.sync_end(a, Err(f));
        }
    }
}
impl Worker {
    /// This account's sends (every account's: None) are about to be cut off: those of which
    /// nothing has left wait again, and never leave from this try.
    pub(super) fn withdraw_sends(&mut self, a: Option<&str>) {
        let of: Vec<i64> = self.sendoffs.iter().filter(|(_, (x, _))| a.is_none_or(|a| a == x)).map(|(op, _)| *op).collect();
        for op in of {
            if self.sendoffs.remove(&op).is_some_and(|(_, s)| s.withdraw()) {
                crate::log::ok_or_note("store: requeue_send failed", self.store.requeue_send(op, now()));
            }
        }
    }
}
/// What became of a send that failed. `begun`: some of it may have left.
fn undelivered(e: s::SourceError, begun: bool) -> Delivery {
    match e {
        s::SourceError::Provider(f) if f.reason == "sendCancelled" => Delivery::Canceled,
        s::SourceError::Authorization => Delivery::Rejected(s::SendFailure::SignInNeeded),
        s::SourceError::Unsupported => Delivery::Rejected(s::SendFailure::SenderNotAllowed),
        // Never sent, nothing to fix: wait and go again.
        s::SourceError::NotSent => Delivery::NotSent(Fault::Offline),
        s::SourceError::Tls => Delivery::NotSent(Fault::Certificate),
        s::SourceError::Refused => Delivery::NotSent(Fault::ServerRefused),
        s::SourceError::SendRejected(s::SendFailure::RateLimited { retry_after }) => Delivery::NotSent(Fault::RateLimited(retry_after.unwrap_or(60))),
        s::SourceError::Provider(f) if f.kind == s::FailureKind::RateLimited => Delivery::NotSent(Fault::RateLimited(f.retry_after.unwrap_or(60))),
        s::SourceError::RetryAfter(n) => Delivery::NotSent(Fault::RateLimited(n)),
        s::SourceError::Throttled => Delivery::NotSent(Fault::RateLimited(1)),
        s::SourceError::SendRejected(f) => Delivery::Rejected(f),
        s::SourceError::Provider(f) if f.status.is_some_and(|c| (400..500).contains(&c)) => Delivery::Rejected(s::SendFailure::server(f.status, f.sentence())),
        e if !begun => Delivery::NotSent(e.into()),
        _ => Delivery::Uncertain,
    }
}
fn matched_author(found: &s::FoundMail, from: &str, to: Option<&str>) -> bool {
    found.changes.iter().any(|ch|matches!(ch,s::Change::Entry(e) if e.key==found.entry && e.author.endpoint.as_deref().is_some_and(|v|v.eq_ignore_ascii_case(from)) && to.is_none_or(|addr|e.to.iter().any(|p|p.endpoint.as_deref().is_some_and(|v|v.eq_ignore_ascii_case(addr))))))
}
#[allow(clippy::too_many_arguments)]
async fn deliver(
    remote: google::Remote,
    settings: Option<SmtpSettings>,
    p: Payload,
    sent: &str,
    dir: PathBuf,
    fixture: bool,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &std::sync::atomic::AtomicBool,
    copies: (Vec<String>, Vec<String>, Vec<s::SentLook>),
    sendoff: &Sendoff,
) -> Result<Delivery> {
    // Round 11: never twice. A draft that has (or had) a copy on the account is checked right
    // before every first transmission (held: also after a cut attempt found nothing of ours in
    // Sent and put it back to held): if every copy is gone and a sent message carries its
    // Message-ID, it was sent from another device and nothing is sent from here. The check is
    // part of the send, so it holds when no save of the draft was ever tried.
    if p.status.state == "held" && !(copies.0.is_empty() && copies.1.is_empty()) {
        let found = match &remote {
            google::Remote::Google(c, api) => Gmail::new(api.clone(), c.id.clone(), Some(c.email.clone()), vec![]).sent_elsewhere(&copies.0, &copies.1, &copies.2, sent).await,
            google::Remote::Imap(c, _) => connect(c.clone(), dir.clone(), fixture, vec![], false).await?.sent_elsewhere(&copies.0, &copies.1, &copies.2, sent).await,
        };
        match found? {
            Some((entry, false)) => return Ok(Delivery::SentElsewhere(Some(entry))),
            // Round 12: by resemblance only: the person decides (open it, or send anyway).
            Some((entry, true)) => return Ok(Delivery::MaybeSentElsewhere(Some(entry))),
            None => {}
        }
        // Debug builds only: a test kills the process here, between the check and the send.
        #[cfg(debug_assertions)]
        if let Some(ms) = inbox_source::lab_var!("INBOX_TEST_PAUSE_AFTER_SENT_CHECK").ok().and_then(|v| v.parse::<u64>().ok()) {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }
    if p.status.state == "held" {
        let res = match remote {
            google::Remote::Google(c, api) => {
                let gmail = Gmail::new(api.clone(), c.id, Some(c.email), vec![]);
                // The sign-in and whose account it is, before any of the message: a failure here
                // is of nothing sent.
                let ready = async {
                    api.refresh_now().await?;
                    gmail.look_up(None, &[]).await
                };
                if let Err(e) = ready.await {
                    return Ok(undelivered(e, false));
                }
                if !sendoff.begin() {
                    return Err(Fault::Offline);
                }
                // A large message goes up in pieces: once the first may have left, a connection
                // that fails says nothing of the last.
                let uploading = std::sync::atomic::AtomicBool::new(false);
                let said = |sent, total| {
                    uploading.store(true, std::sync::atomic::Ordering::Relaxed);
                    progress(sent, total);
                };
                match gmail.submit_mime_with(&p.raw, p.draft.thread.as_deref(), &said, cancel).await {
                    Ok((entry, thread)) => Ok(Delivery::Accepted { remote: Some(entry), thread, filing: "provider" }),
                    // The connection was there: TLS that fails now may have failed after it.
                    Err(s::SourceError::Tls) => return Ok(Delivery::Uncertain),
                    Err(s::SourceError::NotSent) if uploading.load(std::sync::atomic::Ordering::Relaxed) => return Ok(Delivery::Uncertain),
                    Err(e) => Err(e),
                }
            }
            google::Remote::Imap(c, _) => {
                let cfg = settings.ok_or(Fault::ReadOnly)?;
                // Round 12: an OAuth (Microsoft) account sends with its access token.
                let token = if c.oauth.is_some() { Some(super::microsoft::ms_access(&c, &dir, fixture).await?) } else { None };
                let at = match network::sending_server(&c, &cfg.host, cfg.port).await {
                    Ok(at) => at,
                    Err(f) => return Ok(Delivery::NotSent(f)),
                };
                let client = match smtp(&c, &cfg, &dir, fixture, token.as_deref().map(|t| t.as_str()), at) {
                    Ok(client) => client,
                    Err(Fault::Credentials | Fault::AuthRequired) => {
                        return Ok(Delivery::Rejected(s::SendFailure::SignInNeeded));
                    }
                    Err(Fault::Certificate) => {
                        return Ok(Delivery::Rejected(s::SendFailure::server(
                            None,
                            "SMTP TLS verification failed",
                        )));
                    }
                    Err(e) => return Err(e),
                };
                if !sendoff.begin() {
                    return Err(Fault::Offline);
                }
                client
                    .submit(&p.from, &p.envelope, &p.raw)
                    .await
                    .map(|()| Delivery::Accepted {
                        remote: None,
                        thread: p
                            .draft
                            .thread
                            .clone()
                            .unwrap_or_else(|| inbox_mail::imap_thread(&c.name, &p.status.mid)),
                        filing: if cfg.append { "pending" } else { "provider" },
                    })
            }
        };
        return Ok(res.unwrap_or_else(|e| undelivered(e, true)));
    }
    if p.status.filing == "pending" {
        let google::Remote::Imap(c, _) = remote else {
            return Err(Fault::Invalid);
        };
        let src = connect(c, dir, fixture, vec![], false).await?;
        if let Some(hit) = src.find_mail(&p.status.mid, sent).await? {
            if !matched_author(&hit, &p.from, None) {
                return Err(Fault::Stale);
            }
            return Ok(Delivery::Located(Some(hit)));
        }
        return Ok(Delivery::Filed(match src.append_sent(sent, &p.raw).await {
            Ok(()) => "filed",
            Err(s::SourceError::Refused) => "failed",
            // Over the server's APPENDLIMIT (round 10): the message went; its copy can't be kept.
            Err(s::SourceError::Provider(p)) if p.kind == s::FailureKind::Limit => "failed",
            Err(_) => "uncertain",
        }));
    }
    // A Sent copy whose APPEND was cut off (the app quit mid-way): looked for by Message-ID
    // first, so a copy the server did keep is never made twice, then appended again.
    let again = p.status.state == "accepted" && p.status.filing == "uncertain" && settings.as_ref().is_some_and(|s| s.append);
    let remote = match remote {
        google::Remote::Imap(c, _) if again => Err(c),
        other => Ok(other),
    };
    if let Err(c) = remote {
        let src = connect(c, dir, fixture, vec![], false).await?;
        if let Some(hit) = src.find_mail(&p.status.mid, sent).await? {
            if !matched_author(&hit, &p.from, None) {
                return Err(Fault::Stale);
            }
            return Ok(Delivery::Located(Some(hit)));
        }
        return Ok(Delivery::Filed(match src.append_sent(sent, &p.raw).await {
            Ok(()) => "filed",
            Err(s::SourceError::Refused) => "failed",
            // Over the server's APPENDLIMIT (round 10): the message went; its copy can't be kept.
            Err(s::SourceError::Provider(p)) if p.kind == s::FailureKind::Limit => "failed",
            // A second failure stops here (no loop); RetrySend asks again.
            Err(_) => "unconfirmed",
        }));
    }
    let Ok(remote) = remote else { return Err(Fault::Invalid) };
    let (src, _, _) = remote.open_source(&dir, false).await?;
    let hit = src.find_mail(&p.status.mid, sent).await?;
    if hit
        .as_ref()
        .is_some_and(|h| !matched_author(h, &p.from, None))
    {
        return Err(Fault::Stale);
    }
    Ok(Delivery::Located(hit))
}

/// Begins with inbox_store::submission::SEND_CHECK_TAG: the cleanup's marker.
const CHECK_SUBJECT: &str = "[Inbox test] Account-to-account delivery";
const CHECK_BODY: &str =
    "This is a test message sent by Crypt to verify delivery between your configured accounts.";
const REPLY_BODY: &str = "This is the Crypt test reply confirming the conversation.";
impl Worker {
    /// `auto`: the check Inbox runs by itself (sending.rs): held for no time, and run whatever
    /// else waits for the account (the person's own messages wait for it).
    pub(super) fn begin_send_check(
        &mut self,
        from: &str,
        to: &str,
        reply: bool,
        auto: bool,
    ) -> Result<Outgoing> {
        let a = self.account_id(from)?;
        let b = self.account_id(to)?;
        // One account checks itself: a send to its own address, found in its Sent and its
        // Inbox (round 9). A reply needs two accounts.
        if a == b && reply {
            return Err(Fault::Invalid);
        }
        for acct in [&a, &b] {
            if !auto && (self.store.sends_pending(acct)? || self.store.mail_pending(acct)?) {
                return Err(Fault::Provider(s::ProviderFailure::local(
                    s::FailureKind::InvalidRequest,
                    "pendingMailActions",
                )));
            }
        }
        let (_, aa) = self.store.identity(&a)?;
        let (_, ba) = self.store.identity(&b)?;
        if a != b && aa.eq_ignore_ascii_case(&ba) {
            return Err(Fault::Invalid);
        }
        let (sender, addr, recipient, dest) = if reply {
            (&b, &ba, &a, &aa)
        } else {
            (&a, &aa, &b, &ba)
        };
        let origin = if reply {
            let root = self.store.checked_root(&a, &b)?;
            let (_, thread) = self
                .store
                .local_match(
                    &b,
                    &root.status.mid,
                    &self.store.collection_role(&b, "inbox")?,
                )?
                .ok_or(Fault::Stale)?;
            Some(inbox_mail::Origin {
                date_ms: None,
                delivery_addresses: vec![],
                thread,
                mid: root.status.mid,
                refs: vec![],
                from: root.from,
                reply_to: vec![],
                to: vec![ba.clone()],
                cc: vec![],
                subject: CHECK_SUBJECT.into(),
                text: CHECK_BODY.into(),
            })
        } else {
            None
        };
        // Round 12: the address it arrived at first (inbox_mail::arrived_at), then To, Cc and
        // the delivery headers, for select_from to take the first verified identity among them.
        let owners = self.store.own_addresses(sender)?;
        let primary = self.store.identity(sender).ok().map(|v| v.1);
        let addressed = origin
            .as_ref()
            .map(|o| {
                inbox_mail::arrived_at(&owners, primary.as_deref(), &o.delivery_addresses, &o.to, &o.cc)
                    .into_iter()
                    .chain(o.to.iter().cloned())
                    .chain(o.cc.iter().cloned())
                    .chain(o.delivery_addresses.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if self.google_config(sender)?.is_some() {
            self.require_mail_writes(sender)?;
        }
        let identity = self.store.select_from(sender, None, &addressed)?;
        let mut draft = inbox_mail::make_draft(
            sender,
            std::slice::from_ref(addr),
            if reply {
                ComposeMode::Reply
            } else {
                ComposeMode::New
            },
            origin,
        )
        .ok_or(Fault::Invalid)?;
        draft.from = Some(identity.address);
        draft.fields.to = vec![dest.clone()];
        draft.fields.subject = CHECK_SUBJECT.into();
        if reply {
            draft.fields.body.insert_str(0, REPLY_BODY)
        } else {
            draft.fields.body = CHECK_BODY.into();
        }
        self.freeze_held(&draft, Some((recipient, reply)), if auto { 0 } else { 10_000 })
    }
    pub(super) fn confirm_send_check(&mut self, id: u64, op: i64) -> Result<()> {
        let p = self.store.payload(op)?;
        let a = p.status.account;
        let b = p.status.check_to.ok_or(Fault::Invalid)?;
        if p.status.state != "accepted" || (a == b && p.status.reply) || p.envelope != [self.store.identity(&b)?.1] {
            return Err(Fault::Invalid);
        }
        let (sa, sb) = (
            self.store.sent_box(&a)?,
            self.store.collection_role(&b, "inbox")?,
        );
        let (ra, rb) = (self.remote(&a)?, self.remote(&b)?);
        let dir = self.dir.clone();
        let (sent_mid, remote) = (p.status.mid, p.status.remote_entry);
        let epochs = (self.accounts[&a].epoch, self.accounts[&b].epoch);
        // Round 12: an IMAP account set not to file its own Sent copy (append off): if the
        // check's message arrives and no Sent copy appears, the server doesn't keep one; Inbox
        // files the check's copy and keeps filing from now on (decided by what the server did,
        // not by a list of providers).
        let fill = match (&ra, self.store.smtp(&a)?) {
            (google::Remote::Imap(c, _), Some(s)) if !s.append => Some((c.clone(), p.raw.clone(), self.fixture)),
            _ => None,
        };
        self.jobs.spawn(async move {
            let result = async {
                let (src_a, _, _) = ra.open_source(&dir, false).await?;
                let (src_b, _, _) = rb.open_source(&dir, false).await?;
                // Round 12 (real Gmail replaces the Message-ID it is sent with on some
                // accounts): the sender's copy read by the ID it answered says the one it
                // stored, which both copies carry.
                let mid = match &remote {
                    Some(e) => src_a.stored_mid(e).await?.unwrap_or_else(|| sent_mid.clone()),
                    None => sent_mid.clone(),
                };
                let (mut x, y) = tokio::try_join!(src_a.find_mail(&mid, &sa), src_b.find_mail(&mid, &sb))?;
                let mut appended = false;
                if x.is_none()
                    && y.is_some()
                    && let Some((c, raw, fixture)) = fill
                {
                    let imap = super::connect(c, dir.clone(), fixture, vec![], false).await?;
                    if imap.append_sent(&sa, &raw).await.is_ok() {
                        appended = true;
                        x = src_a.find_mail(&mid, &sa).await?;
                    }
                }
                Ok::<_, Fault>((x, y, mid, appended))
            }
            .await;
            Done::CheckMail {
                id,
                op,
                a,
                b,
                epochs,
                result,
            }
        });
        Ok(())
    }
    #[allow(clippy::too_many_arguments, reason = "what the check's lookups found, as found")]
    pub(super) fn finish_check(
        &mut self,
        op: i64,
        a: &str,
        b: &str,
        epochs: (u64, u64),
        sa: Option<s::FoundMail>,
        sb: Option<s::FoundMail>,
        mid: &str,
        appended: bool,
    ) -> Result<Answer> {
        if self.accounts.get(a).is_none_or(|w| w.epoch != epochs.0)
            || self.accounts.get(b).is_none_or(|w| w.epoch != epochs.1)
        {
            return Err(Fault::Stale);
        }
        let p = self.store.payload(op)?;
        if appended {
            self.store.set_smtp_append(a, true)?;
            crate::log::note("send check", "the server keeps no Sent copy of what it sends: Crypt files one from now on");
        }
        let receiver = self.store.identity(b)?.1;
        if std::env::var_os("INBOX_LOG").is_some() {
            eprintln!("send check: found sent={} inbox={} (by {mid}); author matches sent={} inbox={}", sa.is_some(), sb.is_some(), sa.as_ref().is_some_and(|h| matched_author(h, &p.from, Some(&receiver))), sb.as_ref().is_some_and(|h| matched_author(h, &p.from, Some(&receiver))));
        }
        let sa = sa.filter(|h| matched_author(h, &p.from, Some(&receiver)));
        let sb = sb.filter(|h| matched_author(h, &p.from, Some(&receiver)));
        let status = p.status;
        let (sent, inbox) = (sa.is_some(), sb.is_some());
        if let Some(h) = sa {
            self.store.ingest_target(a, h.changes)?;
        }
        if let Some(h) = sb {
            self.store.ingest_target(b, h.changes)?;
        }
        let sentbox = self.store.sent_box(a)?;
        let inboxbox = self.store.collection_role(b, "inbox")?;
        let left = self.store.local_match(a, mid, &sentbox)?;
        let right = self.store.local_match(b, mid, &inboxbox)?;
        let mut threads = left.is_some() && right.is_some();
        if std::env::var_os("INBOX_LOG").is_some() {
            eprintln!("send check: stored sent={:?} inbox={:?}", left.as_ref().map(|x| &x.0), right.as_ref().map(|x| &x.0));
        }
        if status.reply {
            let parent = self
                .store
                .payload(op)?
                .draft
                .parent_id
                .ok_or(Fault::Invalid)?;
            let original_left =
                self.store
                    .local_match(a, &parent, &self.store.collection_role(a, "inbox")?)?;
            let original_right = self
                .store
                .local_match(b, &parent, &self.store.sent_box(b)?)?;
            threads &= left.zip(original_left).is_some_and(|(x, y)| x.1 == y.1)
                && right.zip(original_right).is_some_and(|(x, y)| x.1 == y.1);
        }
        if sent && inbox && threads {
            self.store.confirm_check(op)?;
            // Round 12: the check's messages go to Trash once it has proved what it set out to.
            crate::log::ok_or_note("check messages", self.tidy_checks());
        }
        self.changed(vec![a.into(), b.into()], vec![], true, true, true, true)?;
        Ok(Answer::SendCheck {
            sent,
            inbox,
            threads,
        })
    }
}
