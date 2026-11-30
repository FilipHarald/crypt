use super::*;
use source_gmail::{Gmail, LIVE_STREAM, STREAM, history_floor};
pub(super) const WARM_BYTES: usize = 8 * 1024 * 1024;
const WARM_MESSAGE: usize = 512 * 1024;
const WARM_COUNT: usize = 640;

impl Worker {
    pub(super) fn restore_warm(&self) -> Result<()> {
        for c in self.store.imap_accounts()? {
            let (st, _) = self.snippet_plan(&c.name, self.path)?;
            self.meta
                .warm
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(c.name, st);
        }
        for c in self.store.google_accounts()? {
            let targets = self.store.warm_threads(&c.id, "@inboxes")?;
            let (messages, bytes) = self.store.warm_usage(&c.id)?;
            let mut ready = 0;
            for t in &targets {
                ready += usize::from(self.store.next_google_body(&c.id, t)?.is_none());
            }
            self.meta
                .warm
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(
                    c.id,
                    PrefetchStatus {
                        path: self.path,
                        targets: targets.len(),
                        ready,
                        messages,
                        bytes,
                        ..Default::default()
                    },
                );
        }
        Ok(())
    }
    pub(super) fn close_eager(&mut self) -> Result<()> {
        let Some(old) = self.opened.take() else {
            return Ok(());
        };
        let abandoned = self
            .hydrating
            .iter()
            .filter(|((k, _), j)| k == &old && !j.spec && j.wait.is_empty())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        let changed = !abandoned.is_empty();
        for k in abandoned {
            if let Some(j) = self.hydrating.remove(&k) {
                j.abort.abort();
                self.meta
                    .body
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&k);
            }
        }
        if changed {
            self.changed(
                vec![old.account.clone()],
                vec![old],
                false,
                false,
                true,
                false,
            )?;
        }
        Ok(())
    }
    pub(super) fn open_google(&mut self, key: Key) -> Result<()> {
        self.meta
            .body
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(k, _), v| k != &key || !matches!(v, ContentState::Failed(_)));
        if self.opened.as_ref() != Some(&key) {
            self.close_eager()?;
        }
        self.opened = Some(key.clone());
        if let Some(client) = self.google_clients.get(&key.account) {
            for ((k, _), job) in &mut self.hydrating {
                if k == &key && job.spec {
                    job.spec = false;
                    client.api.promote(&job.lane);
                }
            }
        }
        if self.store.pin_google_thread(&key.account, &key.id)? > 0 {
            let (messages, bytes) = self.store.warm_usage(&key.account)?;
            let retry = {
                let mut meta = self.meta.warm.write().unwrap_or_else(|e| e.into_inner());
                meta.get_mut(&key.account).is_some_and(|st| {
                    st.messages = messages;
                    st.bytes = bytes;
                    st.capped
                })
            };
            if retry && self.path == NetworkPath::Unmetered {
                self.warm(&key.account)?;
            }
            self.changed(vec![key.account.clone()], vec![], true, false, false, false)?;
        }
        self.advance_open(&key)
    }
    pub(super) fn advance_open(&mut self, key: &Key) -> Result<()> {
        loop {
            let msg = {
                let body = self.meta.body.read().unwrap_or_else(|e| e.into_inner());
                let failed = body
                    .iter()
                    .filter(|((k, _), s)| k == key && matches!(s, ContentState::Failed(_)))
                    .count();
                self.store
                    .missing_google_bodies(&key.account, &key.id, failed + 1)?
                    .into_iter()
                    .find(|m| {
                        !matches!(
                            body.get(&(key.clone(), m.clone())),
                            Some(ContentState::Failed(_))
                        )
                    })
            };
            let Some(msg) = msg else {
                break;
            };
            if self.path != NetworkPath::Offline
                && let Err(f) = self.hydrate(0, key.clone(), msg.clone())
            {
                self.meta
                    .body
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert((key.clone(), msg), ContentState::Failed(f));
                self.changed(
                    vec![key.account.clone()],
                    vec![key.clone()],
                    false,
                    false,
                    true,
                    false,
                )?;
                continue;
            }
            break;
        }
        Ok(())
    }
    pub(super) fn cancel_snippet(&mut self, a: &str) {
        if let Some((_, _, j)) = self.snippets.remove(a) {
            j.abort();
        }
    }
    pub(super) fn cancel_spec(&mut self, a: &str) {
        self.cancel_snippet(a);
        let keys = self
            .hydrating
            .iter()
            .filter(|((k, _), j)| k.account == a && j.spec)
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        for k in keys {
            if let Some(j) = self.hydrating.remove(&k) {
                j.abort.abort();
                self.meta
                    .body
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&k);
                crate::log::ok_or_note("change not announced", self.changed(vec![a.into()], vec![k.0], true, false, true, false));
            }
        }
    }
    pub(super) fn pause_warm(&mut self, a: &str) {
        self.down.insert(a.into());
        self.cancel_spec(a);
        self.cancel_repair(a);
        crate::log::ok_or_note("warm failed", self.warm(a));
    }
    pub(super) fn cancel_account_reads(&mut self, a: &str) {
        self.cancel_spec(a);
        self.cancel_repair(a);
        let obsolete = self
            .hydrating
            .keys()
            .filter(|(k, _)| k.account == a)
            .cloned()
            .collect::<Vec<_>>();
        for k in obsolete {
            if let Some(j) = self.hydrating.remove(&k) {
                j.abort.abort();
                self.meta
                    .body
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&k);
                for id in j.wait {
                    self.reply(id, Err(Fault::Stale));
                }
            }
        }
        if let Some(h) = self.heads.remove(a) {
            h.abort.abort();
            for id in h.wait {
                self.reply(id, Err(Fault::Stale));
            }
        }
        if self.opened.as_ref().is_some_and(|k| k.account == a) {
            self.opened = None;
            self.open_request = None;
        }
        self.scopes.remove(a);
        self.skips.remove(a);
        self.down.remove(a);
        self.meta
            .warm
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(a);
    }
    pub(super) fn set_network(&mut self, path: NetworkPath) -> Result<()> {
        self.real_path = path;
        if self.peers.is_some() {
            self.mesh_network();
        }
        self.meta.told_path.store(super::read::path_code(path), std::sync::atomic::Ordering::Relaxed);
        let path = if self.anyway && matches!(path, NetworkPath::Metered | NetworkPath::Constrained) { NetworkPath::Unmetered } else { path };
        // Another path, another pace: the estimate is measured afresh on it.
        if self.path != path {
            self.meta.pace.write().unwrap_or_else(|p| p.into_inner()).clear();
        }
        self.path = path;
        self.meta.path.store(super::read::path_code(path), std::sync::atomic::Ordering::Relaxed);
        if path == NetworkPath::Unmetered {
            // Backfill that waited for this path goes on now.
            let paused: Vec<String> = std::mem::take(&mut *self.meta.paused.write().unwrap_or_else(|p| p.into_inner())).into_iter().collect();
            for a in paused {
                if let Some(w) = self.accounts.get_mut(&a)
                    && w.job.is_none()
                    && w.state == SyncState::Idle
                {
                    w.due = Instant::now();
                }
            }
        }
        if path == NetworkPath::Unmetered {
            self.down.clear();
        }
        for a in self.accounts.keys().cloned().collect::<Vec<_>>() {
            if path != NetworkPath::Unmetered {
                self.cancel_spec(&a);
                self.cancel_repair(&a);
            }
            if path == NetworkPath::Offline {
                if let Some(h) = self.heads.remove(&a) {
                    h.abort.abort();
                    for id in h.wait {
                        self.reply(id, Err(Fault::Offline));
                    }
                }
                if let Some(w) = self.accounts.get_mut(&a)
                    && let Some(h) = w.job.take()
                {
                    h.abort();
                    w.run = 0;
                    w.writing = false;
                    self.withdraw_sends(Some(&a));
                    self.store.interrupt_writes(&a)?;
                    self.sync_end(&a, Err(Fault::Offline));
                }
            } else if self.auto
                && let Some(w) = self.accounts.get_mut(&a)
                && matches!(
                    w.state,
                    SyncState::Retry {
                        cause: Fault::Offline,
                        ..
                    }
                )
            {
                w.due = Instant::now();
            }
            if path != NetworkPath::Offline
                && let Some(k) = self.opened.clone().filter(|k| k.account == a)
            {
                self.advance_open(&k)?;
            }
            self.warm(&a)?;
            if self.peers.is_none() || self.fetches(&a) && !self.mesh_rests() {
                self.repair(&a)?;
            }
        }
        Ok(())
    }
    fn warm_state(&mut self, a: &str, next: PrefetchStatus) -> Result<()> {
        let changed = {
            let mut m = self.meta.warm.write().unwrap_or_else(|p| p.into_inner());
            if m.get(a) == Some(&next) {
                false
            } else {
                m.insert(a.into(), next);
                true
            }
        };
        if changed {
            self.changed(vec![a.into()], vec![], true, false, false, false)?;
        }
        Ok(())
    }
    pub(super) fn warm(&mut self, a: &str) -> Result<()> {
        // Another server's to fetch ahead, or nobody's while this one is alone.
        if self.peers.is_some() && (!self.fetches(a) || self.mesh_rests()) {
            return Ok(());
        }
        let imap = !self.google_clients.contains_key(a) && self.google_config(a)?.is_none();
        let path = if self.down.contains(a) {
            NetworkPath::Offline
        } else {
            self.path
        };
        if path != NetworkPath::Unmetered {
            let mut s = self
                .meta
                .warm
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .get(a)
                .cloned()
                .unwrap_or_default();
            s.path = path;
            s.active = false;
            return self.warm_state(a, s);
        }
        if matches!(
            self.accounts.get(a).map(|w| &w.state),
            Some(SyncState::SignInNeeded)
        ) {
            return Ok(());
        }
        if imap {
            self.warm_imap(a, path)?;
            // Previews first; then the newest conversations' whole text, as for Gmail, so they
            // open at once and read offline.
            if self.snippets.contains_key(a) || self.accounts.get(a).is_some_and(|w| w.request.is_some()) {
                return Ok(());
            }
        }
        let threads = self.store.warm_threads(
            a,
            self.scopes.get(a).map(String::as_str).unwrap_or("@inboxes"),
        )?;

        if self
            .hydrating
            .iter()
            .any(|((k, _), j)| k.account == a && j.spec && !threads.contains(&k.id))
        {
            self.cancel_spec(a);
        }
        let evicted = self.store.trim_google_warm(a, &threads)?;
        if !evicted.is_empty() {
            self.changed(
                vec![a.into()],
                evicted.into_iter().map(|t| Key::new(a, t)).collect(),
                true,
                true,
                true,
                false,
            )?;
        }
        let (messages, bytes) = self.store.warm_usage(a)?;
        let cap = WARM_BYTES.saturating_sub(bytes).min(WARM_MESSAGE);
        let too_big = self.store.size_deferred(a, cap)?;
        let mut status = PrefetchStatus {
            path,
            targets: threads.len(),
            messages,
            bytes,
            ..Default::default()
        };
        status.active = self
            .hydrating
            .iter()
            .any(|((k, _), j)| k.account == a && j.spec);
        let mut next = None;
        let mut retained = BTreeSet::new();
        for t in threads {
            let missing = self.store.missing_google_bodies(a, &t, WARM_COUNT + 1)?;
            if missing.is_empty() {
                status.ready += 1;
                continue;
            }
            let k = Key::new(a, t);
            for m in missing {
                if too_big.contains(&m) {
                    status.capped = true;
                    continue;
                }
                if self.skips.get(a).is_some_and(|v| v.contains(&m)) {
                    retained.insert(m);
                    status.capped = true;
                    continue;
                }
                if next.is_none()
                    && self.opened.as_ref() != Some(&k)
                    && !self.hydrating.contains_key(&(k.clone(), m.clone()))
                {
                    next = Some((k.clone(), m));
                }
            }
        }
        if retained.is_empty() {
            self.skips.remove(a);
        } else {
            self.skips.insert(a.into(), retained);
        }
        if messages >= WARM_COUNT
            || bytes >= WARM_BYTES
            || self.skips.get(a).map_or(0, |v| v.len()) + too_big.len() >= WARM_COUNT
        {
            status.capped = status.ready < status.targets;
        } else if !status.active
            && let Some((k, m)) = next
        {
            self.queue_body(0, k, m, true, cap)?;
            status.active = true;
        }
        self.warm_state(a, status)
    }
    #[allow(clippy::type_complexity, reason = "one result, read once by its caller")]
    fn snippet_plan(
        &self,
        a: &str,
        path: NetworkPath,
    ) -> Result<(PrefetchStatus, Vec<(Key, String, String)>)> {
        let scope = self.scopes.get(a).map(String::as_str).unwrap_or("@inboxes");
        let targets = self.store.snippet_targets(a, scope)?;
        let (messages, bytes) = self.store.snippet_usage(a)?;
        let mut st = PrefetchStatus {
            path,
            targets: targets.len(),
            messages,
            bytes,
            ..Default::default()
        };
        let mut todo = vec![];
        for (thread, msg, part, ready) in targets {
            if ready || part.is_none() {
                st.ready += 1;
            } else if self.skips.get(a).is_some_and(|v| v.contains(&msg)) {
                st.capped = true;
            } else if let Some(part) = part {
                todo.push((Key::new(a, thread), msg, part));
            }
        }
        Ok((st, todo))
    }
    fn warm_imap(&mut self, a: &str, path: NetworkPath) -> Result<()> {
        let (mut st, todo) = self.snippet_plan(a, path)?;
        if self
            .snippets
            .get(a)
            .is_some_and(|(_, m, _)| !todo.iter().any(|(_, msg, _)| m == msg))
        {
            self.cancel_snippet(a);
        }
        if !self.snippets.contains_key(a)
            && !self.hydrating.keys().any(|(k, _)| k.account == a)
            && self.accounts.get(a).is_some_and(|w| w.request.is_none())
            && let Some((key, msg, part)) = todo.into_iter().next()
        {
            let c = self.config(a)?;
            let dir = self.dir.clone();
            let fixture = self.fixture;
            self.epoch += 1;
            let serial = self.epoch;
            let a1 = a.to_owned();
            let m = msg.clone();
            let job = self.jobs.spawn(async move {
                let result = Lane::new(Priority::Prefetch)
                    .run(async {
                        let imap = connect(c, dir, fixture, vec![], true).await?;
                        Ok(imap.snippet(&m, &part).await?)
                    })
                    .await;
                Done::Snippet {
                    a: a1,
                    serial,
                    key,
                    msg: m,
                    result,
                }
            });
            self.snippets.insert(a.into(), (serial, msg, job));
        }
        st.active = self.snippets.contains_key(a);
        self.warm_state(a, st)
    }
    pub(super) fn finish_snippet(
        &mut self,
        a: String,
        serial: u64,
        key: Key,
        msg: String,
        result: Result<String>,
    ) {
        if !self.snippets.get(&a).is_some_and(|(n, _, _)| *n == serial) {
            return;
        }
        self.snippets.remove(&a);
        match result.and_then(|t| Ok(self.store.save_snippet(&a, &msg, &t)?)) {
            Ok(()) => {
                crate::log::ok_or_note("change not announced", self.changed(vec![a.clone()], vec![key], false, true, true, false));
            }
            Err(f) if f.unavailable() || f == Fault::AuthRequired => {
                self.pause_warm(&a);
                return;
            }
            Err(_) => {
                let skips = self.skips.entry(a.clone()).or_default();
                skips.insert(msg);
                if skips.len() > 20
                    && let Ok(targets) = self.store.snippet_targets(
                        &a,
                        self.scopes
                            .get(&a)
                            .map(String::as_str)
                            .unwrap_or("@inboxes"),
                    ) {
                        skips.retain(|m| targets.iter().any(|(_, id, _, _)| m == id));
                    }
            }
        }
        crate::log::ok_or_note("warm failed", self.warm(&a));
    }
    /// A look for new mail under way stops, its askers told to ask again: a write is about to
    /// change what it would read.
    pub(super) fn drop_head(&mut self, a: &str) {
        if let Some(h) = self.heads.remove(a) {
            h.abort.abort();
            for id in h.wait {
                self.reply(id, Err(Fault::Stale));
            }
        }
    }
    /// The front of an account's first pass is still to be walked, or the history since to be
    /// followed to its end.
    pub(super) fn fronting(&self, a: &str) -> Result<bool> {
        let main = self.store.progress(a, STREAM)?;
        let front = self.store.progress(a, source_gmail::FRONT_STREAM)?;
        Ok(source_gmail::front_start(&main, &front).is_some()
            && (self.accounts.get(a).is_some_and(|w| w.front_due) || !source_gmail::front_settled(&main, &front, &self.store.progress(a, LIVE_STREAM)?)))
    }
    pub(super) fn check_head(&mut self, a: &str, id: Option<u64>) -> Result<()> {
        if self.path == NetworkPath::Offline {
            return Err(Fault::Offline);
        }
        if self.peers.is_some() && !self.fetches(a) {
            return self.follow(a, id);
        }
        if self.accounts.get(a).is_some_and(|w| w.writing) {
            return Err(Fault::Full);
        }
        if let Some(h) = self.heads.get_mut(a) {
            if let Some(id) = id {
                h.wait.push(id);
                if let Some(c) = self.google_clients.get(a) {
                    c.api.promote(&h.lane);
                }
            }
            return Ok(());
        }
        if self.google_config(a)?.is_none() {
            return self.start_sync(a, id, None);
        }
        self.store
            .mark_check(a, jiff::Timestamp::now().as_millisecond())?;
        let google::Remote::Google(c, api) = self.remote(a)? else {
            return Err(Fault::Invalid);
        };
        let main = self.store.progress(a, STREAM)?;
        let live = self.store.progress(a, LIVE_STREAM)?;
        let floor = history_floor(&main);
        let p = if history_floor(&live)
            .and_then(|v| v.parse::<u64>().ok())
            .zip(floor.as_ref().and_then(|v| v.parse::<u64>().ok()))
            .is_some_and(|(l, m)| l >= m)
        {
            live
        } else {
            s::Progress {
                checkpoint: floor,
                continuation: None,
            }
        };
        let lane = Lane::new(if id.is_some() {
            Priority::Interactive
        } else {
            Priority::Fresh
        });
        let run = lane.clone();
        let epoch = self.accounts[a].epoch;
        // Downloading a backlog: look at the newest inbox mail only (history is oldest first). A
        // first pass whose front was walked has none: its new mail comes by the history.
        let pass = source_gmail::inventory_pending(&main);
        let behind = self.accounts[a].job.is_some() && main.continuation.is_some() && (!pass || self.fronting(a)?);
        let dir = self.dir.clone();
        let a1 = a.to_string();
        let handle = self.jobs.spawn(async move {
            let result = run
                .run(async {
                    let load = |ids: Vec<String>| -> s::Call<'static, Vec<s::ReplicaEntry>> {
                        let a = a1.clone();
                        let dir = dir.clone();
                        Box::pin(async move {
                            tokio::task::spawn_blocking(move || {
                                Store::open(&dir, false)?.google_subset(&a, &ids)
                            })
                            .await
                            .map_err(|_| s::SourceError::Offline)?
                            .map_err(|_| s::SourceError::Protocol)
                        })
                    };
                    Ok(Gmail::new(api, c.id, Some(c.email), vec![])
                        .check_visible(p, &load, behind, pass)
                        .await?)
                })
                .await;
            Done::Head {
                a: a1,
                epoch,
                result,
            }
        });
        self.heads.insert(
            a.into(),
            HeadWatch {
                behind,
                wait: id.into_iter().collect(),
                lane,
                abort: handle,
            },
        );
        Ok(())
    }
    /// A request for this account just succeeded: if it is waiting out a failure with a send
    /// waiting, its next round (which sends first) is now.
    pub(super) fn reachable(&mut self, a: &str) {
        let waiting_send = self.store.next_hold(a, !self.awaits_check(a)).ok().flatten().is_some();
        if let Some(w) = self.accounts.get_mut(a)
            && waiting_send
            && w.job.is_none()
            && matches!(w.state, SyncState::Retry { .. })
        {
            w.due = Instant::now();
        }
    }
    /// A look for new mail ended. Two minutes or more since the one before (a sleep) during a
    /// first pass: more may have come than a look takes, so its front is walked again.
    fn looked(&mut self, a: &str) -> Result<()> {
        let now = submission::now();
        let Some(w) = self.accounts.get_mut(a) else { return Ok(()) };
        let last = std::mem::replace(&mut w.head_ms, now);
        if last == 0 || now - last < 120_000 || !source_gmail::inventory_pending(&self.store.progress(a, STREAM)?) {
            return Ok(());
        }
        // Nor is a sleep its pace.
        super::read::forget_pace(&self.meta, a);
        let Some(w) = self.accounts.get_mut(a) else { return Ok(()) };
        w.front_due = true;
        if !w.writing
            && let Some(h) = w.job.take()
        {
            h.abort();
            w.run = 0;
            let (req, limit) = (w.request.take(), w.limit);
            if let Err(f) = self.start_sync(a, req, limit) {
                self.sync_end(a, Err(f));
            }
        }
        Ok(())
    }
    pub(super) async fn finish_head(&mut self, a: String, epoch: u64, result: Result<s::ChangePage>) {
        if !self.accounts.get(&a).is_some_and(|w| w.epoch == epoch) {
            return;
        }
        let Some(head) = self.heads.remove(&a) else {
            return;
        };
        let result = async {
            let mut page = result?;
            let mut delta = Delta {
                visible_check: true,
                pages: 1,
                complete: matches!(page.end, s::PageEnd::Complete(_)),
                ..Default::default()
            };
            // New mail is read by OpenCode when the person connected it; the page waits for the
            // answer before the list (its text is what the app's own read-ahead caches).
            let hold_after = self.open.since().unwrap_or(i64::MAX);
            let mut fresh = false;
            // A scan may have just committed one of the IDs while the history GET was in flight.
            for ch in &mut page.changes {
                match ch {
                    s::Change::Entry(e) => {
                        fresh |= e.date_ms >= hold_after;
                        if self.store.conversation_for(&a, &e.key)?.is_some() {
                            *ch = s::Change::Placements {
                                entry: e.key.clone(),
                                collections: e.collections.clone(),
                                unread: e.unread,
                                starred: e.starred,
                            };
                        } else {
                            delta.added += 1;
                        }
                    }
                    s::Change::RemoveEntry(e) => {
                        delta.removed += usize::from(self.store.conversation_for(&a, e)?.is_some())
                    }
                    s::Change::Placements { .. } => delta.labels += 1,
                    _ => (),
                }
            }
            let main = self.store.progress(&a, STREAM)?;
            if self.accounts[&a].job.is_none()
                && main.continuation.is_none()
                && let s::PageEnd::Complete(ref h) = page.end
                && main
                    .checkpoint
                    .as_deref()
                    .and_then(|v| v.parse::<u64>().ok())
                    .zip(h.parse::<u64>().ok())
                    .is_some_and(|(current, seen)| current > seen)
            {
                return Ok(Delta {
                    visible_check: true,
                    complete: true,
                    ..Default::default()
                });
            }
            // Label history may say only what is already so here: then nothing changed.
            let other = page.changes.iter().any(|c| !matches!(c, s::Change::Labels { .. }));
            let stream = if self.accounts[&a].job.is_none()
                && main.continuation.is_none()
                && main.checkpoint.is_some()
            {
                STREAM
            } else {
                LIVE_STREAM
            };
            let old = self.store.progress(&a, stream)?;
            // It followed no history: the sync job may have, meanwhile.
            if head.behind {
                match (&old.continuation, &old.checkpoint) {
                    (Some(c), _) => page.end = s::PageEnd::More(c.clone()),
                    (None, Some(h)) => page.end = s::PageEnd::Complete(h.clone()),
                    (None, None) => {}
                }
            }
            let mut changed = other;
            if !page.changes.is_empty()
                || !matches!(&page.end,s::PageEnd::Complete(h) if old.checkpoint.as_ref()==Some(h)&&old.continuation.is_none())
            {
                let (_, moved) = self.store.ingest_page(&a, stream, page)?;
                delta.labels += moved.len();
                changed |= !moved.is_empty();
            }
            if changed {
                // The list waits at most 400 ms for a verdict on the new mail; one that comes
                // later is kept, and never moves a row on screen.
                // Only where this Mac fetches the account (P4's roles), as in the sync page.
                // New mail meets the person's rules first, OpenCode or not.
                self.autopilot_turn();
                if fresh && self.fetches(&a) {
                    self.down.remove(&a);
                    self.warm(&a)?;
                    // The wait is for text that is on its way (the read-ahead just asked for it):
                    // with none under way no answer can come, so the list is not held for it.
                    self.open_turn(self.reading_ahead(&a).then_some(super::opencode::ON_ARRIVAL), true).await;
                }
                if self.fetches(&a) {
                    self.screen_turn();
                }
                self.changed(vec![a.clone()], vec![], true, true, true, true)?;
                // Discard only uncommitted observations made against the previous base. Epochs
                // reject late pages. Resume with exactly the durable suffix and saved page bound.
                // (Not while a first pass's front is walked: it reads the same newest mail.)
                let fronting = self.fronting(&a)?;
                let w = self.accounts.get_mut(&a).ok_or(Fault::Stale)?;
                if let Some(h) = w.job.take_if(|_| !fronting) {
                    h.abort();
                    w.run = 0;
                    let req = w.request.take();
                    let limit = w.limit;
                    let prior = w.delta.clone();
                    if let Err(f) =
                        self.start_sync(&a, req, limit.map(|n| n.saturating_sub(prior.pages)))
                    {
                        if let Some(w) = self.accounts.get_mut(&a) {
                            w.request = req;
                        }
                        self.sync_end(&a, Err(f));
                        return Err(f);
                    }
                    let w = self.accounts.get_mut(&a).ok_or(Fault::Stale)?;
                    w.delta = prior;
                    w.limit = limit;
                }
                self.down.remove(&a);
                if let Some(k) = self.opened.clone().filter(|k| k.account == a) {
                    self.advance_open(&k)?;
                }
                self.warm(&a)?;
            }
            self.notice(Notice::Account {
                account: a.clone(),
                state: self.accounts[&a].state.clone(),
                delta: delta.clone(),
            });
            Ok(delta)
        }
        .await;
        // The server answered: a send waiting on this account goes now, not at the backoff's
        // next try.
        if result.is_ok() {
            self.reachable(&a);
            if self.peers.is_some() {
                self.provider_answered(&a);
            }
            crate::log::ok_or_note("looked after a pause", self.looked(&a));
        }
        // The history followed to its end (not only the newest looked at): the provider is read.
        if self.peers.is_some() && !head.behind && result.as_ref().is_ok_and(|d| d.complete) {
            self.read_to_its_end(&a);
        }
        let result = result.and_then(|d| {
            self.store
                .record_sync_time(&a, jiff::Timestamp::now().as_millisecond())?;
            Ok(d)
        });
        if let Err(f) = result {
            if f.unavailable() || f == Fault::AuthRequired {
                self.pause_warm(&a);
            }
            crate::log::ok_or_note("grant_error failed", self.grant_error(&a, f));
        }
        for id in head.wait {
            self.reply(id, result.clone().map(Answer::Synced));
        }
    }
}
