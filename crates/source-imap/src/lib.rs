//! EXAMINE for reads; explicitly authorized fixture sessions may use targeted writes. A wire UID is meaningful only inside a folder generation.
pub use inbox_api::provider::Tls;
/// Round 13: how an account's servers behave (inboxctl provider-facts), read without changing anything.
pub mod facts;
mod mime;
/// Round 12: a message's calendar parts, for invitations.
pub use mime::calendar_parts;
pub mod secrets;
pub mod smtp;
mod wire;
mod write;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use imap_next::imap_types::{
    fetch::{MessageDataItem as Item, Section},
    sequence::SequenceSet,
    mailbox::Mailbox,
    response::Data,
};
use inbox_source as s;
pub use s::SourceError as Error;
use std::{
    collections::{BTreeMap, VecDeque},
    net::IpAddr,
    path::PathBuf,
};
use tokio::sync::Mutex;
type Result<T> = std::result::Result<T, Error>;
fn b64(s: &str) -> String {
    URL_SAFE_NO_PAD.encode(s)
}
pub fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}
#[derive(Clone)]
pub struct Config {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: Tls,
    pub user: String,
    pub test_ca: Option<PathBuf>,
    pub fixture: bool,
    /// Round 12: the password is an OAuth access token, used with SASL XOAUTH2 (Microsoft).
    pub xoauth2: bool,
    /// Round 12: the person let Inbox change mail here (a write policy); a test profile's
    /// loopback server may be written to as before.
    pub writes: bool,
    /// The addresses to connect to, checked by whoever looked the host up (a server another device
    /// named: public ones only). Empty: the host's own, looked up as it connects.
    pub at: Vec<std::net::SocketAddr>,
}
pub type Known = Vec<(String, String, bool, bool)>;
struct Folder {
    name: String,
    /// The name people read: modified UTF-7 decoded, the hierarchy delimiter shown as "/".
    display: String,
    role: s::Role,
}
/// RFC 3501 modified UTF-7 ("&AOk-" for "é"), with the server's hierarchy delimiter turned
/// into "/" so nested folders read like nested labels. Undecodable runs stay as they were.
fn folder_display(name: &str, delimiter: Option<char>) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let Some(end) = tail.find('-') else {
            out.push_str(&rest[at..]);
            rest = "";
            break;
        };
        if end == 0 {
            out.push('&');
        } else {
            let b64 = tail[..end].replace(',', "/");
            let mut bits = 0u32;
            let mut n = 0;
            let mut units = vec![];
            let mut ok = true;
            for c in b64.bytes() {
                let v = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => {
                        ok = false;
                        break;
                    }
                };
                bits = (bits << 6) | u32::from(v);
                n += 6;
                if n >= 16 {
                    n -= 16;
                    units.push(((bits >> n) & 0xFFFF) as u16);
                }
            }
            match String::from_utf16(&units) {
                Ok(v) if ok => out.push_str(&v),
                _ => out.push_str(&rest[at..at + 2 + end]),
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    match delimiter {
        // A "/" that is part of a name ("Projects/Alpha" where the separator is ".") is shown
        // as "∕" (U+2215), so it isn't read as nesting; the server name is kept for commands.
        Some(d) if d != '/' => out.replace('/', "\u{2215}").replace(d, "/"),
        _ => out,
    }
}
struct Plan {
    stream: String,
    generation: u32,
    high: u32,
    /// The folder's HIGHESTMODSEQ when this plan was made (CONDSTORE), for the next checkpoint.
    modseq: Option<u64>,
    missing: VecDeque<u32>,
    corrections: VecDeque<s::Change>,
}
struct State {
    wire: wire::Wire,
    plan: Option<Plan>,
}
pub struct Imap {
    writes: bool,
    /// A test profile's loopback server.
    test: bool,
    /// The server's registrable domain, whose own Authentication-Results are believed.
    authserv: Option<String>,
    /// The server's host name as configured (round 11: a test server's own results).
    host: String,
    account: String,
    identity: String,
    caps: Vec<String>,
    /// QRESYNC enabled on this connection (round 10): an expunge is named by VANISHED, not
    /// found by reading the folder whole.
    qresync: bool,
    folders: BTreeMap<String, Folder>,
    known: BTreeMap<String, BTreeMap<String, (bool, bool)>>,
    state: Mutex<State>,
    /// Round 12: how to connect again when one message's answer leaves the connection unusable
    /// (a literal that lies about its size, a cut reply): the settings and the password.
    cfg: Config,
    pw: zeroize::Zeroizing<String>,
    preview: bool,
}
impl Imap {
    pub async fn connect(c: &Config, pw: &str, known: Known) -> Result<Self> {
        Self::session(c, pw, known, false).await
    }
    pub async fn preview_session(c: &Config, pw: &str) -> Result<Self> {
        Self::session(c, pw, vec![], true).await
    }
    async fn list_folders(wire: &mut wire::Wire, account: &str) -> Result<BTreeMap<String, Folder>> {
        let mut folders = BTreeMap::new();
        for d in wire.query("LIST \"\" \"*\"").await?.data {
            if let Data::List { mailbox, items, delimiter } = d {
                let attrs = items
                    .iter()
                    .map(|v| v.to_string().to_ascii_lowercase())
                    .collect::<Vec<_>>();
                if attrs.iter().any(|v| v == "\\noselect") {
                    continue;
                }
                let name = match mailbox {
                    Mailbox::Inbox => "INBOX".into(),
                    Mailbox::Other(v) => {
                        String::from_utf8(v.as_ref().to_vec()).map_err(|_| Error::Protocol)?
                    }
                };
                let role = if name.eq_ignore_ascii_case("INBOX") {
                    s::Role::Inbox
                } else if attrs.iter().any(|v| v == "\\trash") {
                    s::Role::Trash
                } else if attrs.iter().any(|v| v == "\\archive") {
                    s::Role::Archive
                } else if attrs.iter().any(|v| v == "\\all") {
                    s::Role::All
                } else if attrs.iter().any(|v| v == "\\junk") {
                    s::Role::Junk
                } else if attrs.iter().any(|v| v == "\\sent") {
                    s::Role::Sent
                } else if attrs.iter().any(|v| v == "\\drafts") {
                    s::Role::Drafts
                } else if attrs.iter().any(|v| v == "\\flagged") {
                    s::Role::Flagged
                } else if attrs.iter().any(|v| v == "\\important") {
                    s::Role::Important
                } else {
                    s::Role::Custom
                };
                let display = folder_display(&name, delimiter.map(|d| d.inner()));
                folders.insert(
                    format!("{account}:box:{}", b64(&name)),
                    Folder { name, display, role },
                );
            }
        }
        Ok(folders)
    }
    async fn session(c: &Config, pw: &str, known: Known, preview: bool) -> Result<Self> {
        let (mut wire, caps) = wire::Wire::connect(c, pw, preview).await?;
        let folders = Self::list_folders(&mut wire, &c.name).await?;
        // CONDSTORE (round 9): enabled so EXAMINE says HIGHESTMODSEQ; a folder whose modseq and
        // count haven't moved is then not read again at all.
        let mut qresync = false;
        if caps.iter().any(|v| v == "CONDSTORE" || v == "QRESYNC") && caps.iter().any(|v| v == "ENABLE") {
            qresync = wire.enable_condstore(caps.iter().any(|v| v == "QRESYNC")).await?;
        }
        let mut by_folder: BTreeMap<String, BTreeMap<_, _>> = BTreeMap::new();
        for (stream, id, u, f) in known {
            by_folder.entry(stream).or_default().insert(id, (u, f));
        }
        Ok(Self {
            writes: c.writes || (c.fixture && loopback(&c.host)),
            test: c.fixture && loopback(&c.host),
            authserv: s::domain::registrable(&c.host),
            host: c.host.clone(),
            account: c.name.clone(),
            identity: c.user.clone(),
            folders,
            caps,
            qresync,
            known: by_folder,
            state: Mutex::new(State { wire, plan: None }),
            cfg: c.clone(),
            pw: zeroize::Zeroizing::new(pw.to_owned()),
            preview,
        })
    }
    /// Round 12: a new connection in place of one an answer left unusable, the folder examined
    /// again (its UIDVALIDITY must not have moved).
    async fn reconnect(&self, state: &mut State, folder: &str, generation: u32) -> Result<()> {
        let (wire, caps) = wire::Wire::connect(&self.cfg, &self.pw, self.preview).await?;
        state.wire = wire;
        if self.qresync || (caps.iter().any(|v| v == "CONDSTORE" || v == "QRESYNC") && caps.iter().any(|v| v == "ENABLE")) {
            state.wire.enable_condstore(caps.iter().any(|v| v == "QRESYNC")).await?;
        }
        if state.wire.examine_state(folder).await?.0 != generation {
            return Err(Error::InvalidCheckpoint);
        }
        Ok(())
    }
    pub async fn part_inventory(&self, key: &str) -> Result<Vec<s::Part>> {
        let (f, g, uid) = self.locate(key)?;
        let mut st = self.state.lock().await;
        if st.wire.examine(&f.name).await?.0 != g {
            return Err(Error::InvalidCheckpoint);
        }
        for d in st
            .wire
            .query(&format!("UID FETCH {uid} (UID BODYSTRUCTURE)"))
            .await?
            .data
        {
            if let Data::Fetch { items, .. } = d
                && items
                    .as_ref()
                    .iter()
                    .any(|i| matches!(i,Item::Uid(n) if n.get()==uid))
                && let Some(b) = items.as_ref().iter().find_map(|i| {
                    if let Item::BodyStructure(b) = i {
                        Some(b)
                    } else {
                        None
                    }
                }) {
                    let mut out = vec![];
                    mime::parts(b, "", &mut out)?;
                    return Ok(out);
                }
        }
        Err(Error::Gone)
    }
    pub async fn validate_sent(&self, box_id: &str, append: bool) -> Result<()> {
        let f = self.folders.get(box_id).ok_or(Error::Gone)?;
        let mut st = self.state.lock().await;
        if append {
            use imap_next::imap_types::{command::CommandBody, response::Code};
            let r = st
                .wire
                .command(CommandBody::select(f.name.clone()).map_err(|_| Error::Protocol)?)
                .await?;
            if !r.codes.contains(&Code::ReadWrite) || r.codes.contains(&Code::ReadOnly) {
                return Err(Error::Refused);
            }
        } else {
            st.wire.examine(&f.name).await?;
        }
        Ok(())
    }
    pub async fn append_sent(&self, box_id: &str, raw: &[u8]) -> Result<()> {
        use imap_next::imap_types::{command::CommandBody, flag::Flag};
        let f = self.folders.get(box_id).ok_or(Error::Gone)?;
        self.check_append(raw.len())?;
        let cmd = CommandBody::append(f.name.clone(), vec![Flag::Seen], None, raw.to_vec())
            .map_err(|_| Error::Protocol)?;
        self.state.lock().await.wire.command(cmd).await?;
        Ok(())
    }
    /// Wait in IDLE on the inbox (a connection of its own) until the server reports a change or
    /// `max` passes (servers drop IDLE after 30 minutes; ask for less). True on a change.
    /// Unsupported without the IDLE capability.
    pub async fn idle_inbox(&self, max: std::time::Duration) -> Result<bool> {
        if !self.caps.iter().any(|c| c.eq_ignore_ascii_case("IDLE")) {
            return Err(Error::Unsupported);
        }
        let inbox = self.folders.values().find(|f| f.role == s::Role::Inbox).ok_or(Error::Unsupported)?;
        let mut st = self.state.lock().await;
        st.wire.examine(&inbox.name).await?;
        st.wire.idle(max).await
    }
    pub fn capabilities(&self) -> &[String] {
        &self.caps
    }
    pub async fn snippet(&self, entry: &str, part: &str) -> Result<String> {
        let wire = self.section(entry, part, 4096, true).await?;
        mime::prefix(part, &wire)
    }
    async fn section(
        &self,
        entry: &str,
        part: &str,
        budget: usize,
        preview: bool,
    ) -> Result<Vec<u8>> {
        self.section_prefix(entry, part, budget, preview.then_some(4096)).await
    }
    async fn section_prefix(
        &self,
        entry: &str,
        part: &str,
        budget: usize,
        prefix: Option<usize>,
    ) -> Result<Vec<u8>> {
        let preview = prefix.is_some();
        let (folder, generation, uid) = self.locate(entry)?;
        let section = part.split(':').next().ok_or(Error::Protocol)?;
        let nums = section
            .split('.')
            .map(str::parse::<std::num::NonZeroU32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| Error::Protocol)?;
        if nums.is_empty() || nums.len() > 32 || !part.contains(':') {
            return Err(Error::Unsupported);
        }
        let mut st = self.state.lock().await;
        if st.wire.examine(&folder.name).await?.0 != generation {
            return Err(Error::InvalidCheckpoint);
        }
        let partial = prefix.map(|n| format!("<0.{n}>")).unwrap_or_default();
        let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[{section}]{partial})");
        let reply = match st.wire.query(&cmd).await {
            // Some servers refuse to serve section 1 of a one-part message they cannot
            // transcode (an unknown charset); its raw body is the same bytes.
            Err(Error::Refused) if section == "1" => {
                let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[TEXT]{partial})");
                let reply = st.wire.query(&cmd).await?;
                for d in reply.data {
                    if let Data::Fetch { items, .. } = d {
                        for i in items.into_inner() {
                            if let Item::BodyExt { section: Some(Section::Text(None)), data, .. } = i
                                && let Some(raw) = data.into_option()
                            {
                                if raw.len() > budget {
                                    return Err(Error::Limit);
                                }
                                return Ok(raw.as_ref().to_vec());
                            }
                        }
                    }
                }
                return Err(Error::Gone);
            }
            other => other?,
        };
        if reply.data.is_empty() && reply.skipped > 0 {
            // The server sent the part in a form no parser can read (binary bytes in a
            // plain literal): say so for this message only.
            return Err(Error::Provider(s::ProviderFailure::local(s::FailureKind::InvalidResponse, "unreadablePart")));
        }
        for d in reply.data {
            if let Data::Fetch { items, .. } = d
                && items
                    .as_ref()
                    .iter()
                    .any(|i| matches!(i,Item::Uid(n) if n.get()==uid))
            {
                for i in items.into_inner() {
                    if let Item::BodyExt {
                        section: Some(Section::Part(n)),
                        data,
                        origin,
                    } = i
                        && n.0.as_ref() == nums
                        && origin == preview.then_some(0)
                        && let Some(raw) = data.into_option()
                    {
                        if raw.len() > budget {
                            return Err(Error::Limit);
                        }
                        return Ok(raw.as_ref().to_vec());
                    }
                }
            }
        }
        Err(Error::Gone)
    }
    /// One window of a part's encoded bytes: BODY.PEEK[n]<offset.len>.
    async fn section_range(&self, entry: &str, part: &str, offset: usize, len: usize) -> Result<Vec<u8>> {
        let (folder, generation, uid) = self.locate(entry)?;
        let section = part.split(':').next().ok_or(Error::Protocol)?;
        let nums = section
            .split('.')
            .map(str::parse::<std::num::NonZeroU32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| Error::Protocol)?;
        if nums.is_empty() || nums.len() > 32 {
            return Err(Error::Unsupported);
        }
        let mut st = self.state.lock().await;
        if st.wire.examine(&folder.name).await?.0 != generation {
            return Err(Error::InvalidCheckpoint);
        }
        let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[{section}]<{offset}.{len}>)");
        let reply = st.wire.query(&cmd).await?;
        if reply.data.is_empty() && reply.skipped > 0 {
            // The part came in a form no parser can read (binary bytes in a plain literal).
            return Err(Error::Provider(s::ProviderFailure::local(s::FailureKind::InvalidResponse, "unreadablePart")));
        }
        for d in reply.data {
            if let Data::Fetch { items, .. } = d {
                for i in items.into_inner() {
                    if let Item::BodyExt { section: Some(Section::Part(n)), data, origin } = i
                        && n.0.as_ref() == nums
                        && origin.is_none_or(|o| o as usize == offset)
                    {
                        let raw = data.into_option().map(|v| v.as_ref().to_vec()).unwrap_or_default();
                        if raw.len() > len {
                            return Err(Error::Protocol);
                        }
                        return Ok(raw);
                    }
                }
            }
        }
        Err(Error::Gone)
    }
    /// A part's Content-Transfer-Encoding from its own MIME header (BODY[n.MIME]), and whether
    /// it is an attached message (message/rfc822).
    async fn part_encoding(&self, entry: &str, section: &str) -> Result<(String, bool)> {
        let (folder, generation, uid) = self.locate(entry)?;
        if section.is_empty() || section.len() > 100 || !section.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return Err(Error::Unsupported);
        }
        let mut st = self.state.lock().await;
        if st.wire.examine(&folder.name).await?.0 != generation {
            return Err(Error::InvalidCheckpoint);
        }
        let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[{section}.MIME])");
        for d in st.wire.query(&cmd).await?.data {
            if let Data::Fetch { items, .. } = d {
                for i in items.into_inner() {
                    if let Item::BodyExt { section: Some(Section::Mime(_)), data, .. } = i
                        && let Some(raw) = data.into_option()
                    {
                        let fields = s::header_fields(raw.as_ref());
                        let enc = fields
                            .iter()
                            .find(|(n, _)| n.eq_ignore_ascii_case("Content-Transfer-Encoding"))
                            .map(|(_, v)| v.trim().to_ascii_lowercase())
                            .unwrap_or_else(|| "7bit".into());
                        let message = fields.iter().any(|(n, v)| n.eq_ignore_ascii_case("Content-Type") && v.trim().to_ascii_lowercase().starts_with("message/rfc822"));
                        return Ok((enc, message));
                    }
                }
            }
        }
        Ok(("7bit".into(), false))
    }
    /// An attached message's own header (BODY[n.HEADER]).
    async fn part_header(&self, entry: &str, section: &str) -> Result<Vec<u8>> {
        let (folder, generation, uid) = self.locate(entry)?;
        let mut st = self.state.lock().await;
        if st.wire.examine(&folder.name).await?.0 != generation {
            return Err(Error::InvalidCheckpoint);
        }
        let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[{section}.HEADER])");
        for d in st.wire.query(&cmd).await?.data {
            if let Data::Fetch { items, .. } = d {
                for i in items.into_inner() {
                    if let Item::BodyExt { section: Some(Section::Header(Some(_))), data, .. } = i
                        && let Some(raw) = data.into_option()
                    {
                        // A header ends with an empty line; some servers leave it off.
                        let mut h = raw.as_ref().to_vec();
                        if !h.is_empty() && !h.ends_with(b"\r\n\r\n") {
                            h.extend_from_slice(if h.ends_with(b"\r\n") { b"\r\n" } else { b"\r\n\r\n" });
                        }
                        return Ok(h);
                    }
                }
            }
        }
        Ok(vec![])
    }
    /// The highest UID of this folder's generation already here (0: none).
    fn known_high(&self, stream: &str, generation: u32) -> u32 {
        self.known.get(stream).map_or(0, |old| old.keys().filter_map(|k| self.locate(k).ok()).filter(|(_, g, _)| *g == generation).map(|(_, _, u)| u).max().unwrap_or(0))
    }
    fn locate(&self, key: &str) -> Result<(&Folder, u32, u32)> {
        let (prefix, uid) = key.rsplit_once(':').ok_or(Error::Gone)?;
        let (folder, generation) = prefix.rsplit_once(':').ok_or(Error::Gone)?;
        Ok((
            self.folders.get(folder).ok_or(Error::Gone)?,
            generation.parse().map_err(|_| Error::Gone)?,
            uid.parse().map_err(|_| Error::Gone)?,
        ))
    }
    /// CONDSTORE (RFC 7162), from the last complete round's checkpoint "generation:high:modseq":
    /// nothing at all when the folder's HIGHESTMODSEQ and count are as they were; else the new
    /// UIDs above `high` and the flags changed since (FETCH CHANGEDSINCE). None (read the folder
    /// whole, as without CONDSTORE) when the count doesn't add up: something was expunged, which
    /// only QRESYNC would name.
    async fn quick_plan(&self, wire: &mut wire::Wire, stream: &str, generation: u32, exists: u32, modseq: u64, checkpoint: &str) -> Result<Option<Plan>> {
        let f: Vec<&str> = checkpoint.split(':').collect();
        let [g, high, then] = f.as_slice() else { return Ok(None) };
        let (Ok(g), Ok(high), Ok(then)) = (g.parse::<u32>(), high.parse::<u32>(), then.parse::<u64>()) else { return Ok(None) };
        if g != generation {
            return Ok(None);
        }
        let here: BTreeMap<u32, (String, (bool, bool))> = self.known.get(stream).map(|m| m.iter().filter_map(|(k, v)| self.locate(k).ok().filter(|(_, gg, _)| *gg == generation).map(|(_, _, u)| (u, (k.clone(), *v)))).collect()).unwrap_or_default();
        let empty = |high| Plan { stream: stream.into(), generation, high, modseq: Some(modseq), missing: VecDeque::new(), corrections: VecDeque::new() };
        if modseq == then && exists as usize == here.len() {
            return Ok(Some(empty(high)));
        }
        // New UIDs: above high (UIDs only grow in a generation). With QRESYNC an expunge may hide
        // new mail in the count, so they are always asked for when anything changed.
        let new: Vec<u32> = if exists as usize > here.len() || (self.qresync && modseq != then) { wire.search_uids(&format!("UID SEARCH UID {}:*", high.saturating_add(1))).await?.into_iter().filter(|u| *u > high).collect() } else { vec![] };
        if !self.qresync && exists as usize != here.len() + new.len() {
            return Ok(None);
        }
        let mut corrections = VecDeque::new();
        let mut vanished: Vec<SequenceSet> = vec![];
        if modseq != then && high > 0 {
            let q = if self.qresync { format!("UID FETCH 1:{high} (UID FLAGS) (CHANGEDSINCE {then} VANISHED)") } else { format!("UID FETCH 1:{high} (UID FLAGS) (CHANGEDSINCE {then})") };
            for d in wire.query(&q).await?.data {
                match d {
                    Data::Fetch { items, .. } => {
                        if let Some((uid, unread, starred)) = mime::flags(items.as_ref())
                            && let Some((key, before)) = here.get(&uid)
                            && *before != (unread, starred)
                        {
                            corrections.push_back(s::Change::Flags { entry: key.clone(), unread, starred });
                        }
                    }
                    Data::Vanished { earlier: true, known_uids } => vanished.push(known_uids),
                    _ => {}
                }
            }
        }
        // Expunged since (VANISHED (EARLIER)), of the messages here.
        let gone: Vec<&String> = here.iter().filter(|(u, _)| vanished.iter().any(|v| in_set(v, **u, high))).map(|(_, (k, _))| k).collect();
        if exists as usize != here.len() - gone.len() + new.len() {
            // Doesn't add up (a server that didn't say, or mail moving meanwhile): read it whole.
            return Ok(None);
        }
        corrections.extend(gone.into_iter().map(|k| s::Change::RemoveEntry(k.clone())));
        let mut p = empty(new.iter().copied().max().unwrap_or(high).max(high));
        p.missing = new.into_iter().rev().collect();
        p.corrections = corrections;
        Ok(Some(p))
    }
    fn append_limit(&self) -> Option<u64> {
        // RFC 7889: APPENDLIMIT=N for every folder (a bare APPENDLIMIT means per folder: not read).
        self.caps.iter().find_map(|c| c.strip_prefix("APPENDLIMIT=")).and_then(|v| v.parse().ok())
    }
    /// Over the server's APPENDLIMIT (round 10): said before trying, as Provider Limit.
    pub(crate) fn check_append(&self, bytes: usize) -> Result<()> {
        match self.append_limit() {
            Some(limit) if bytes as u64 > limit => Err(Error::Provider(s::ProviderFailure::local(s::FailureKind::Limit, "appendLimit"))),
            _ => Ok(()),
        }
    }
    async fn plan(
        &self,
        wire: &mut wire::Wire,
        stream: &str,
        generation: u32,
        exists: u32,
    ) -> Result<Plan> {
        if exists > 100_000 {
            return Err(Error::Limit);
        }
        let mut ids = BTreeMap::new();
        if exists != 0 {
            let all = wire.search_uids("UID SEARCH ALL").await?;
            for uid in all {
                ids.insert(uid, (false, false));
            }
            if self.known.get(stream).is_some_and(|x| !x.is_empty()) {
                for (q, which) in [("UID SEARCH UNSEEN", true), ("UID SEARCH FLAGGED", false)] {
                    for uid in wire.search_uids(q).await? {
                        let flags = ids.get_mut(&uid).ok_or(Error::InvalidCheckpoint)?;
                        if which {
                            flags.0 = true
                        } else {
                            flags.1 = true
                        }
                    }
                }
            }
        }
        // A racing arrival/expunge or incomplete inventory cannot prove that a local UID vanished.
        if ids.len() != exists as usize {
            return Err(Error::InvalidCheckpoint);
        }
        let high = ids.last_key_value().map_or(0, |(n, _)| *n);
        let mut corrections = vec![];
        if let Some(old) = self.known.get(stream) {
            for (key, prior) in old {
                let (_, g, u) = self.locate(key)?;
                match if g == generation {
                    ids.remove(&u)
                } else {
                    None
                } {
                    Some(now) if now != *prior => corrections.push(s::Change::Flags {
                        entry: key.clone(),
                        unread: now.0,
                        starred: now.1,
                    }),
                    Some(_) => (),
                    None => corrections.push(s::Change::RemoveEntry(key.clone())),
                }
            }
        }
        let mut missing: Vec<u32> = ids.into_keys().rev().collect();
        if missing.len() > 64 {
            // UIDs follow the order mail entered the folder, not its age (mail copied in from
            // elsewhere comes last): newest first by the server's arrival date (INTERNALDATE,
            // what SORT ARRIVAL uses), one small fetch for the folder.
            let mut dates = BTreeMap::new();
            for d in wire.query("UID FETCH 1:* (UID INTERNALDATE)").await?.data {
                if let Data::Fetch { items, .. } = d {
                    let mut uid = None;
                    let mut at = None;
                    for i in items.as_ref() {
                        match i {
                            Item::Uid(n) => uid = Some(n.get()),
                            Item::InternalDate(t) => at = Some(t.as_ref().timestamp()),
                            _ => {}
                        }
                    }
                    if let (Some(u), Some(t)) = (uid, at) {
                        dates.insert(u, t);
                    }
                }
            }
            missing.sort_by_key(|u| (std::cmp::Reverse(dates.get(u).copied().unwrap_or(i64::MIN)), std::cmp::Reverse(*u)));
        }
        Ok(Plan {
            stream: stream.into(),
            generation,
            high,
            modseq: None,
            missing: missing.into(),
            corrections: corrections.into(),
        })
    }
}
impl s::Source for Imap {
    fn discover(&self) -> s::Call<'_, s::Discovery> {
        Box::pin(async {
            let mut collections = self
                .folders
                .iter()
                .map(|(k, f)| s::Collection {
                    key: k.clone(),
                    name: f.display.clone(),
                    role: f.role,
                })
                .collect::<Vec<_>>();
            collections.sort_by_key(|b| b.role != s::Role::Inbox);
            Ok(s::Discovery {
                account: self.account.clone(),
                name: self.account.clone(),
                source_kind: "imap".into(),
                identity: s::Actor {
                    name: self.identity.clone(),
                    endpoint: None,
                },
                mark_hue: 180.,
                filing: s::Filing::Folders,
                label_colors: vec![],
                stream: collections
                    .first()
                    .map(|c| c.key.clone())
                    .unwrap_or_default(),
                collections,
                capabilities: vec![
                    (s::Feature::Parts, s::Support::Native),
                    (s::Feature::Threads, s::Support::LocalOnly),
                ],
            })
        })
    }
    fn pull(&self, r: s::PullRequest) -> s::Call<'_, s::ChangePage> {
        Box::pin(async move {
            if r.page_size == 0 {
                return Err(Error::Limit);
            }
            let mut state = self.state.lock().await;
            let folder = self.folders.get(&r.stream).ok_or(Error::Gone)?;
            let (generation, exists, modseq) = state.wire.examine_state(&folder.name).await?;
            // Round 12: the folder's own counts (EXISTS, UNSEEN) when a new plan has mail to fetch.
            let mut provider = None;
            let mut p = match state.plan.take() {
                Some(p) if p.stream == r.stream && p.generation == generation && !r.new_only => p,
                Some(p) if p.stream == r.stream && p.generation == generation && r.new_only => {
                    let mut p = p;
                    let high = self.known_high(&r.stream, generation);
                    p.missing.retain(|u| *u > high);
                    p
                }
                Some(_) => return Err(Error::InvalidCheckpoint),
                None => {
                    let quick = match (modseq, r.progress.checkpoint.as_deref()) {
                        (Some(m), Some(ck)) => self.quick_plan(&mut state.wire, &r.stream, generation, exists, m, ck).await?,
                        _ => None,
                    };
                    let mut fresh = match quick {
                        Some(p) => p,
                        None => {
                            if modseq.is_some() && r.progress.checkpoint.is_some() && std::env::var_os("INBOX_LOG").is_some() {
                                eprintln!("source-imap: folder read whole (CONDSTORE/QRESYNC couldn't say what changed)");
                            }
                            self.plan(&mut state.wire, &r.stream, generation, exists).await?
                        }
                    };
                    fresh.modseq = modseq;
                    // New mail only: above the newest UID here (UIDs only grow in a generation).
                    if r.new_only {
                        let high = self.known_high(&r.stream, generation);
                        fresh.missing.retain(|u| *u > high);
                    }
                    if !fresh.missing.is_empty()
                        && let Ok(unseen) = state.wire.search_uids("UID SEARCH UNSEEN").await
                    {
                        provider = Some(s::Change::ProviderCount { collection: r.stream.clone(), total: u64::from(exists), unread: unseen.len() as u64, conversations: false });
                    }
                    if let Some(saved) = r.progress.continuation.as_deref() {
                        let fields = saved
                            .split(':')
                            .map(str::parse::<u32>)
                            .collect::<std::result::Result<Vec<_>, _>>()
                            .map_err(|_| Error::InvalidCheckpoint)?;
                        let [old, high, next] = fields.as_slice() else {
                            return Err(Error::InvalidCheckpoint);
                        };
                        if next > high {
                            return Err(Error::InvalidCheckpoint);
                        }
                        // The plan is newest first by arrival date whatever the saved position:
                        // mail that came meanwhile goes first, the rest resumes where it was.
                        let _ = (old, next);
                    }
                    fresh
                }
            };
            // On a new connection, reconstruct remaining work from the entries committed with the cursor.
            // A continuation in an older UIDVALIDITY cannot skip a UID in the new generation.
            let limit = r.page_size.min(64);
            let mut changes = p
                .corrections
                .drain(..limit.min(p.corrections.len()))
                .collect::<Vec<_>>();
            let counted = provider.is_some();
            changes.extend(provider);
            let uids: Vec<_> = p
                .missing
                .drain(..p.missing.len().min(limit - (changes.len() - usize::from(counted))))
                .collect();
            if !uids.is_empty() {
                let seq = uids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let mut fetched = BTreeMap::new();
                // Round 12: a batch whose answer can't be read (a literal that lies about its
                // size, a reply cut or never ended) costs a new connection, then each message
                // is asked for alone below; only the account's or the network's own failure
                // stops the page.
                let batch = match state
                    .wire
                    .query(&format!(
                        "UID FETCH {seq} (UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])"
                    ))
                    .await
                {
                    Ok(r) => r.data,
                    Err(e) if s::unreadable(&e).is_some() || matches!(e, Error::Offline) => {
                        if std::env::var_os("INBOX_LOG").is_some() {
                            eprintln!("source-imap: a batch of {} couldn't be read ({e}): each alone", uids.len());
                        }
                        self.reconnect(&mut state, &folder.name, generation).await?;
                        vec![]
                    }
                    Err(e) => return Err(e),
                };
                for d in batch {
                    if let Data::Fetch { items, .. } = d
                        && let Some((uid, _, _)) = mime::flags(items.as_ref())
                        && uids.contains(&uid)
                        && items
                            .as_ref()
                            .iter()
                            .any(|i| matches!(i, Item::BodyStructure(_)))
                        && let Ok(v) = mime::header(self.authserv.as_deref(), &self.account, &r.stream, generation, items.as_ref()) {
                            fetched.insert(uid, v);
                        }
                }
                // A message whose response could not be read is asked for alone, first without
                // its structure, then with flags only; it is listed with a typed reason rather
                // than failing its neighbours. One the server no longer has is left to the next
                // inventory.
                for uid in uids.iter().copied().filter(|u| !fetched.contains_key(u)).collect::<Vec<_>>() {
                    // Round 12: an answer that couldn't be read at all, for every way of asking:
                    // the message is listed as one that couldn't be read (not left out).
                    // Round 12 (wire fuzz): a date the parser can't read fails its whole line, so
                    // the message is asked for once more without INTERNALDATE (its date then comes
                    // from its Date header).
                    const WAYS: [&str; 4] = ["UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER]", "UID FLAGS RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER]", "UID FLAGS RFC822.SIZE BODY.PEEK[HEADER]", "UID FLAGS RFC822.SIZE"];
                    let mut way = 0;
                    while way < WAYS.len() {
                        let items = WAYS[way];
                        way += 1;
                        let reply = match state.wire.query(&format!("UID FETCH {uid} ({items})")).await {
                            Ok(r) => r,
                            Err(e) if s::unreadable(&e).is_some() || matches!(e, Error::Offline) => {
                                // Round 12 (wire fuzz: a literal longer than what follows, or one
                                // that never ends, cost 30 s for every way of asking with the
                                // header): after a wait that ran out, only flags and size (no
                                // literal to wait for).
                                if matches!(e, Error::Offline) {
                                    way = way.max(WAYS.len() - 1);
                                }
                                self.reconnect(&mut state, &folder.name, generation).await?;
                                continue;
                            }
                            Err(e) => return Err(e),
                        };
                        let got = reply.data.into_iter().find_map(|d| match d {
                            Data::Fetch { items, .. } if mime::flags(items.as_ref()).is_some_and(|(n, _, _)| n == uid) => {
                                mime::header(self.authserv.as_deref(), &self.account, &r.stream, generation, items.as_ref()).ok()
                            }
                            _ => None,
                        });
                        if let Some(mut v) = got {
                            if !items.contains("HEADER") {
                                v.retain(|c| !matches!(c, s::Change::Problem { .. }));
                                v.push(s::Change::Problem { entry: format!("{}:{generation}:{uid}", r.stream), reason: "unreadableMessage".into() });
                            }
                            fetched.insert(uid, v);
                            break;
                        }
                        // Nothing of it could be read (a line no parser reads, a FETCH without
                        // its UID or with another, or no answer): try less.
                    }
                    // Round 12 (wire fuzz: answers without the UID, with another UID, or a date no
                    // parser reads were left out with the sync complete, and missed again on every
                    // sync). The UID is in the folder's own list: one that still can't be read is
                    // listed as such and read again on a schedule; one the server no longer has
                    // goes at that reading or the next inventory.
                    if let std::collections::btree_map::Entry::Vacant(v) = fetched.entry(uid) {
                        let key = format!("{}:{generation}:{uid}", r.stream);
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
                        v.insert(s::unreadable_entry(&key, &format!("{key}:t"), now, vec![r.stream.clone()], "unreadableMessage"));
                    }
                }
                for group in fetched.into_values().rev() {
                    changes.extend(group);
                }
            }
            let end = if !p.missing.is_empty() || !p.corrections.is_empty() {
                let next = p.missing.front().copied().unwrap_or(0);
                let token = format!("{}:{}:{next}", p.generation, p.high);
                state.plan = Some(p);
                s::PageEnd::More(token)
            } else {
                s::PageEnd::Complete(match p.modseq {
                    Some(m) => format!("{}:{}:{m}", p.generation, p.high),
                    None => format!("{}:{}", p.generation, p.high),
                })
            };
            Ok(s::ChangePage { changes, end })
        })
    }
    fn hydrate<'a>(
        &'a self,
        r: s::PartRequest,
        sink: &'a mut dyn s::PartSink,
    ) -> s::Call<'a, s::PartReceipt> {
        Box::pin(async move {
            // Read in windows, never one response over the cap: a single huge literal leaves the
            // connection unusable. The first 256 KB is all a part over the cap shows.
            const PREFIX: usize = 256 * 1024;
            const WINDOW: usize = 4 * 1024 * 1024;
            let cap = r.max_bytes.min(8 * 1024 * 1024);
            // A server that refuses the section (one it cannot transcode) is read whole the old
            // way, which falls back to BODY[TEXT].
            let (mut raw, windowed) = match self.section_range(&r.entry, &r.part, 0, PREFIX).await {
                Err(Error::Refused) => (self.section(&r.entry, &r.part, cap, false).await?, false),
                other => (other?, true),
            };
            let mut over = false;
            if windowed && raw.len() == PREFIX {
                loop {
                    let chunk = self.section_range(&r.entry, &r.part, raw.len(), WINDOW).await?;
                    let n = chunk.len();
                    raw.extend_from_slice(&chunk);
                    if raw.len() > cap {
                        over = true;
                        break;
                    }
                    if n < WINDOW {
                        break;
                    }
                }
            }
            if over {
                // A text part over the limit (a 50 MB log): its beginning, marked as cut.
                if !r.part.split(':').nth(1).is_some_and(|m| m.starts_with("text/")) {
                    return Err(Error::Limit);
                }
                raw.truncate(PREFIX);
                let display = mime::prefix_text(&r.part, &raw, true)?;
                sink.write(display.as_bytes()).await?;
                return Ok(s::PartReceipt { bytes: display.len(), readable_text: Some(display), truncated: true });
            }
            if r.part
                .split(':')
                .nth(1)
                .is_some_and(inbox_mail::html_body::raster)
            {
                let bytes = mime::decode_image(&r.part, &raw)?;
                sink.write(&bytes).await?;
                return Ok(s::PartReceipt {
                    bytes: bytes.len(),
                    readable_text: None,
                    truncated: false,
                });
            }
            let (bytes, display) = mime::decode(&r.part, &raw)?;
            sink.write(&bytes).await?;
            Ok(s::PartReceipt {
                bytes: bytes.len(),
                readable_text: Some(display),
                truncated: false,
            })
        })
    }
    fn raw_message<'a>(&'a self, entry: &'a str, cap: usize) -> s::Call<'a, Vec<u8>> {
        Box::pin(async move {
            // BODY.PEEK[] (nothing marked read) in 4 MB windows, under the response limit.
            let (folder, generation, uid) = self.locate(entry)?;
            let name = folder.name.clone();
            let len = 4 * 1024 * 1024;
            let mut out = vec![];
            loop {
                let mut st = self.state.lock().await;
                if st.wire.examine(&name).await?.0 != generation {
                    return Err(Error::InvalidCheckpoint);
                }
                let cmd = format!("UID FETCH {uid} (UID BODY.PEEK[]<{}.{len}>)", out.len());
                let reply = st.wire.query(&cmd).await?;
                drop(st);
                let mut got = None;
                for d in reply.data {
                    if let Data::Fetch { items, .. } = d {
                        for i in items.into_inner() {
                            if let Item::BodyExt { section: None, data, .. } = i {
                                got = Some(data.into_option().map(|v| v.as_ref().to_vec()).unwrap_or_default());
                            }
                        }
                    }
                }
                let chunk = got.ok_or(Error::Gone)?;
                let n = chunk.len();
                out.extend(chunk);
                if out.len() > cap {
                    return Err(Error::Limit);
                }
                if n < len {
                    return Ok(out);
                }
            }
        })
    }
    fn fetch_part<'a>(&'a self, r: s::PartRequest, sink: &'a mut dyn s::PartSink) -> s::Call<'a, s::PartReceipt> {
        Box::pin(async move {
            // Attachments are stored by section number alone; text and inline images carry
            // their type and encoding in the key.
            let mut message = false;
            let key = if r.part.contains(':') {
                r.part.clone()
            } else {
                let (enc, m) = self.part_encoding(&r.entry, &r.part).await?;
                message = m;
                let enc = if enc.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { enc } else { "7bit".into() };
                format!("{}:application/octet-stream:{enc}:unknown", r.part)
            };
            // Encoded size runs up to 4/3 of the decoded limit plus line breaks. Read in 4 MiB
            // windows so progress is real and no single response is huge.
            const WINDOW: usize = 4 * 1024 * 1024;
            let enc = key.split(':').nth(2).unwrap_or("7bit").to_ascii_lowercase();
            let wire_cap = r.max_bytes.saturating_mul(4) / 3 + 1024 * 1024;
            let mut offset = 0usize;
            let mut b64 = mime::Base64Stream::default();
            let mut held = vec![];
            let mut total = 0usize;
            // An attached message is its header and its body: some servers (GreenMail) give only
            // the body for BODY[n], others both. The header is added when the body lacks it.
            let mut header = if message { self.part_header(&r.entry, &r.part).await? } else { vec![] };
            loop {
                let chunk = self.section_range(&r.entry, &key, offset, WINDOW).await?;
                if !header.is_empty() {
                    let probe = header.len().min(chunk.len()).min(256);
                    let missing = probe == 0 || !chunk.starts_with(&header[..probe]);
                    if missing && header.len() <= r.max_bytes {
                        total += header.len();
                        sink.write(&header).await?;
                    }
                    header.clear();
                }
                let n = chunk.len();
                offset += n;
                if offset > wire_cap {
                    return Err(Error::Limit);
                }
                let out = match enc.as_str() {
                    "base64" => b64.push(&chunk)?,
                    "7bit" | "8bit" | "binary" | "" => chunk,
                    _ => {
                        held.extend_from_slice(&chunk);
                        vec![]
                    }
                };
                total += out.len();
                if total > r.max_bytes {
                    return Err(Error::Limit);
                }
                if !out.is_empty() {
                    sink.write(&out).await?;
                }
                if n < WINDOW {
                    break;
                }
            }
            let tail = if enc == "base64" { b64.finish()? } else if held.is_empty() { vec![] } else { mime::decode_transfer(&key, &held)? };
            total += tail.len();
            if total > r.max_bytes {
                return Err(Error::Limit);
            }
            if !tail.is_empty() {
                sink.write(&tail).await?;
            }
            Ok(s::PartReceipt { bytes: total, readable_text: None, truncated: false })
        })
    }
    fn find_mail<'a>(&'a self, mid: &'a str, box_id: &'a str) -> s::Call<'a, Option<s::FoundMail>> {
        Box::pin(async move {
            let f = self.folders.get(box_id).ok_or(Error::Gone)?;
            let mid = inbox_mail::bare_id(mid).ok_or(Error::Protocol)?;
            let mut st = self.state.lock().await;
            let (g, _) = st.wire.examine(&f.name).await?;
            let ids = st
                .wire
                .search_uids(&format!("UID SEARCH HEADER Message-ID \"<{mid}>\""))
                .await?;
            if ids.len() > 2 {
                return Err(Error::Uncertain);
            }
            let mut found = None;
            for uid in ids {
                for d in st.wire.query(&format!("UID FETCH {uid} (UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])")).await?.data{
            if let Data::Fetch{items,..}=d && mime::flags(items.as_ref()).is_some_and(|v|v.0==uid){
                let changes=mime::header(self.authserv.as_deref(), &self.account,box_id,g,items.as_ref())?;
                if changes.iter().any(|c|matches!(c,s::Change::MailHeaders{headers,..} if inbox_mail::bare_id(&headers.mid)==Some(mid))) {
                    if found.is_some(){return Err(Error::Uncertain)}let (entry,thread)=changes.iter().find_map(|c|if let s::Change::Entry(e)=c{Some((e.key.clone(),e.conversation.clone()))}else{None}).ok_or(Error::Protocol)?;
                    found=Some(s::FoundMail{entry,thread,changes})
                }
            }
        }
            }
            Ok(found)
        })
    }
    fn compose_headers<'a>(&'a self, key: &'a str) -> s::Call<'a, s::MailHeaders> {
        Box::pin(async move {
            let (folder, g, uid) = self.locate(key)?;
            let mut st = self.state.lock().await;
            if st.wire.examine(&folder.name).await?.0 != g {
                return Err(Error::InvalidCheckpoint);
            }
            let stream = key.rsplitn(3, ':').nth(2).ok_or(Error::Protocol)?;
            for d in st.wire.query(&format!("UID FETCH {uid} (UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])")).await?.data{
            if let Data::Fetch{items,..}=d && mime::flags(items.as_ref()).is_some_and(|v|v.0==uid){
                for ch in mime::header(self.authserv.as_deref(), &self.account,stream,g,items.as_ref())?{if let s::Change::MailHeaders{headers,..}=ch{return Ok(headers)}}
            }
        }
            Err(Error::Gone)
        })
    }
    fn write_folders(&self) -> s::Call<'_, Vec<s::WritableFolder>> {
        Box::pin(self.writable_folders())
    }
    fn move_witness<'a>(&'a self, key: &'a str, dest: &'a str) -> s::Call<'a, String> {
        Box::pin(self.witness(key, dest))
    }
    fn locate_move<'a>(
        &'a self,
        key: &'a str,
        dest: &'a str,
        witness: &'a str,
    ) -> s::Call<'a, s::MoveLocation> {
        Box::pin(self.recover_move(key, dest, witness))
    }
    fn move_witnesses<'a>(&'a self, keys: &'a [String], dest: &'a str) -> s::Call<'a, Vec<String>> {
        Box::pin(self.witnesses(keys, dest))
    }
    fn apply(&self, op: s::BoundOperation) -> s::Call<'_, s::ApplyReport> {
        Box::pin(self.apply_bound(op))
    }
    fn save_draft<'a>(&'a self, raw: &'a [u8], _thread: Option<&'a str>, previous: Option<&'a s::DraftCopy>) -> s::Call<'a, s::DraftCopy> {
        Box::pin(self.save_draft_copy(raw, previous))
    }
    fn check_draft<'a>(&'a self, copy: &'a s::DraftCopy, mid: &'a str, _marker: Option<&'a str>) -> s::Call<'a, s::DraftCheck> {
        Box::pin(self.check_draft_copy(copy, mid))
    }
    fn find_draft<'a>(&'a self, mid: &'a str, marker: Option<&'a str>) -> s::Call<'a, Option<s::DraftCopy>> {
        Box::pin(self.find_draft_copy(mid, marker))
    }
    fn draft_of<'a>(&'a self, entry: &'a str) -> s::Call<'a, Option<s::DraftCopy>> {
        Box::pin(async move { Ok(Some(s::DraftCopy { server: entry.to_owned(), entry: entry.to_owned() })) })
    }
    fn delete_draft<'a>(&'a self, entry: &'a str) -> s::Call<'a, ()> {
        Box::pin(self.remove_draft(entry))
    }
    /// Round 13: the server's own SEARCH in one folder, newest first (the highest UIDs), at most
    /// `limit`. Strings must be ASCII here (a quoted string; non-ASCII: Unsupported).
    fn search(&self, q: s::RemoteQuery) -> s::Call<'_, s::HitPage> {
        Box::pin(async move {
            let key = q.collection.clone().ok_or(Error::Unsupported)?;
            let f = self.folders.get(&key).ok_or(Error::Gone)?;
            let quote = |v: &str| -> Result<String> {
                if v.is_empty() || !v.is_ascii() || v.chars().any(char::is_control) {
                    return Err(Error::Unsupported);
                }
                Ok(format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")))
            };
            // An IMAP date (RFC 3501 date: d-Mon-yyyy) of a UTC instant (civil from days).
            let day = |ms: i64| {
                let z = ms.div_euclid(86_400_000) + 719_468;
                let era = z.div_euclid(146_097);
                let doe = z - era * 146_097;
                let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
                let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
                let mp = (5 * doy + 2) / 153;
                let d = doy - (153 * mp + 2) / 5 + 1;
                let m = if mp < 10 { mp + 3 } else { mp - 9 };
                let y = yoe + era * 400 + i64::from(m <= 2);
                const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                format!("{d}-{}-{y}", M[(m as usize).clamp(1, 12) - 1])
            };
            let mut keys = vec![];
            for t in &q.text {
                keys.push(format!("TEXT {}", quote(t)?));
            }
            for (name, list) in [("FROM", &q.from), ("TO", &q.to), ("SUBJECT", &q.subject)] {
                for v in list {
                    keys.push(format!("{name} {}", quote(v)?));
                }
            }
            if let Some(b) = q.before_ms {
                keys.push(format!("BEFORE {}", day(b)));
            }
            if let Some(a) = q.after_ms {
                keys.push(format!("SINCE {}", day(a)));
            }
            match q.unread {
                Some(true) => keys.push("UNSEEN".into()),
                Some(false) => keys.push("SEEN".into()),
                None => {}
            }
            match q.starred {
                Some(true) => keys.push("FLAGGED".into()),
                Some(false) => keys.push("UNFLAGGED".into()),
                None => {}
            }
            if keys.is_empty() {
                keys.push("ALL".into());
            }
            let mut st = self.state.lock().await;
            let (uv, _) = st.wire.examine(&f.name).await?;
            let mut uids = st.wire.search_uids(&format!("UID SEARCH {}", keys.join(" "))).await?;
            // The next pull examines its own folder again.
            st.plan = None;
            uids.sort_unstable();
            let total = uids.len();
            let take = q.limit.clamp(1, 1000);
            let entries = uids.into_iter().rev().take(take).map(|u| format!("{key}:{uv}:{u}")).collect();
            Ok(s::HitPage { entries, continuation: None, complete: total <= take })
        })
    }
    fn place_counts<'a>(&'a self, collections: &'a [String]) -> s::Call<'a, Vec<(String, u64, u64, bool)>> {
        Box::pin(async move {
            let mut st = self.state.lock().await;
            let mut out = vec![];
            for c in collections.iter().take(64) {
                let Some(f) = self.folders.get(c) else { continue };
                let (_, exists, _) = st.wire.examine_state(&f.name).await?;
                let unseen = if exists == 0 { 0 } else { st.wire.search_uids("UID SEARCH UNSEEN").await?.len() as u64 };
                out.push((c.clone(), u64::from(exists), unseen, false));
            }
            // The next pull examines its own folder again.
            st.plan = None;
            Ok(out)
        })
    }
    fn reread<'a>(&'a self, entry: &'a str) -> s::Call<'a, Vec<s::Change>> {
        Box::pin(async move {
            let (folder, g, uid) = self.locate(entry)?;
            let mut st = self.state.lock().await;
            if st.wire.examine(&folder.name).await?.0 != g {
                return Err(Error::Gone);
            }
            let stream = entry.rsplitn(3, ':').nth(2).ok_or(Error::Protocol)?;
            let reply = st.wire.query(&format!("UID FETCH {uid} (UID FLAGS INTERNALDATE RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])")).await?;
            for d in reply.data {
                if let Data::Fetch { items, .. } = d
                    && mime::flags(items.as_ref()).is_some_and(|v| v.0 == uid)
                {
                    let mut c = vec![s::Change::RemoveEntry(entry.to_owned())];
                    c.extend(mime::header(self.authserv.as_deref(), &self.account, stream, g, items.as_ref())?);
                    return Ok(c);
                }
            }
            Err(Error::Gone)
        })
    }
    fn one_click_check<'a>(&'a self, entry: &'a str) -> s::Call<'a, Option<String>> {
        Box::pin(async move {
            let (folder, g, uid) = self.locate(entry)?;
            let mut st = self.state.lock().await;
            if st.wire.examine(&folder.name).await?.0 != g {
                return Err(Error::InvalidCheckpoint);
            }
            let mut raw: Vec<u8> = vec![];
            for d in st.wire.query(&format!("UID FETCH {uid} (UID BODY.PEEK[HEADER])")).await?.data {
                if let Data::Fetch { items, .. } = d
                    && mime::flags(items.as_ref()).is_none_or(|v| v.0 == uid)
                    && let Some(h) = items.as_ref().iter().find_map(|x| match x {
                        Item::BodyExt { section: Some(Section::Header(None)), data, .. } => data.0.as_ref().map(|v| v.as_ref().to_vec()),
                        _ => None,
                    })
                {
                    raw = h;
                }
            }
            drop(st);
            let fields = s::header_fields(&raw[..raw.len().min(256 * 1024)]);
            let pick = |name: &str| fields.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
            // The account's own server: an authserv-id under its registrable domain (a test
            // profile's loopback server: its own host name or localhost).
            let trusted = |id: &str| {
                self.authserv.as_deref().is_some_and(|mine| s::domain::registrable(id).as_deref() == Some(mine))
                    || (self.test && (id.eq_ignore_ascii_case(&self.host) || id.eq_ignore_ascii_case("localhost")))
            };
            Ok(s::domain::one_click_signed(&pick("DKIM-Signature"), &pick("Authentication-Results"), trusted))
        })
    }
    fn sent_elsewhere<'a>(&'a self, entries: &'a [String], mids: &'a [String], looks: &'a [s::SentLook], sent: &'a str) -> s::Call<'a, Option<(String, bool)>> {
        Box::pin(async move {
            // A copy still in its folder is still a draft: not sent from anywhere.
            for e in entries {
                let Ok((folder, g, uid)) = self.locate(e) else { continue };
                let mut st = self.state.lock().await;
                let (now, _) = st.wire.examine(&folder.name).await?;
                if now == g && !st.wire.search_uids(&format!("UID SEARCH UID {uid}")).await?.is_empty() {
                    return Ok(None);
                }
            }
            for m in mids {
                if let Some(found) = s::Source::find_mail(self, m, sent).await? {
                    return Ok(Some((found.entry, false)));
                }
            }
            // No Message-ID to go by: Sent since the copy's day, the same subject and recipients.
            let Some(f) = self.folders.get(sent) else { return Ok(None) };
            for l in looks {
                let clean = |v: &str| !v.is_empty() && !v.contains(['"', '\\', '\r', '\n']);
                if !clean(&l.subject) || l.to.is_empty() || !l.to.iter().all(|t| clean(t)) {
                    continue;
                }
                let day = imap_day(l.after_ms);
                let to: String = l.to.iter().map(|t| format!(" TO \"{t}\"")).collect();
                let mut st = self.state.lock().await;
                let (g, _) = st.wire.examine(&f.name).await?;
                if let Some(uid) = st.wire.search_uids(&format!("UID SEARCH SINCE {day} SUBJECT \"{}\"{to}", l.subject)).await?.into_iter().max() {
                    return Ok(Some((format!("{sent}:{g}:{uid}"), true)));
                }
            }
            Ok(None)
        })
    }
    fn probe(&self, r: s::ProbeRequest) -> s::Call<'_, s::Evidence> {
        Box::pin(async move {
            let mut st = self.state.lock().await;
            let mut changes = vec![];
            for t in r.targets {
                let (folder, generation, uid) = self.locate(&t.key)?;
                if st.wire.examine(&folder.name).await?.0 != generation {
                    return Err(Error::InvalidCheckpoint);
                }
                let facts = st
                    .wire
                    .query(&format!("UID FETCH {uid} (UID FLAGS)"))
                    .await?
                    .data
                    .into_iter()
                    .find_map(|d| match d {
                        Data::Fetch { items, .. } => {
                            mime::flags(items.as_ref()).filter(|x| x.0 == uid)
                        }
                        _ => None,
                    });
                let Some((_, unread, starred)) = facts else {
                    return Ok(s::Evidence::Absent);
                };
                changes.push(s::Change::Placements {
                    collections: vec![t.key.rsplitn(3, ':').nth(2).ok_or(Error::Protocol)?.into()],
                    entry: t.key,
                    unread,
                    starred,
                });
            }
            Ok(s::Evidence::Present(changes))
        })
    }
}
/// Whether `uid` is in a sequence set a server sent (`*` read as `high`, the largest here).
fn in_set(set: &SequenceSet, uid: u32, high: u32) -> bool {
    use imap_next::imap_types::sequence::{SeqOrUid, Sequence};
    let v = |x: &SeqOrUid| match x {
        SeqOrUid::Value(n) => n.get(),
        SeqOrUid::Asterisk => high,
    };
    set.0.as_ref().iter().any(|s| match s {
        Sequence::Single(a) => v(a) == uid,
        Sequence::Range(a, b) => (v(a).min(v(b))..=v(a).max(v(b))).contains(&uid),
    })
}

/// An IMAP SEARCH date ("26-Nov-2026") for a UTC time in milliseconds, the day before to allow
/// for the server's zone (round 11).
fn imap_day(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000) - 1;
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d:02}-{}-{y}", M[(m - 1).clamp(0, 11) as usize])
}
