//! How to add an address: which provider, how to sign in, and the IMAP and SMTP servers. Known
//! providers by domain first, then the provider's autoconfig and Thunderbird's database
//! (https only), then DNS (MX names the provider; SRV per RFC 6186/8314), then guesses. All of
//! it within two seconds; what isn't known by then is left out and `complete` is false.
//! Tests set INBOX_TEST_DISCOVERY to a JSON file of recorded answers: no live lookups at all.
use std::collections::BTreeMap;
use std::time::Duration;
pub use inbox_api::provider::{AppPassword, Discovery, DiscoverySource, ProviderKind, Security, ServerSetting, SignIn, UsernameForm};


struct Known {
    name: &'static str,
    kind: ProviderKind,
    imap: Option<(&'static str, u16, Security)>,
    smtp: Option<(&'static str, u16, Security)>,
    user: UsernameForm,
    app: Option<(&'static str, bool)>,
    reason: Option<&'static str>,
}
fn known(domain: &str) -> Option<Known> {
    use ProviderKind::*;
    use Security::*;
    let k = |name, imap, smtp, user, app| Some(Known { name, kind: Imap, imap: Some(imap), smtp: Some(smtp), user, app, reason: None });
    match domain {
        "gmail.com" | "googlemail.com" => Some(Known { name: "Gmail", kind: Google, imap: None, smtp: None, user: UsernameForm::Address, app: None, reason: None }),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "outlook.co.uk" | "hotmail.co.uk" | "live.co.uk" => {
            Some(Known { name: "Outlook.com", kind: Microsoft, imap: None, smtp: None, user: UsernameForm::Address, app: None, reason: None })
        }
        "icloud.com" | "me.com" | "mac.com" => k("iCloud Mail", ("imap.mail.me.com", 993, Implicit), ("smtp.mail.me.com", 587, Starttls), UsernameForm::Address, Some(("https://account.apple.com/account/manage/section/security", false))),
        "yahoo.com" | "ymail.com" | "rocketmail.com" | "yahoo.co.uk" | "yahoo.fr" | "yahoo.de" | "yahoo.co.jp" => k("Yahoo Mail", ("imap.mail.yahoo.com", 993, Implicit), ("smtp.mail.yahoo.com", 465, Implicit), UsernameForm::Address, Some(("https://login.yahoo.com/account/security", false))),
        "aol.com" => k("AOL Mail", ("imap.aol.com", 993, Implicit), ("smtp.aol.com", 465, Implicit), UsernameForm::Address, Some(("https://login.aol.com/account/security", false))),
        "fastmail.com" | "fastmail.fm" => k("Fastmail", ("imap.fastmail.com", 993, Implicit), ("smtp.fastmail.com", 465, Implicit), UsernameForm::Address, Some(("https://app.fastmail.com/settings/security/apps", false))),
        "zoho.com" | "zohomail.com" => k("Zoho Mail", ("imap.zoho.com", 993, Implicit), ("smtp.zoho.com", 465, Implicit), UsernameForm::Address, Some(("https://accounts.zoho.com/home#security/app_password", true))),
        "gmx.com" | "gmx.us" => k("GMX", ("imap.gmx.com", 993, Implicit), ("mail.gmx.com", 587, Starttls), UsernameForm::Address, Some(("https://www.gmx.com/mail/settings/", true))),
        "gmx.net" | "gmx.de" | "gmx.at" | "gmx.ch" => k("GMX", ("imap.gmx.net", 993, Implicit), ("mail.gmx.net", 587, Starttls), UsernameForm::Address, Some(("https://www.gmx.net/mail/settings/", true))),
        "yandex.com" | "yandex.ru" | "ya.ru" => k("Yandex Mail", ("imap.yandex.com", 993, Implicit), ("smtp.yandex.com", 465, Implicit), UsernameForm::Address, Some(("https://id.yandex.com/security/app-passwords", false))),
        "mail.ru" | "inbox.ru" | "list.ru" | "bk.ru" => k("Mail.ru", ("imap.mail.ru", 993, Implicit), ("smtp.mail.ru", 465, Implicit), UsernameForm::Address, Some(("https://id.mail.ru/security", false))),
        "proton.me" | "protonmail.com" | "pm.me" | "protonmail.ch" => Some(Known { name: "Proton Mail", kind: Unknown, imap: None, smtp: None, user: UsernameForm::Address, app: None, reason: Some("bridgeRequired") }),
        _ => None,
    }
}
/// The provider an MX host belongs to (custom domains hosted by a known provider).
fn by_mx(host: &str) -> Option<&'static str> {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let ends = |s: &str| h == s || h.ends_with(&format!(".{s}"));
    if ends("google.com") || ends("googlemail.com") {
        Some("gmail.com")
    } else if ends("mail.protection.outlook.com") || ends("outlook.com") {
        Some("outlook.com")
    } else if ends("mail.icloud.com") || ends("icloud.com") {
        Some("icloud.com")
    } else if ends("messagingengine.com") {
        Some("fastmail.com")
    } else if ends("zoho.com") || ends("zoho.eu") {
        Some("zoho.com")
    } else if ends("yahoodns.net") {
        Some("yahoo.com")
    } else if ends("protonmail.ch") {
        Some("proton.me")
    } else {
        None
    }
}

/// Recorded answers for tests: {"dns": {"MX d": ["host"], "SRV _imaps._tcp.d": [[prio, weight, port, "target"]]},
/// "http": {"url": "body"}, "delay_ms": N, "offline": bool}.
#[derive(Default, serde::Deserialize)]
struct Recorded {
    #[serde(default)]
    dns: BTreeMap<String, Vec<serde_json::Value>>,
    #[serde(default)]
    http: BTreeMap<String, String>,
    #[serde(default)]
    delay_ms: u64,
    #[serde(default)]
    offline: bool,
}
fn recorded() -> Option<Recorded> {
    let p = inbox_source::lab_var_os!("INBOX_TEST_DISCOVERY")?;
    Some(serde_json::from_slice(&std::fs::read(p).ok()?).unwrap_or_default())
}
#[derive(Debug, PartialEq, Eq)]
enum Fail {
    Network,
    Missing,
}
async fn lookup_mx(rec: &Option<Recorded>, domain: &str) -> Result<Vec<String>, Fail> {
    if let Some(r) = rec {
        tokio::time::sleep(Duration::from_millis(r.delay_ms)).await;
        if r.offline {
            return Err(Fail::Network);
        }
        return r.dns.get(&format!("MX {domain}")).map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).ok_or(Fail::Missing);
    }
    let rr = dns::query(domain, 15).await?;
    let mut v: Vec<(u16, String)> = rr.into_iter().filter_map(|r| match r {
        dns::Record::Mx(p, h) => Some((p, h)),
        _ => None,
    }).collect();
    v.sort();
    if v.is_empty() {
        return Err(Fail::Missing);
    }
    Ok(v.into_iter().map(|(_, h)| h).collect())
}
async fn lookup_srv(rec: &Option<Recorded>, name: &str) -> Result<Vec<(u16, u16, String)>, Fail> {
    if let Some(r) = rec {
        tokio::time::sleep(Duration::from_millis(r.delay_ms)).await;
        if r.offline {
            return Err(Fail::Network);
        }
        let v = r.dns.get(&format!("SRV {name}")).ok_or(Fail::Missing)?;
        return Ok(v.iter().filter_map(|x| Some((x[0].as_u64()? as u16, x[2].as_u64()? as u16, x[3].as_str()?.to_owned()))).collect());
    }
    let rr = dns::query(name, 33).await?;
    let mut v: Vec<(u16, std::cmp::Reverse<u16>, u16, String)> = rr.into_iter().filter_map(|r| match r {
        // RFC 2782: a target of "." means the service isn't offered.
        dns::Record::Srv(p, w, port, t) if t != "." && !t.is_empty() && port != 0 => Some((p, std::cmp::Reverse(w), port, t)),
        _ => None,
    }).collect();
    // Lowest priority first, then the heaviest weight.
    v.sort();
    if v.is_empty() {
        return Err(Fail::Missing);
    }
    Ok(v.into_iter().map(|(p, _, port, t)| (p, port, t)).collect())
}
async fn fetch(rec: &Option<Recorded>, url: &str, public: bool) -> Result<String, Fail> {
    if let Some(r) = rec {
        tokio::time::sleep(Duration::from_millis(r.delay_ms)).await;
        if r.offline {
            return Err(Fail::Network);
        }
        return r.http.get(url).cloned().ok_or(Fail::Missing);
    }
    if public && !inbox_domain::public_target(url) {
        return Err(Fail::Missing);
    }
    use rustls_platform_verifier::BuilderVerifierExt;
    let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| Fail::Network)?
        .with_platform_verifier()
        .map_err(|_| Fail::Network)?
        .with_no_client_auth();
    let mut builder = reqwest::Client::builder();
    if public {
        builder = builder.dns_resolver(std::sync::Arc::new(crate::http::PublicOnly)).no_proxy();
    }
    let client = builder
        .use_preconfigured_tls(tls)
        // https only, a few redirects, all https.
        .redirect(reqwest::redirect::Policy::custom(move |a| if a.previous().len() >= 3 || a.url().scheme() != "https" || public && !inbox_domain::public_target(a.url().as_str()) { a.stop() } else { a.follow() }))
        .connect_timeout(Duration::from_millis(1500))
        .timeout(Duration::from_millis(1800))
        .build()
        .map_err(|_| Fail::Network)?;
    let r = client.get(url).send().await.map_err(|e| if e.is_connect() || e.is_timeout() { Fail::Network } else { Fail::Missing })?;
    if !r.status().is_success() {
        return Err(Fail::Missing);
    }
    let b = crate::http::bytes(r, 256 * 1024).await.map_err(|_| Fail::Missing)?;
    String::from_utf8(b).map_err(|_| Fail::Missing)
}

/// Thunderbird's autoconfig (config-v1.1.xml): the provider's name, IMAP and SMTP servers.
fn parse_autoconfig(xml: &str) -> Option<(Option<String>, Vec<ServerSetting>, Vec<ServerSetting>)> {
    fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
        let open = s.find(&format!("<{name}"))?;
        let start = open + s[open..].find('>')? + 1;
        let end = start + s[start..].find(&format!("</{name}>"))?;
        Some(s[start..end].trim())
    }
    fn blocks<'a>(s: &'a str, name: &str, kind: &str) -> Vec<&'a str> {
        let mut out = vec![];
        let mut rest = s;
        while let Some(i) = rest.find(&format!("<{name}")) {
            let head_end = match rest[i..].find('>') { Some(e) => i + e, None => break };
            let head = &rest[i..head_end];
            let close = format!("</{name}>");
            let Some(end) = rest[head_end..].find(&close) else { break };
            if head.contains(&format!("type=\"{kind}\"")) {
                out.push(&rest[head_end + 1..head_end + end]);
            }
            rest = &rest[head_end + end + close.len()..];
        }
        out
    }
    fn setting(b: &str) -> Option<ServerSetting> {
        let host = tag(b, "hostname")?.to_ascii_lowercase();
        if host.is_empty() || host.contains(['/', ' ', '%']) {
            return None;
        }
        let port: u16 = tag(b, "port")?.parse().ok()?;
        let security = match tag(b, "socketType")?.to_ascii_uppercase().as_str() {
            "SSL" | "TLS" => Security::Implicit,
            "STARTTLS" => Security::Starttls,
            _ => return None, // never plain
        };
        let username = match tag(b, "username").unwrap_or("%EMAILADDRESS%") {
            "%EMAILADDRESS%" => UsernameForm::Address,
            "%EMAILLOCALPART%" => UsernameForm::LocalPart,
            v => UsernameForm::Literal(v.to_owned()),
        };
        Some(ServerSetting { host, port, security, username })
    }
    if !xml.contains("<clientConfig") {
        return None;
    }
    let name = tag(xml, "displayName").map(|v| v.chars().filter(|c| !c.is_control()).take(80).collect());
    let imap: Vec<_> = blocks(xml, "incomingServer", "imap").into_iter().filter_map(setting).collect();
    let smtp: Vec<_> = blocks(xml, "outgoingServer", "smtp").into_iter().filter_map(setting).collect();
    (!imap.is_empty()).then_some((name, imap, smtp))
}

fn from_known(address: &str, k: Known, source: DiscoverySource) -> Discovery {
    let set = |s: Option<(&str, u16, Security)>| s.map(|(h, p, sec)| vec![ServerSetting { host: h.into(), port: p, security: sec, username: k.user.clone() }]).unwrap_or_default();
    Discovery {
        address: address.into(),
        provider: k.kind,
        provider_name: Some(k.name.into()),
        sign_in: match k.kind {
            ProviderKind::Google => SignIn::Google,
            ProviderKind::Microsoft => SignIn::Microsoft,
            _ => SignIn::Password { app_password: k.app.map(|(page, two)| AppPassword { provider: k.name.into(), page: page.into(), needs_two_factor: two }) },
        },
        imap: set(k.imap),
        smtp: set(k.smtp),
        source,
        complete: true,
        reason: k.reason,
    }
}

/// What can be said with no network: a known provider by domain, else Unknown.
pub fn offline(address: &str) -> Discovery {
    let address = address.trim().to_owned();
    let domain = address.rsplit_once('@').map(|(_, d)| d.trim_end_matches('.').to_ascii_lowercase()).unwrap_or_default();
    match known(&domain) {
        Some(k) => from_known(&address, k, DiscoverySource::KnownProvider),
        None => Discovery { address, provider: ProviderKind::Unknown, provider_name: None, sign_in: SignIn::Password { app_password: None }, imap: vec![], smtp: vec![], source: DiscoverySource::Guess, complete: false, reason: Some("offline") },
    }
}
/// Discover an address's provider and settings, within two seconds. `public`: another device
/// asks, and only public addresses are asked for its autoconfig.
#[allow(clippy::type_complexity, reason = "a DNS lookup's result under a timeout, read in one closure")]
pub async fn discover(address: &str, public: bool) -> Discovery {
    let address = address.trim().to_owned();
    let domain = match address.rsplit_once('@') {
        Some((l, d)) if !l.is_empty() && d.contains('.') && !d.contains(['/', ' ', ':']) => d.trim_end_matches('.').to_ascii_lowercase(),
        _ => {
            return Discovery { address, provider: ProviderKind::Unknown, provider_name: None, sign_in: SignIn::Password { app_password: None }, imap: vec![], smtp: vec![], source: DiscoverySource::Guess, complete: true, reason: Some("invalidAddress") };
        }
    };
    if let Some(k) = known(&domain) {
        return from_known(&address, k, DiscoverySource::KnownProvider);
    }
    let rec = recorded();
    let budget = Duration::from_millis(1900);
    let enc = url::form_urlencoded::byte_serialize(domain.as_bytes()).collect::<String>();
    let urls = [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml?emailaddress={}", url::form_urlencoded::byte_serialize(address.as_bytes()).collect::<String>()),
        format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{enc}"),
    ];
    let names = [format!("_imaps._tcp.{domain}"), format!("_imap._tcp.{domain}"), format!("_submissions._tcp.{domain}"), format!("_submission._tcp.{domain}")];
    let (own, wellknown, ispdb, mx, imaps, imap, subs, sub) = tokio::join!(
        tokio::time::timeout(budget, fetch(&rec, &urls[0], public)),
        tokio::time::timeout(budget, fetch(&rec, &urls[1], public)),
        tokio::time::timeout(budget, fetch(&rec, &urls[2], public)),
        tokio::time::timeout(budget, lookup_mx(&rec, &domain)),
        tokio::time::timeout(budget, lookup_srv(&rec, &names[0])),
        tokio::time::timeout(budget, lookup_srv(&rec, &names[1])),
        tokio::time::timeout(budget, lookup_srv(&rec, &names[2])),
        tokio::time::timeout(budget, lookup_srv(&rec, &names[3])),
    );
    // How the lookups ended: any answer, network trouble, or out of time.
    fn ended<T>(r: &Result<Result<T, Fail>, tokio::time::error::Elapsed>) -> u8 {
        match r {
            Err(_) => 2,
            Ok(Err(Fail::Network)) => 1,
            _ => 0,
        }
    }
    let states = [ended(&own), ended(&wellknown), ended(&ispdb), ended(&mx), ended(&imaps), ended(&imap), ended(&subs), ended(&sub)];
    let timed_out = states.contains(&2);
    let network = states.iter().filter(|s| **s == 1).count();
    let tried = states.len();
    let offline = network == tried;
    let mut d = Discovery { address: address.clone(), provider: ProviderKind::Imap, provider_name: None, sign_in: SignIn::Password { app_password: None }, imap: vec![], smtp: vec![], source: DiscoverySource::Guess, complete: !timed_out && !offline, reason: if offline { Some("offline") } else if timed_out { Some("timeout") } else { None } };
    // MX at a known provider decides who it is (Google Workspace, Microsoft 365, iCloud custom domains, ...).
    if let Ok(Ok(hosts)) = &mx
        && let Some(k) = hosts.iter().find_map(|h| by_mx(h)).and_then(known)
    {
        let mut out = from_known(&address, k, DiscoverySource::Mx);
        // A domain of its own at Google or Microsoft is their business service.
        out.provider_name = match out.provider {
            ProviderKind::Google => Some("Google Workspace".into()),
            ProviderKind::Microsoft => Some("Microsoft 365".into()),
            _ => out.provider_name,
        };
        return out;
    }
    // Autoconfig: the provider's own, then the central database.
    for r in [&own, &wellknown, &ispdb] {
        if let Ok(Ok(xml)) = r
            && let Some((name, im, sm)) = parse_autoconfig(xml)
        {
            d.provider_name = name;
            d.imap = im;
            d.smtp = sm;
            d.source = DiscoverySource::Autoconfig;
            return d;
        }
    }
    // SRV (RFC 6186, RFC 8314): implicit TLS first.
    let srv = |r: &Result<Result<Vec<(u16, u16, String)>, Fail>, tokio::time::error::Elapsed>, sec: Security| -> Vec<ServerSetting> {
        match r {
            Ok(Ok(v)) => v.iter().map(|(_, port, host)| ServerSetting { host: host.trim_end_matches('.').to_ascii_lowercase(), port: *port, security: sec, username: UsernameForm::Address }).collect(),
            _ => vec![],
        }
    };
    let mut im = srv(&imaps, Security::Implicit);
    im.extend(srv(&imap, Security::Starttls));
    let mut sm = srv(&subs, Security::Implicit);
    sm.extend(srv(&sub, Security::Starttls));
    if !im.is_empty() {
        d.imap = im;
        d.smtp = sm;
        d.source = DiscoverySource::Srv;
        return d;
    }
    if offline {
        d.provider = ProviderKind::Unknown;
        return d;
    }
    // Guesses (marked so): the app tests them before using them.
    for h in [format!("imap.{domain}"), format!("mail.{domain}")] {
        d.imap.push(ServerSetting { host: h, port: 993, security: Security::Implicit, username: UsernameForm::Address });
    }
    for (h, p, s) in [(format!("smtp.{domain}"), 465, Security::Implicit), (format!("smtp.{domain}"), 587, Security::Starttls), (format!("mail.{domain}"), 465, Security::Implicit)] {
        d.smtp.push(ServerSetting { host: h, port: p, security: s, username: UsernameForm::Address });
    }
    if d.reason.is_none() {
        d.reason = Some("notFound");
    }
    d
}

/// A small DNS client: one question over UDP to the system's resolver, MX and SRV answers.
mod dns {
    use super::Fail;
    use std::time::Duration;
    pub enum Record {
        Mx(u16, String),
        Srv(u16, u16, u16, String),
        Other,
    }
    fn resolver() -> Option<std::net::SocketAddr> {
        let conf = std::fs::read_to_string("/etc/resolv.conf").ok()?;
        conf.lines().filter_map(|l| l.trim().strip_prefix("nameserver")).filter_map(|v| v.trim().parse::<std::net::IpAddr>().ok()).map(|ip| std::net::SocketAddr::new(ip, 53)).next()
    }
    fn name(buf: &[u8], mut at: usize) -> Option<(String, usize)> {
        let mut out = String::new();
        let mut end = None;
        for _ in 0..64 {
            let len = *buf.get(at)? as usize;
            if len == 0 {
                return Some((if out.is_empty() { ".".into() } else { out }, end.unwrap_or(at + 1)));
            }
            if len & 0xC0 == 0xC0 {
                let ptr = ((len & 0x3F) << 8) | *buf.get(at + 1)? as usize;
                end.get_or_insert(at + 2);
                at = ptr;
                continue;
            }
            let label = buf.get(at + 1..at + 1 + len)?;
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(&String::from_utf8_lossy(label).to_ascii_lowercase());
            at += 1 + len;
        }
        None
    }
    pub async fn query(domain: &str, qtype: u16) -> Result<Vec<Record>, Fail> {
        let server = resolver().ok_or(Fail::Network)?;
        let id: u16 = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()) & 0xFFFF) as u16;
        let mut q = vec![(id >> 8) as u8, id as u8, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in domain.trim_end_matches('.').split('.') {
            if label.is_empty() || label.len() > 63 {
                return Err(Fail::Missing);
            }
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.extend_from_slice(&[0, (qtype >> 8) as u8, qtype as u8, 0, 1]);
        let bind: std::net::SocketAddr = if server.is_ipv6() { "[::]:0".parse().map_err(|_| Fail::Network)? } else { "0.0.0.0:0".parse().map_err(|_| Fail::Network)? };
        let sock = tokio::net::UdpSocket::bind(bind).await.map_err(|_| Fail::Network)?;
        sock.connect(server).await.map_err(|_| Fail::Network)?;
        sock.send(&q).await.map_err(|_| Fail::Network)?;
        let mut buf = vec![0u8; 4096];
        let n = tokio::time::timeout(Duration::from_millis(1500), sock.recv(&mut buf)).await.map_err(|_| Fail::Network)?.map_err(|_| Fail::Network)?;
        let buf = &buf[..n];
        if buf.len() < 12 || buf[0..2] != q[0..2] {
            return Err(Fail::Network);
        }
        let rcode = buf[3] & 0x0F;
        if rcode == 3 {
            return Err(Fail::Missing); // NXDOMAIN
        }
        if rcode != 0 {
            return Err(Fail::Network);
        }
        let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
        let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
        let mut at = 12;
        for _ in 0..qd {
            at = name(buf, at).ok_or(Fail::Network)?.1 + 4;
        }
        let mut out = vec![];
        for _ in 0..an.min(64) {
            let (_, next) = name(buf, at).ok_or(Fail::Network)?;
            let h = buf.get(next..next + 10).ok_or(Fail::Network)?;
            let ty = u16::from_be_bytes([h[0], h[1]]);
            let len = u16::from_be_bytes([h[8], h[9]]) as usize;
            let rdata = next + 10;
            buf.get(rdata..rdata + len).ok_or(Fail::Network)?;
            out.push(match ty {
                15 if len >= 3 => Record::Mx(u16::from_be_bytes([buf[rdata], buf[rdata + 1]]), name(buf, rdata + 2).ok_or(Fail::Network)?.0),
                33 if len >= 7 => Record::Srv(
                    u16::from_be_bytes([buf[rdata], buf[rdata + 1]]),
                    u16::from_be_bytes([buf[rdata + 2], buf[rdata + 3]]),
                    u16::from_be_bytes([buf[rdata + 4], buf[rdata + 5]]),
                    name(buf, rdata + 6).ok_or(Fail::Network)?.0,
                ),
                _ => Record::Other,
            });
            at = rdata + len;
        }
        Ok(out)
    }
}
