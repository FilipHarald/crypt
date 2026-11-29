//! The other servers, as the engine asks them (inbox_engine::mesh::Peers).
//!
//! One HTTP client for each, which speaks to its key and no other and keeps its connections warm. A
//! task for each compares lists and tells claims, as soon as either changes and every few seconds
//! besides. Everything runs on the service's runtime, whoever asks.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use inbox_engine::mesh::{Claim, HandedJob, Page, PeerCall, PeerError, PeerSeen, Peers, RelayAck, RelayedSend, Role, ServerKind};
use inbox_mesh::{Kind, PublicKey};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use super::{Core, now_ms, routes, tls};

/// A claim and the list's digest are exchanged this often, however quiet.
const EVERY: Duration = Duration::from_secs(15);
/// How long a claim of letting go stands while this computer is awake.
const RELEASED: Duration = Duration::from_secs(60);
/// A server not heard for this long isn't reached.
const REACHED: Duration = Duration::from_secs(45);
/// The wait before trying again one that wasn't reached, doubled up to the second.
const AGAIN: Duration = Duration::from_secs(1);
const AGAIN_MAX: Duration = Duration::from_secs(15);
const CONNECT: Duration = Duration::from_secs(3);
/// How long an answer may take, past what it was asked to wait.
const ANSWER: Duration = Duration::from_secs(30);
const QUICK: Duration = Duration::from_secs(8);
/// A long poll waits at most this.
pub const WAIT: Duration = Duration::from_secs(25);
/// The largest answers read: a page as it travels and opened out, a body, anything else.
const PAGE_PACKED: usize = 32 * 1024 * 1024;
const PAGE_OPEN: usize = 128 * 1024 * 1024;
const BODY: usize = 64 * 1024 * 1024;
const SMALL: usize = 256 * 1024;
pub const LIST: usize = 1024 * 1024;

/// POST /mesh/v1/claim, both ways.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Told {
    pub claims: Vec<Claim>,
    /// Of the list's bytes (base64url SHA-256).
    pub list: String,
}

/// How one of them is.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub reachable: bool,
    pub heard_ms: Option<i64>,
}

#[derive(Default)]
struct Heard {
    at_ms: i64,
    at: Option<Instant>,
    /// The last thing asked of it failed.
    failing: bool,
    claims: Vec<Claim>,
    /// The address that answered last.
    good: Option<SocketAddr>,
}

pub struct Peer {
    id: String,
    key: PublicKey,
    /// This server's own, as its client shows it.
    shows: PublicKey,
    kind: Kind,
    client: reqwest::Client,
    heard: Mutex<Heard>,
    nudge: Notify,
}

impl Peer {
    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn mark(&self) {
        let mut heard = self.heard();
        heard.at_ms = now_ms();
        heard.at = Some(Instant::now());
        heard.failing = false;
    }
    fn reachable(&self) -> bool {
        let heard = self.heard();
        !heard.failing && heard.at.is_some_and(|at| at.elapsed() < REACHED)
    }
}

/// The other members, and this server's own claims.
#[derive(Default)]
pub struct Table {
    peers: Mutex<BTreeMap<String, (Arc<Peer>, Task)>>,
    own: Mutex<BTreeMap<String, Claim>>,
    /// What this server let go of, and when: said over the engine's own words until it decides again
    /// (it woke, or a minute it was awake went by).
    released: Mutex<BTreeMap<String, (Claim, Instant)>>,
    /// How far each has asked past in each account's feed: it has applied all before that.
    asked: Mutex<BTreeMap<(String, String), u64>>,
    asking: Notify,
}

/// A peer's task, which ends with it.
struct Task(tokio::task::AbortHandle);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Table {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, (Arc<Peer>, Task)>> {
        self.peers.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn get(&self, id: &str) -> Option<Arc<Peer>> {
        self.lock().get(id).map(|(peer, _)| peer.clone())
    }

    /// A peer for each other member and none else. Nothing before the service serves.
    pub fn reconcile(&self, core: &Arc<Core>) {
        if core.served().is_none() {
            return;
        }
        let members = core.with(|own| if own.removed { vec![] } else { own.others().map(|s| (s.id.0.clone(), s.key, s.kind)).collect() }).unwrap_or_default();
        let Some(own) = core.with(|own| (own.identity.public(), own.tls.clone())) else { return };
        let mut peers = self.lock();
        peers.retain(|id, (peer, _)| peer.shows == own.0 && members.iter().any(|(m, key, _)| m == id && *key == peer.key));
        self.asked.lock().unwrap_or_else(|p| p.into_inner()).retain(|(id, _), _| members.iter().any(|(m, _, _)| m == id));
        for (id, key, kind) in members {
            if peers.contains_key(&id) {
                continue;
            }
            let Some(client) = client(&own.1, key) else { continue };
            let peer = Arc::new(Peer { id: id.clone(), key, shows: own.0, kind, client, heard: Mutex::default(), nudge: Notify::new() });
            let task = core.runtime.spawn(keep_in_touch(core.clone(), peer.clone()));
            peers.insert(id, (peer, Task(task.abort_handle())));
        }
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    pub fn nudge_all(&self) {
        for (peer, _) in self.lock().values() {
            peer.nudge.notify_one();
        }
    }

    /// A member asked something, so it is there.
    pub fn heard_from(&self, id: &str) {
        if let Some(peer) = self.get(id) {
            peer.mark();
        }
    }

    /// A member asks for what is past this in an account's feed (not a copy it is still being given).
    pub fn asked_past(&self, id: &str, account: &str, after: u64) {
        self.asked.lock().unwrap_or_else(|p| p.into_inner()).insert((id.to_owned(), account.to_owned()), after);
        self.asking.notify_waiters();
    }

    /// What a member says of itself for its accounts: all of it, each time.
    pub fn claims_from(&self, id: &str, claims: Vec<Claim>) {
        if let Some(peer) = self.get(id) {
            peer.mark();
            peer.heard().claims = claims;
        }
    }

    pub fn seen(&self) -> BTreeMap<String, Seen> {
        self.lock().iter().map(|(id, (peer, _))| {
            let reachable = peer.reachable();
            let heard = peer.heard();
            (id.clone(), Seen { reachable, heard_ms: heard.at.map(|_| heard.at_ms) })
        }).collect()
    }

    /// What this server says of itself: the engine's own words, and a claim of leaving over them.
    pub fn own_claims(&self, core: &Core) -> Vec<Claim> {
        let Some(me) = core.id() else { return vec![] };
        let mut all: BTreeMap<String, Claim> = core.engine().map(|e| e.claims()).unwrap_or_default().into_iter().map(|c| (c.account.clone(), c)).collect();
        // What the engine told (Peers::claim): all of it while it says nothing else, and a letting go
        // over what it says.
        let silent = all.is_empty();
        for (account, claim) in self.own.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            if silent || claim.release && all.contains_key(account) {
                all.insert(account.clone(), claim.clone());
            }
        }
        let mut released = self.released.lock().unwrap_or_else(|p| p.into_inner());
        released.retain(|_, (_, at)| at.elapsed() < RELEASED);
        for (account, (claim, _)) in released.iter() {
            if all.contains_key(account) {
                all.insert(account.clone(), claim.clone());
            }
        }
        drop(released);
        all.into_values().map(|claim| Claim { server: me.clone(), ..claim }).collect()
    }

    /// A removed member's client, for one word more.
    pub fn last_word(&self, id: &str) -> Option<LastWord> {
        self.get(id).map(LastWord)
    }

    /// These accounts are let go of: each member that is reached is told, and waited for until it has
    /// asked past the last of those it copies from here. Whoever calls bounds the wait.
    pub async fn let_go(&self, core: &Arc<Core>, claims: Vec<Claim>) {
        let released: Vec<Claim> = claims.into_iter().filter(|c| c.release && c.final_seq.is_some()).collect();
        if released.is_empty() {
            return;
        }
        {
            let mut kept = self.released.lock().unwrap_or_else(|p| p.into_inner());
            for claim in &released {
                kept.insert(claim.account.clone(), (claim.clone(), Instant::now()));
            }
        }
        let mut changed = core.changed.subscribe();
        let reached: Vec<Arc<Peer>> = self.lock().values().map(|(peer, _)| peer.clone()).filter(|p| p.reachable()).collect();
        futures_util::future::join_all(reached.iter().map(|peer| tell(core, peer))).await;
        loop {
            // Asked for before it is looked at: what comes between is seen.
            let more = self.asking.notified();
            let mut more = std::pin::pin!(more);
            more.as_mut().enable();
            let waits = {
                let asked = self.asked.lock().unwrap_or_else(|p| p.into_inner());
                let behind = |peer: &Peer, claim: &Claim| asked.get(&(peer.id.clone(), claim.account.clone())).is_some_and(|after| claim.final_seq.is_some_and(|last| *after < last));
                reached.iter().any(|peer| core.is_member(&peer.id) && released.iter().any(|claim| behind(peer, claim)))
            };
            if !waits {
                return;
            }
            // One removed meanwhile is waited for no more.
            tokio::select! {
                () = more => {}
                gone = changed.changed() => if gone.is_err() { return },
            }
        }
    }

    /// This computer woke: what it let go of before is the engine's to say again.
    pub fn woke(&self) {
        self.released.lock().unwrap_or_else(|p| p.into_inner()).clear();
        self.own.lock().unwrap_or_else(|p| p.into_inner()).retain(|_, claim| !claim.release);
    }

    /// Every account this server fetches is let go of, with its last position; each one that is
    /// reached is told, once.
    pub async fn goodbye(&self, core: &Arc<Core>) {
        {
            let mut kept = self.released.lock().unwrap_or_else(|p| p.into_inner());
            for claim in core.engine().map(|e| e.claims()).unwrap_or_default() {
                if claim.role == Role::Lead && !claim.release {
                    let final_seq = Some(claim.seq);
                    kept.insert(claim.account.clone(), (Claim { release: true, final_seq, ..claim }, Instant::now()));
                }
            }
        }
        if !self.own_claims(core).iter().any(|c| c.release) {
            return;
        }
        let peers: Vec<Arc<Peer>> = self.lock().values().map(|(peer, _)| peer.clone()).collect();
        let telling = peers.iter().filter(|p| p.reachable()).map(|peer| tell(core, peer));
        futures_util::future::join_all(telling).await;
    }
}

/// A removed server, told once by the one that removed it.
pub struct LastWord(Arc<Peer>);

impl LastWord {
    pub async fn say(self, list: Vec<u8>) {
        let good = self.0.heard().good;
        if let Some(at) = good {
            let _unheard = self.0.client.post(format!("https://{at}/mesh/v1/list")).timeout(QUICK).body(list).send().await;
        }
    }
}

/// A client that speaks to one key. Its connections stay open between requests.
fn client(own: &tls::Own, key: PublicKey) -> Option<reqwest::Client> {
    builder(tls::caller(Some(own), tls::Expect::Key(key)).ok()?).build().ok()
}

/// A client for the person's own app, that speaks to a server by its key (MeshView's, as text) and to
/// nobody else: for a device's challenge and session (/auth/key/*). It shows no key of its own.
pub fn pinned(key: &str) -> Option<reqwest::Client> {
    let config = tls::caller(None, tls::Expect::Key(routes::key_text(key)?)).ok()?;
    builder(config).timeout(ANSWER).build().ok()
}

/// What every client of the mesh's is.
pub fn builder(tls: rustls::ClientConfig) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .https_only(true)
        .http1_only()
        .no_proxy()
        .referer(false)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(100))
        .pool_max_idle_per_host(4)
}

/// An answer's body, no more than `cap` of it.
pub async fn read(mut answer: reqwest::Response, cap: usize) -> Option<Vec<u8>> {
    if answer.content_length().is_some_and(|n| n > cap as u64) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        if bytes.len() + chunk.len() > cap {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

/// What is asked of a peer.
struct Request {
    method: Method,
    path: &'static str,
    query: Vec<(&'static str, String)>,
    body: Option<(&'static str, Vec<u8>)>,
    cap: usize,
    limit: Duration,
}

impl Request {
    fn get(path: &'static str, query: Vec<(&'static str, String)>, cap: usize, limit: Duration) -> Request {
        Request { method: Method::GET, path, query, body: None, cap, limit }
    }
    fn json<T: Serialize>(path: &'static str, body: &T, cap: usize, limit: Duration) -> Result<Request, PeerError> {
        let body = serde_json::to_vec(body).map_err(|_| PeerError::Invalid)?;
        Ok(Request { method: Method::POST, path, query: vec![], body: Some(("application/json", body)), cap, limit })
    }
}

/// Asks a peer, at the address that answered last or the others it says. Every request is one that
/// may be made twice.
async fn ask(core: &Arc<Core>, peer: &Peer, request: Request) -> Result<Vec<u8>, PeerError> {
    let Some(me) = core.id() else { return Err(PeerError::Refused) };
    let mut addresses = core.with(|own| own.list.server(&peer.id).map(|s| s.facts.clone())).flatten().map(|f| core.addresses_of(&f)).unwrap_or_default();
    let good = peer.heard().good;
    addresses.sort_by_key(|a| Some(*a) != good);
    for at in addresses {
        let mut asked = peer.client.request(request.method.clone(), format!("https://{at}{}", request.path)).timeout(request.limit).header(routes::WHO, &me);
        if !request.query.is_empty() {
            asked = asked.query(&request.query);
        }
        if let Some((kind, body)) = &request.body {
            asked = asked.header(reqwest::header::CONTENT_TYPE, *kind).body(body.clone());
        }
        let answer = match asked.send().await {
            Ok(answer) => answer,
            // It wasn't there, or wasn't the one: another address may be.
            Err(e) if e.is_connect() => continue,
            Err(_) => break,
        };
        let status = answer.status();
        {
            let mut heard = peer.heard();
            heard.good = Some(at);
        }
        let Some(body) = read(answer, if status.is_success() { request.cap } else { SMALL }).await else { break };
        peer.mark();
        return if status.is_success() { Ok(body) } else { Err(refused(core, peer, status, &body)) };
    }
    peer.heard().failing = true;
    Err(PeerError::Unreachable)
}

/// What a refusal means.
fn refused(core: &Arc<Core>, peer: &Peer, status: StatusCode, body: &[u8]) -> PeerError {
    #[derive(Deserialize)]
    struct Why {
        error: String,
        #[serde(default)]
        lead: Option<String>,
        #[serde(default)]
        term: u64,
    }
    let why: Option<Why> = serde_json::from_slice(body).ok();
    let word = why.as_ref().map_or("", |w| w.error.as_str());
    match (status, word) {
        (StatusCode::CONFLICT, "not_lead") => PeerError::NotLead { lead: why.as_ref().and_then(|w| w.lead.clone()).filter(|l| l.len() <= 64), term: why.map_or(0, |w| w.term) },
        (StatusCode::CONFLICT, _) => PeerError::Behind,
        (StatusCode::FORBIDDEN, "removed") => {
            // Said by the member itself, over a connection that proved its key.
            if core.is_member(&peer.id) {
                core.told_removed();
            }
            PeerError::Refused
        }
        (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN, _) => PeerError::Refused,
        (StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE | StatusCode::NOT_FOUND, _) => PeerError::Invalid,
        _ => PeerError::Unreachable,
    }
}

/// Claims and lists, as soon as either changes and every few seconds.
async fn keep_in_touch(core: Arc<Core>, peer: Arc<Peer>) {
    let mut again = AGAIN;
    let mut was = false;
    loop {
        let result = exchange(&core, &peer).await;
        // The engine looks now at one that is reached, or no longer.
        let reached = peer.reachable();
        if reached != std::mem::replace(&mut was, reached)
            && let Some(engine) = core.engine()
        {
            engine.changed();
        }
        let wait = match result {
            Ok(()) => {
                again = AGAIN;
                EVERY
            }
            Err(_) => {
                let wait = again;
                again = (again * 2).min(AGAIN_MAX);
                wait
            }
        };
        core.look.notify_one();
        tokio::select! {
            () = peer.nudge.notified() => {}
            () = tokio::time::sleep(wait) => {}
        }
    }
}

/// Tells a peer this server's claims, and hears its own; the digest of its list.
async fn tell(core: &Arc<Core>, peer: &Arc<Peer>) -> Result<String, PeerError> {
    let told = Told { claims: core.table.own_claims(core), list: core.digest().ok_or(PeerError::Refused)? };
    let request = Request::json("/mesh/v1/claim", &told, SMALL, QUICK)?;
    let answer: Told = serde_json::from_slice(&ask(core, peer, request).await?).map_err(|_| PeerError::Invalid)?;
    if !routes::take_claims(core, &peer.id, answer.claims) {
        return Err(PeerError::Invalid);
    }
    Ok(answer.list)
}

async fn exchange(core: &Arc<Core>, peer: &Arc<Peer>) -> Result<(), PeerError> {
    let theirs = tell(core, peer).await?;
    if core.digest().is_some_and(|ours| ours == theirs) {
        core.compared();
        return Ok(());
    }
    let ours = core.list_bytes().ok_or(PeerError::Refused)?;
    let request = Request { method: Method::POST, path: "/mesh/v1/list", query: vec![], body: Some(("application/octet-stream", ours)), cap: LIST, limit: QUICK };
    let theirs = ask(core, peer, request).await?;
    core.merge(&theirs).map(|_changed| ()).map_err(|_| PeerError::Invalid)
}

/// What the engine asks is done on the service's runtime; asked no more, it ends.
fn run<'a, T: Send + 'static>(core: &Arc<Core>, id: &str, work: impl FnOnce(Arc<Core>, Arc<Peer>) -> futures_util::future::BoxFuture<'static, Result<T, PeerError>>) -> PeerCall<'a, T> {
    struct Ends(tokio::task::AbortHandle);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let Some(peer) = core.table.get(id) else { return Box::pin(std::future::ready(Err(PeerError::Refused))) };
    let task = core.runtime.spawn(work(core.clone(), peer));
    Box::pin(async move {
        let _ends = Ends(task.abort_handle());
        task.await.unwrap_or(Err(PeerError::Unreachable))
    })
}

/// The engine's side of Core: the trait is for what an Arc of it can do.
pub struct Handle(pub Arc<Core>);

impl Peers for Handle {
    fn me(&self) -> String {
        // (An engine that has peers while there is no mesh asks none of them: its roster is empty.)
        self.0.id().unwrap_or_default()
    }

    fn roster(&self) -> Vec<PeerSeen> {
        let peers: Vec<Arc<Peer>> = self.0.table.lock().values().map(|(peer, _)| peer.clone()).collect();
        let seen = peers.iter().map(|peer| {
            let reachable = peer.reachable();
            let heard = peer.heard();
            let kind = match peer.kind {
                Kind::Desktop => ServerKind::Desktop,
                Kind::Portable => ServerKind::Portable,
            };
            PeerSeen { server: peer.id.clone(), kind, reachable, heard_ms: heard.at_ms, heard_ago: heard.at.map(|at| at.elapsed()), claims: heard.claims.clone() }
        });
        let mut seen: Vec<PeerSeen> = seen.collect();
        // This server too, while it is one of them, as it is now: its kind is what places it among the
        // others. Its claims are the engine's own, and not said again here.
        let me = self.0.with(|own| (!own.removed).then(|| (own.me().0, own.list.server(&own.me().0).map(|s| s.kind)))).flatten();
        if let Some((id, Some(kind))) = me {
            let kind = match kind {
                Kind::Desktop => ServerKind::Desktop,
                Kind::Portable => ServerKind::Portable,
            };
            seen.push(PeerSeen { server: id, kind, reachable: true, heard_ms: now_ms(), heard_ago: Some(Duration::ZERO), claims: vec![] });
        }
        seen
    }

    fn changes<'a>(&'a self, peer: &'a str, a: &'a str, after: u64, seed: Option<String>, wait: Duration) -> PeerCall<'a, Page> {
        // The cursor is the other server's own, as it last said it.
        if seed.as_deref().is_some_and(|seed| !routes::seed_fits(seed)) {
            return Box::pin(std::future::ready(Err(PeerError::Invalid)));
        }
        let (a, wait) = (a.to_owned(), wait.min(WAIT));
        run(&self.0, peer, move |core, peer| {
            Box::pin(async move {
                let mut query = vec![("account", a), ("after", after.to_string()), ("wait", wait.as_secs().to_string())];
                query.extend(seed.clone().map(|seed| ("seed", seed)));
                let bytes = ask(&core, &peer, Request::get("/mesh/v1/changes", query, PAGE_PACKED, wait + ANSWER)).await?;
                let opened = tokio::task::spawn_blocking(move || Page::unpack(&bytes, PAGE_OPEN)).await;
                let page = opened.ok().and_then(Result::ok).ok_or(PeerError::Invalid)?;
                // The answer to this question and no other, with a cursor that can be asked with.
                let fits = page.after == after && page.resume == seed && page.seed.as_deref().is_none_or(routes::seed_fits);
                let counts = [page.term, page.to, page.head].iter().all(|n| *n <= routes::COUNT);
                if fits && counts { Ok(page) } else { Err(PeerError::Invalid) }
            })
        })
    }

    fn body<'a>(&'a self, peer: &'a str, a: &'a str, entry: &'a str, part: &'a str, opened: bool) -> PeerCall<'a, Vec<u8>> {
        let query = vec![("account", a.to_owned()), ("entry", entry.to_owned()), ("part", part.to_owned()), ("opened", u8::from(opened).to_string())];
        run(&self.0, peer, move |core, peer| Box::pin(async move { ask(&core, &peer, Request::get("/mesh/v1/body", query, BODY, ANSWER * 3)).await }))
    }

    fn hand<'a>(&'a self, peer: &'a str, a: &'a str, jobs: Vec<HandedJob>) -> PeerCall<'a, Vec<i64>> {
        let request = Request::json("/mesh/v1/jobs", &routes::Jobs { account: a.to_owned(), jobs }, SMALL, ANSWER);
        run(&self.0, peer, move |core, peer| {
            Box::pin(async move {
                let answer = ask(&core, &peer, request?).await?;
                serde_json::from_slice::<routes::Accepted>(&answer).map(|a| a.accepted).map_err(|_| PeerError::Invalid)
            })
        })
    }

    fn relay<'a>(&'a self, peer: &'a str, send: RelayedSend) -> PeerCall<'a, RelayAck> {
        run(&self.0, peer, move |core, peer| {
            Box::pin(async move {
                let request = tokio::task::spawn_blocking(move || Request::json("/mesh/v1/send", &send, SMALL, ANSWER * 4)).await.unwrap_or(Err(PeerError::Invalid))?;
                serde_json::from_slice(&ask(&core, &peer, request).await?).map_err(|_| PeerError::Invalid)
            })
        })
    }

    fn claim(&self, claim: Claim) {
        let news = {
            let mut own = self.0.table.own.lock().unwrap_or_else(|p| p.into_inner());
            let before = own.insert(claim.account.clone(), claim.clone());
            // A position alone waits for the next round: a copy hears it with the page.
            before.is_none_or(|b| Claim { seq: claim.seq, ..b } != claim)
        };
        if news {
            self.0.table.nudge_all();
        }
    }

    fn preferred(&self, a: &str) -> Option<String> {
        self.0.with(|own| own.list.preferred(a).map(str::to_owned)).flatten()
    }
}
