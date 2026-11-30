//! Settings and CLI run the same bounded flow on the existing exclusive writer.
use super::*;
async fn step(send: &mpsc::Sender<Push>, make: impl Fn() -> Command) -> Result<Answer> {
    step_for(send, make, Duration::from_secs(120)).await
}
async fn step_for(send: &mpsc::Sender<Push>, make: impl Fn() -> Command, limit: Duration) -> Result<Answer> {
    let end = tokio::time::Instant::now() + limit;
    loop {
        let (tx, rx) = oneshot::channel();
        send.send(Push::CheckStep {
            command: make(),
            reply: tx,
        })
        .await
        .map_err(|_| Fault::Closed)?;
        match tokio::time::timeout_at(end, rx)
            .await
            .map_err(|_| Fault::Offline)?
            .map_err(|_| Fault::Closed)?
        {
            Err(Fault::Full) if tokio::time::Instant::now() < end => {
                tokio::time::sleep(Duration::from_millis(150)).await
            }
            other => return other,
        }
    }
}
pub(super) async fn run(
    id: u64,
    from: String,
    to: String,
    reply: bool,
    send: mpsc::Sender<Push>,
    progress: broadcast::Sender<CheckProgress>,
    wake: Wake,
) -> Result<Answer> {
    let phase = |op, state: &str| {
        if progress
            .send(CheckProgress {
                request: id,
                action_id: op,
                state: state.into(),
            })
            .is_ok()
        {
            wake()
        }
    };
    phase(None, "starting");
    let Answer::Submission(s) = step(&send, || Command::BeginSendCheck {
        from: from.clone(),
        to: to.clone(),
        reply,
    })
    .await?
    else {
        return Err(Fault::Invalid);
    };
    through(from, to, s, false, &send, &phase).await
}
/// The check Inbox runs by itself once an account can send (sending.rs): to the account's own
/// address, with no hold, said to nobody as it goes.
pub(super) async fn run_auto(a: String, send: mpsc::Sender<Push>) -> Result<Answer> {
    let (tx, rx) = oneshot::channel();
    send.send(Push::AutoCheck { account: a.clone(), reply: tx }).await.map_err(|_| Fault::Closed)?;
    let Answer::Submission(s) = rx.await.map_err(|_| Fault::Closed)?? else {
        return Err(Fault::Invalid);
    };
    through(a.clone(), a, s, true, &send, &|_, _| {}).await
}
/// From the check's message frozen to its end: sent, then found in the sender's Sent and the
/// recipient's Inbox by Message-ID. `quiet`: a sync that can't be had at once (the account's first
/// download under way) doesn't fail it; the lookups are the provider's own either way.
async fn through(
    from: String,
    to: String,
    mut s: inbox_store::submission::Outgoing,
    quiet: bool,
    send: &mpsc::Sender<Push>,
    phase: &(dyn Fn(Option<i64>, &str) + Sync),
) -> Result<Answer> {
    let send = send.clone();
    let op = s.id;
    phase(Some(op), "held");
    tokio::time::sleep(Duration::from_millis(
        (s.due_ms - submission::now()).max(0) as u64 + 1,
    ))
    .await;
    for _ in 0..4 {
        if s.state == "accepted" && s.filing != "pending" && s.filing != "uncertain" {
            break;
        }
        if !matches!(
            s.state.as_str(),
            "held" | "uncertain" | "accepted" | "submitting"
        ) {
            return Err(Fault::ServerRefused);
        }
        let Answer::Submission(next) = step(&send, || Command::DriveOutgoing(op)).await? else {
            return Err(Fault::Invalid);
        };
        s = next;
        phase(Some(op), &s.state);
    }
    if s.state != "accepted" {
        return Err(Fault::ServerRefused);
    }
    phase(Some(op), "syncing");
    for a in [&from, &to] {
        let synced = step_for(&send, || Command::SyncPages { account: a.clone(), max_pages: 1 }, Duration::from_secs(if quiet { 10 } else { 120 })).await;
        if !quiet {
            synced?;
        }
        if from == to {
            break;
        }
    }
    phase(Some(op), "checking");
    for wait in [0, 1, 2, 4, 8, 15] {
        if wait > 0 {
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
        let result = step(&send, || Command::ConfirmSendCheck(op)).await?;
        if matches!(
            result,
            Answer::SendCheck {
                sent: true,
                inbox: true,
                threads: true
            }
        ) {
            phase(Some(op), "confirmed");
            return Ok(result);
        }
    }
    Err(Fault::Provider(s::ProviderFailure::local(
        s::FailureKind::Unavailable,
        "deliveryNotConfirmed",
    )))
}
impl Worker {
    /// Round 12: what a check sends is never left behind: at every start a check's message
    /// still held (the app quit inside its hold) is canceled, never sent later; and the test
    /// messages of checks that ended (the send check's own, and the delivery and identity
    /// checks') are moved to Trash in each account that can be written: exactly their copies
    /// (the sender's by the ID the provider answered, received ones by Message-ID, the
    /// provider's own included, each carrying the check's marker), never anything else.
    pub(super) fn tidy_checks(&mut self) -> Result<()> {
        // A copy of a profile is read, never tidied (what it shows stays as it was taken).
        if crate::api::PROFILE_COPY.lock().unwrap_or_else(|p| p.into_inner()).is_some() {
            return Ok(());
        }
        let canceled = self.store.cancel_held_checks()?;
        if canceled > 0 {
            crate::log::note("check messages", format!("{canceled} held check message(s) canceled at start"));
        }
        let now = submission::now();
        let mut touched = vec![];
        for (a, entries) in self.store.check_copies()? {
            if self.require_mail_writes(&a).is_err() {
                continue;
            }
            let mut n = 0;
            for e in &entries {
                if let Some(conv) = self.store.entry_conversation(&a, e)? {
                    // One account's refusal (no Trash known) doesn't stop the others.
                    match self.store.queue_mail(&a, &conv, std::slice::from_ref(e), &MailAction::Trash, now) {
                        Ok(_) => n += 1,
                        Err(err) if err.already_in_trash() => {}
                        Err(err) => crate::log::note("check message kept", format!("{a}: {err}")),
                    }
                }
            }
            if n > 0 {
                self.schedule_mail(&a)?;
                touched.push(a);
            }
        }
        if !touched.is_empty() {
            self.changed(touched, vec![], true, true, true, false)?;
        }
        Ok(())
    }
}
