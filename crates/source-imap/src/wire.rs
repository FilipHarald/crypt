use crate::{Config, Error, Result};
use imap_codec::{CommandCodec, decode::Decoder};
use imap_next::{
    client::{Client, Event, Options},
    imap_types::{
        IntoStatic,
        command::{Command, CommandBody},
        response::{Code, Data, GreetingKind, Status, StatusKind},
    },
    stream::Stream,
};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use rustls_platform_verifier::BuilderVerifierExt;
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpStream, time::timeout};
use tokio_rustls::TlsConnector;

pub(crate) struct Reply {
    pub data: Vec<Data<'static>>,
    pub codes: Vec<Code<'static>>,
    /// Untagged responses no parser could read, even after repair; skipped, not fatal.
    pub skipped: usize,
}
pub(crate) struct Wire {
    stream: Stream,
    client: Client,
    reply_items: usize,
}
fn options(discard: bool, preview: bool) -> Options {
    let mut o = Options::default();
    o.max_response_size = if preview { 16 * 1024 } else { 9 * 1024 * 1024 };
    o.discard_greeting = discard;
    o
}
fn transport(e: imap_next::stream::Error<imap_next::client::Error>) -> Error {
    match e {
        imap_next::stream::Error::Io(_) | imap_next::stream::Error::Closed => Error::Offline,
        imap_next::stream::Error::Tls(_) => Error::Tls,
        // One response larger than the reader's limit (a 50 MB text body).
        imap_next::stream::Error::State(imap_next::client::Error::ResponseTooLong { .. }) => Error::Limit,
        _ => Error::Protocol,
    }
}
// GreenMail 2.1 emits BODY[section]<0>{n} without the required separator. Repair
// only that framing byte in a bounded partial FETCH header, then use the ordinary
// codec for the entire response (including the literal length). Never touch body bytes.
fn partial_literal(raw: &[u8], max: usize) -> Option<Data<'static>> {
    if !raw.starts_with(b"* ") || raw.len() > max {
        return None;
    }
    let end = raw.windows(2).position(|v| v == b"\r\n")?;
    // "]<origin>{" with any origin: insert the space before the literal.
    let line = &raw[..end];
    let open = line.windows(2).position(|v| v == b"]<")? + 2;
    let digits = line[open..].iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || line.get(open + digits..open + digits + 2) != Some(b">{") {
        return None;
    }
    let pos = open + digits + 1;
    let mut fixed = raw.to_vec();
    fixed.insert(pos, b' ');
    let (tail, imap_next::imap_types::response::Response::Data(d @ Data::Fetch { .. })) =
        imap_codec::ResponseCodec::new().decode(&fixed).ok()?
    else {
        return None;
    };
    tail.is_empty().then(|| d.into_static())
}
/// Servers put raw 8-bit bytes (UTF-8 or Latin-1 file names, subjects) and stray control
/// bytes inside quoted strings, which IMAP4rev1 forbids and the codec refuses. Rewrite only
/// those quoted strings as literals of the same bytes; literals already present are copied
/// untouched. None when nothing needed rewriting or the framing is unclear.
fn requote(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() > 16 * 1024 * 1024 {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() + 64);
    let mut i = 0;
    let mut changed = false;
    while i < raw.len() {
        match raw[i] {
            b'{' => {
                let close = raw[i..].iter().take(24).position(|&c| c == b'}');
                if let Some(close) = close {
                    let num = &raw[i + 1..i + close];
                    let num = num.strip_suffix(b"+").unwrap_or(num);
                    if let Some(n) = std::str::from_utf8(num).ok().and_then(|v| v.parse::<usize>().ok())
                        && raw.get(i + close + 1..i + close + 3) == Some(b"\r\n")
                    {
                        let end = (i + close + 3).checked_add(n)?;
                        out.extend_from_slice(raw.get(i..end)?);
                        i = end;
                        continue;
                    }
                }
                out.push(b'{');
                i += 1;
            }
            b'"' => {
                let mut j = i + 1;
                let mut content = vec![];
                let mut odd = false;
                loop {
                    match *raw.get(j)? {
                        b'\\' => {
                            content.push(*raw.get(j + 1)?);
                            j += 2;
                        }
                        b'"' => break,
                        b'\r' | b'\n' => return None,
                        c => {
                            odd |= !(0x20..0x80).contains(&c) || c == 0x7f;
                            content.push(c);
                            j += 1;
                        }
                    }
                }
                if odd {
                    out.extend_from_slice(format!("{{{}}}\r\n", content.len()).as_bytes());
                    out.extend_from_slice(&content);
                    changed = true;
                } else {
                    out.extend_from_slice(&raw[i..=j]);
                }
                i = j + 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    changed.then_some(out)
}
fn repaired(raw: &[u8]) -> Option<Data<'static>> {
    let fixed = requote(raw)?;
    match imap_codec::ResponseCodec::new().decode(&fixed).ok()? {
        (b"", imap_next::imap_types::response::Response::Data(d)) => Some(d.into_static()),
        _ => None,
    }
}
impl Wire {
    async fn welcome(&mut self) -> Result<()> {
        match self
            .stream
            .next(&mut self.client)
            .await
            .map_err(transport)?
        {
            Event::GreetingReceived { greeting } if greeting.kind == GreetingKind::Ok => Ok(()),
            _ => Err(Error::Protocol),
        }
    }
    pub async fn connect(c: &Config, password: &str, preview: bool) -> Result<(Self, Vec<String>)> {
        let connected = std::sync::atomic::AtomicBool::new(false);
        match timeout(Duration::from_secs(15), Self::open(c, password, preview, &connected)).await {
            Ok(r) => r,
            // The server took the connection, then said nothing (no greeting, TLS or reply):
            // not "offline", and worth saying apart.
            Err(_) if connected.load(std::sync::atomic::Ordering::Relaxed) => {
                Err(Error::Provider(inbox_source::ProviderFailure::local(inbox_source::FailureKind::Unavailable, "noAnswer")))
            }
            Err(_) => Err(Error::Offline),
        }
    }
    async fn open(c: &Config, password: &str, preview: bool, connected: &std::sync::atomic::AtomicBool) -> Result<(Self, Vec<String>)> {
        let address = if c.host.eq_ignore_ascii_case("localhost") {
            "127.0.0.1"
        } else {
            &c.host
        };
        let mut tcp = if c.at.is_empty() {
            TcpStream::connect((address, c.port)).await
        } else {
            TcpStream::connect(c.at.as_slice()).await
        }
        .map_err(|_| Error::Offline)?;
        connected.store(true, std::sync::atomic::Ordering::Relaxed);
        let upgrade = matches!(c.tls, crate::Tls::Starttls);
        if upgrade {
            let mut clear = Wire {
                stream: Stream::insecure(tcp),
                reply_items: if preview { 128 } else { 100_000 },
                client: Client::new(options(false, preview)),
            };
            clear.welcome().await?;
            if !clear.capabilities().await?.iter().any(|x| x == "STARTTLS") {
                return Err(Error::Tls);
            }
            clear.command(CommandBody::StartTLS).await?;
            tcp = clear.stream.into(); // Never reuse a pre-TLS greeting, capability or parser buffer.
        }
        let builder =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|_| Error::Tls)?;
        let cfg = if let Some(ca) = &c.test_ca {
            if !c.fixture || !crate::loopback(&c.host) {
                return Err(Error::Tls);
            }
            let mut roots = RootCertStore::empty();
            roots
                .add(CertificateDer::from_pem_file(ca).map_err(|_| Error::Tls)?)
                .map_err(|_| Error::Tls)?;
            builder.with_root_certificates(roots).with_no_client_auth()
        } else {
            builder
                .with_platform_verifier()
                .map_err(|_| Error::Tls)?
                .with_no_client_auth()
        };
        let name = ServerName::try_from(c.host.clone()).map_err(|_| Error::Tls)?;
        // Round 13: a server that closes or drops the connection during the handshake can't be
        // reached (it said nothing about its certificate); only a refused certificate is Tls.
        let mut secure = TlsConnector::from(Arc::new(cfg))
            .connect(name, tcp)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::TimedOut => Error::Offline,
                _ => Error::Tls,
            })?;
        // imap-next hands a command's whole literal to rustls at once (write_all); rustls's
        // default 64 KiB buffer limit then refuses the rest and every APPEND over 64 KiB (a Sent
        // copy with a file) failed at once. imap-next drains the buffer itself.
        secure.get_mut().1.set_buffer_limit(None);
        let mut w = Wire {
            stream: Stream::tls(secure.into()),
            reply_items: if preview { 128 } else { 100_000 },
            client: Client::new(options(upgrade, preview)),
        };
        if !upgrade {
            w.welcome().await?;
        }
        // Round 12: an OAuth account (Microsoft) signs in with its access token, SASL XOAUTH2.
        if c.xoauth2 {
            w.xoauth2(&c.user, password).await?;
            let caps = w.capabilities().await?;
            return Ok((w, caps));
        }
        if w.capabilities().await?.iter().any(|x| x == "LOGINDISABLED") {
            return Err(Error::Authorization);
        }
        let login = CommandBody::login(c.user.clone(), password.to_owned())
            .map_err(|_| Error::Authorization)?;
        w.command(login).await.map_err(|e| {
            if matches!(e, Error::Refused) {
                Error::Authorization
            } else {
                e
            }
        })?;
        let caps = w.capabilities().await?;
        Ok((w, caps))
    }
    /// AUTHENTICATE XOAUTH2 with the initial response (RFC 4959 SASL-IR; Exchange Online and
    /// Gmail): "user=<address>^Aauth=Bearer <token>^A^A". A server's error challenge is answered
    /// with an empty line, after which it says NO: "msImapRefused" (Exchange says the same for
    /// IMAP turned off for the mailbox and for a token without the IMAP scope).
    async fn xoauth2(&mut self, user: &str, token: &str) -> Result<()> {
        use imap_next::imap_types::auth::{AuthMechanism, AuthenticateData};
        let ir = format!("user={user}\x01auth=Bearer {token}\x01\x01").into_bytes();
        let cmd = Command::new("A", CommandBody::authenticate_with_ir(AuthMechanism::XOAuth2, ir)).map_err(|_| Error::Protocol)?;
        self.client.enqueue_command(cmd);
        timeout(Duration::from_secs(30), async {
            loop {
                match self.stream.next(&mut self.client).await.map_err(transport)? {
                    Event::AuthenticateStatusReceived { status: Status::Tagged(t), .. } => {
                        return if t.body.kind == StatusKind::Ok {
                            Ok(())
                        } else {
                            Err(Error::Provider(inbox_source::ProviderFailure::local(inbox_source::FailureKind::Permission, "msImapRefused")))
                        };
                    }
                    Event::AuthenticateStatusReceived { .. } => return Err(Error::Protocol),
                    Event::AuthenticateContinuationRequestReceived { .. }
                        if self.client.set_authenticate_data(AuthenticateData::r#continue(Vec::new())).is_err() =>
                    {
                        return Err(Error::Protocol);
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| Error::Offline)?
    }
    async fn capabilities(&mut self) -> Result<Vec<String>> {
        let reply = self.command(CommandBody::Capability).await?;
        reply
            .data
            .into_iter()
            .find_map(|d| match d {
                Data::Capability(v) => Some(
                    v.as_ref()
                        .iter()
                        .map(|x| x.to_string().to_ascii_uppercase())
                        .collect(),
                ),
                _ => None,
            })
            .ok_or(Error::Protocol)
    }
    /// EXAMINE, with UIDNEXT and HIGHESTMODSEQ when the server says them (HIGHESTMODSEQ: once
    /// CONDSTORE is enabled on the connection).
    pub async fn examine_state(&mut self, name: &str) -> Result<(u32, u32, Option<u64>)> {
        let r = self
            .command(CommandBody::examine(name.to_owned()).map_err(|_| Error::Protocol)?)
            .await?;
        let mut generation = None;
        let mut modseq = None;
        for c in &r.codes {
            match c {
                Code::UidValidity(u) => generation = Some(u.get()),
                Code::HighestModSeq(m) => modseq = Some(m.get()),
                _ => {}
            }
        }
        let exists = r.data.iter().find_map(|d| match d {
            Data::Exists(n) => Some(*n),
            _ => None,
        });
        Ok((generation.ok_or(Error::Protocol)?, exists.ok_or(Error::Protocol)?, modseq))
    }
    pub async fn examine(&mut self, name: &str) -> Result<(u32, u32)> {
        let r = self
            .command(CommandBody::examine(name.to_owned()).map_err(|_| Error::Protocol)?)
            .await?;
        let generation = r
            .codes
            .into_iter()
            .find_map(|c| match c {
                Code::UidValidity(u) => Some(u.get()),
                _ => None,
            })
            .ok_or(Error::Protocol)?;
        let exists = r
            .data
            .into_iter()
            .find_map(|d| match d {
                Data::Exists(n) => Some(n),
                _ => None,
            })
            .ok_or(Error::Protocol)?;
        Ok((generation, exists))
    }
    /// Only fixed LIST, UID SEARCH and numeric UID FETCH templates call this. The codec verifies the complete command.
    /// ENABLE CONDSTORE (RFC 7162): from then on EXAMINE says HIGHESTMODSEQ; with `qresync`,
    /// ENABLE CONDSTORE QRESYNC (round 10): a FETCH may then ask for VANISHED. True when the
    /// server says QRESYNC is enabled.
    pub async fn enable_condstore(&mut self, qresync: bool) -> Result<bool> {
        use imap_next::imap_types::{core::Vec1, extensions::enable::CapabilityEnable};
        let mut caps = vec![CapabilityEnable::CondStore];
        if qresync {
            caps.push(CapabilityEnable::try_from("QRESYNC").map_err(|_| Error::Protocol)?);
        }
        let r = self.command(CommandBody::Enable { capabilities: Vec1::try_from(caps).map_err(|_| Error::Protocol)? }).await?;
        Ok(qresync && r.data.iter().any(|d| matches!(d, Data::Enabled { capabilities } if capabilities.iter().any(|c| c.to_string().eq_ignore_ascii_case("QRESYNC")))))
    }
    pub async fn query(&mut self, input: &str) -> Result<Reply> {
        let cmd = format!("G {input}\r\n");
        let (tail, c) = CommandCodec::new()
            .decode(cmd.as_bytes())
            .map_err(|_| Error::Protocol)?;
        if !tail.is_empty()
            || !matches!(
                c.body,
                CommandBody::List { .. }
                    | CommandBody::Fetch { uid: true, .. }
                    | CommandBody::Search { uid: true, .. }
            )
        {
            return Err(Error::Protocol);
        }
        self.command(c.into_static().body).await
    }
    pub async fn search_uids(&mut self, q: &str) -> Result<Vec<u32>> {
        self.query(q)
            .await?
            .data
            .into_iter()
            .find_map(|d| match d {
                Data::Search(items, _) => Some(items.into_iter().map(|n| n.get()).collect()),
                _ => None,
            })
            .ok_or(Error::Protocol)
    }
    /// IDLE in the selected mailbox until the server reports a change or `max` passes, then
    /// DONE. True when something changed (new mail, a removal, flags).
    pub(super) async fn idle(&mut self, max: Duration) -> Result<bool> {
        let cmd = Command::new("I", CommandBody::Idle).map_err(|_| Error::Protocol)?;
        self.client.enqueue_command(cmd);
        let mut changed = false;
        timeout(Duration::from_secs(30), async {
            loop {
                match self.stream.next(&mut self.client).await.map_err(transport)? {
                    Event::IdleAccepted { .. } => return Ok(()),
                    Event::IdleRejected { .. } => return Err(Error::Unsupported),
                    Event::DataReceived { .. } => changed = true,
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| Error::Offline)??;
        if !changed {
            // The stream is cancellation safe: a timeout leaves it ready for DONE.
            if let Ok(ev) = timeout(max, self.stream.next(&mut self.client)).await {
                match ev.map_err(transport)? {
                    Event::DataReceived { .. } => changed = true,
                    Event::StatusReceived { status: Status::Untagged(_) } => {}
                    _ => {}
                }
            }
        }
        self.client.set_idle_done();
        timeout(Duration::from_secs(30), async {
            loop {
                match self.stream.next(&mut self.client).await.map_err(transport)? {
                    Event::StatusReceived { status: Status::Tagged(t) } if t.tag.inner() == "I" => return Ok(()),
                    Event::DataReceived { .. } => changed = true,
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| Error::Offline)??;
        Ok(changed)
    }
    pub(super) async fn command(&mut self, body: CommandBody<'static>) -> Result<Reply> {
        let partial =
            self.reply_items == 128 && matches!(body, CommandBody::Fetch { uid: true, .. });
        // A SEARCH answers in one line at the end: allow it a longer silence.
        let idle = Duration::from_secs(if matches!(body, CommandBody::Search { .. }) { 300 } else { 30 });
        let cmd = Command::new("G", body).map_err(|_| Error::Protocol)?;
        self.client.enqueue_command(cmd);
        // Local patch: the 30 s limit is for silence, not for the whole command. Some servers
        // stream a whole-mailbox UID SEARCH/FETCH slowly but steadily (Purelymail: ~45
        // messages/s, so minutes for a large folder); a fixed limit failed every first sync.
        timeout(Duration::from_secs(3600), async {
            let mut reply = Reply {
                data: vec![],
                codes: vec![],
                skipped: 0,
            };
            loop {
                let next = timeout(idle, self.stream.next(&mut self.client))
                    .await
                    .map_err(|_| Error::Offline)?;
                let ev = match next {
                    Ok(ev) => ev,
                    Err(imap_next::stream::Error::State(
                        imap_next::client::Error::MalformedMessage { discarded_bytes },
                    )) => {
                        let raw = discarded_bytes.declassify();
                        // Partial fetches: GreenMail omits the space before a partial literal.
                        let bound = if partial { 16 * 1024 } else { 9 * 1024 * 1024 };
                        match partial_literal(raw, bound).or_else(|| repaired(raw)) {
                            Some(data) => Event::DataReceived { data },
                            // One response no parser can read must not fail its neighbours:
                            // count it and go on; the caller sees what is missing.
                            None if raw.starts_with(b"* ") => {
                                reply.skipped += 1;
                                continue;
                            }
                            None => return Err(Error::Protocol),
                        }
                    }
                    Err(e) => return Err(transport(e)),
                };
                match ev {
                    Event::DataReceived { data } => {
                        if reply.data.len() >= self.reply_items {
                            return Err(Error::Limit);
                        }
                        reply.data.push(data);
                    }
                    Event::StatusReceived {
                        status: Status::Untagged(b),
                    } => {
                        if let Some(c) = b.code {
                            if reply.codes.len() >= 1024 {
                                return Err(Error::Limit);
                            }
                            reply.codes.push(c);
                        }
                    }
                    Event::StatusReceived {
                        status: Status::Tagged(t),
                    } if t.tag.inner() == "G" && t.body.kind == StatusKind::Ok => {
                        if let Some(c) = t.body.code {
                            reply.codes.push(c);
                        }
                        return Ok(reply);
                    }
                    Event::StatusReceived {
                        status: Status::Tagged(t),
                    } if t.tag.inner() == "G" => return Err(Error::Refused),
                    Event::CommandSent { .. } => (),
                    _ => return Err(Error::Protocol),
                }
            }
        })
        .await
        .map_err(|_| Error::Offline)?
    }
}
