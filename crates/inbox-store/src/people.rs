//! Local autocomplete. Index distinct correspondents, not message bodies or FTS documents.
use crate::{Error, Result, Store};
use inbox_source as s;
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};
pub use inbox_api::mail::PersonHit;
/// Lowercase with accents taken off: "Zoë Ünal" and "zoe unal", "Weber" and "wéb", a
/// decomposed "u" + U+0308 and a composed "ü" all fold alike (Latin letters; others stay).
pub fn fold(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars().flat_map(char::to_lowercase) {
        if ('\u{0300}'..='\u{036f}').contains(&c) {
            continue;
        }
        let base = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ĥ' | 'ħ' => "h",
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ĵ' => "j",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'œ' => "oe",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'ß' => "ss",
            'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ŵ' => "w",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'þ' => "th",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(base);
    }
    out
}
fn terms(name: &str, addr: &str) -> BTreeSet<String> {
    let n = name.to_lowercase();
    let a = addr.to_lowercase();
    let (fn_, fa) = (fold(name), fold(addr));
    n.split(|c: char| !c.is_alphanumeric())
        .chain(a.split(|c: char| !c.is_alphanumeric()))
        .chain(fn_.split(|c: char| !c.is_alphanumeric()))
        .chain(fa.split(|c: char| !c.is_alphanumeric()))
        .chain([n.as_str(), a.as_str(), fn_.as_str(), fa.as_str()])
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
/// Local parts of shared or role mailboxes: kept only once the person has written to them.
fn role_box(addr: &str) -> bool {
    let local = addr.split('@').next().unwrap_or("").split('+').next().unwrap_or("").to_ascii_lowercase();
    matches!(local.as_str(), "support" | "info" | "team" | "hello" | "help" | "contact" | "sales" | "billing" | "admin" | "office" | "news" | "updates" | "marketing" | "service" | "feedback" | "careers" | "jobs" | "press" | "hi" | "mail" | "accounts" | "receipts" | "orders" | "store" | "shop")
}
fn human(addr: &str) -> bool {
    let Some((local, domain)) = addr.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || domain.is_empty()
        || addr.len() > 254
        || addr.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let base = local
        .split('+')
        .next()
        .unwrap_or(local)
        .replace(['-', '_', '.'], "");
    !(base.starts_with("noreply")
        || base.starts_with("donotreply")
        || base.starts_with("bounces")
        || base.ends_with("listowner")
        || matches!(
            base.as_str(),
            "mailerdaemon"
                | "newsletter"
                | "newsletters"
                | "list"
                | "lists"
                | "notifications"
                | "announcements"
        )
        || domain.starts_with("lists."))
}
fn index(
    tx: &Transaction,
    a: &str,
    name: &str,
    addr: &str,
    date: i64,
    written: bool,
) -> Result<()> {
    let addr = addr.trim().to_lowercase();
    if !human(&addr) || own(tx, a, &addr)? {
        return Ok(());
    }
    // How often the person writes to them, by day, for "frequent in the last 90 days" (after
    // the correspondent row exists).
    let count = |tx: &Transaction| -> Result<()> {
        if written {
            tx.prepare("INSERT INTO correspondent_sent VALUES(?1,?2,?3,1) ON CONFLICT DO UPDATE SET n=n+1")?.execute(params![a, addr, date.div_euclid(86_400_000)])?;
        }
        Ok(())
    };
    let old = tx
        .prepare("SELECT name,last_ms,written FROM correspondent WHERE a=? AND address=?")?
        .query_row(params![a, addr], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })
        .optional()?;
    let meaningful = !name.is_empty()
        && !name.eq_ignore_ascii_case(&addr)
        && name.len() <= 512
        && !name.chars().any(char::is_control);
    let n = match &old {
        Some((old_name, t, _)) if !meaningful || (*t > date && old_name != &addr) => {
            old_name.as_str()
        }
        _ if meaningful => name,
        _ => &addr,
    };
    if old
        .as_ref()
        .is_some_and(|(v, t, w)| v == n && *t >= date && (*w || !written))
    {
        return count(tx);
    }
    tx.prepare("INSERT INTO correspondent VALUES(?1,?2,?3,?4,?5) ON CONFLICT(a,address) DO UPDATE SET name=excluded.name,last_ms=max(last_ms,excluded.last_ms),written=max(written,excluded.written)")?.execute(params![a,addr,n,date,written])?;
    count(tx)?;
    if old.as_ref().is_none_or(|(v, _, _)| v != n) {
        tx.prepare("DELETE FROM correspondent_term WHERE a=? AND address=?")?
            .execute(params![a, addr])?;
        let mut ins = tx.prepare("INSERT INTO correspondent_term VALUES(?1,?2,?3)")?;
        for term in terms(n, &addr) {
            ins.execute(params![a, addr, term])?;
        }
    }
    Ok(())
}
/// The person's own address on this account (its address, sign-in or a send-as identity).
fn own(tx: &Transaction, a: &str, addr: &str) -> Result<bool> {
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND endpoint=?2 COLLATE NOCASE)", params![a, addr], |r| r.get::<_, bool>(0))? {
        return Ok(true);
    }
    let imap: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='imap_accounts')", [], |r| r.get(0))?;
    if imap && tx.query_row("SELECT EXISTS(SELECT 1 FROM imap_accounts WHERE a=?1 AND username=?2 COLLATE NOCASE)", params![a, addr], |r| r.get::<_, bool>(0))? {
        return Ok(true);
    }
    let aliases: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='send_as')", [], |r| r.get(0))?;
    Ok(aliases && tx.query_row("SELECT EXISTS(SELECT 1 FROM send_as WHERE a=?1 AND address=?2 COLLATE NOCASE)", params![a, addr], |r| r.get(0))?)
}
fn hit(r: &rusqlite::Row) -> rusqlite::Result<PersonHit> {
    Ok(PersonHit {
        name: r.get(0)?,
        address: r.get(1)?,
        written_to: r.get(2)?,
        last_seen_ms: r.get(3)?,
        written_recently: r.get::<_, Option<i64>>(4).ok().flatten().unwrap_or(0) as u32,
    })
}
impl Store {
    pub(crate) fn init_people(&self) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS correspondent_sent(a TEXT,address TEXT,day INTEGER,n INTEGER NOT NULL,PRIMARY KEY(a,address,day),FOREIGN KEY(a,address) REFERENCES correspondent ON DELETE CASCADE) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS people_version(v INTEGER NOT NULL);")?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='correspondent')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            // Round 4: folded terms, written-to counts, the person's own addresses out. Rebuilt
            // once from the mail here (correspondents only; seconds at 100,000 messages).
            if tx.query_row("SELECT coalesce((SELECT max(v) FROM people_version),0)", [], |r| r.get::<_, i64>(0))? < 2 {
                tx.execute_batch("DELETE FROM correspondent_term; DELETE FROM correspondent_sent; DELETE FROM correspondent; DROP INDEX IF EXISTS correspondent_rank; DROP INDEX IF EXISTS correspondent_match; DROP TABLE correspondent_term; DROP TABLE correspondent_sent; DROP TABLE correspondent;")?;
                tx.commit()?;
                return self.init_people();
            }
            tx.commit()?;
            return Ok(());
        }
        tx.execute_batch("CREATE TABLE correspondent(a TEXT REFERENCES accounts(id) ON DELETE CASCADE,address TEXT,name TEXT NOT NULL,last_ms INTEGER NOT NULL,written INTEGER NOT NULL,PRIMARY KEY(a,address)) WITHOUT ROWID;
    CREATE INDEX correspondent_rank ON correspondent(a,written DESC,last_ms DESC,address);
    CREATE TABLE correspondent_term(a TEXT,address TEXT,term TEXT,PRIMARY KEY(a,address,term),FOREIGN KEY(a,address) REFERENCES correspondent ON DELETE CASCADE) WITHOUT ROWID;
    CREATE INDEX correspondent_match ON correspondent_term(a,term,address);
    CREATE TABLE IF NOT EXISTS correspondent_sent(a TEXT,address TEXT,day INTEGER,n INTEGER NOT NULL,PRIMARY KEY(a,address,day),FOREIGN KEY(a,address) REFERENCES correspondent ON DELETE CASCADE) WITHOUT ROWID;
    DELETE FROM people_version; INSERT INTO people_version VALUES(2);")?;
        let aliases = if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='send_as')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            " OR EXISTS(SELECT 1 FROM send_as s WHERE s.a=e.a AND s.address=e.endpoint COLLATE NOCASE)"
        } else {
            ""
        };
        // Messages the person wrote, one count per recipient per day.
        let sent_sql=format!("SELECT e.a,lower(r.endpoint),r.name,e.date_ms FROM recipients r JOIN entries e ON(e.a,e.id)=(r.a,r.entry) JOIN accounts ac ON ac.id=e.a WHERE r.endpoint IS NOT NULL AND (coalesce(ac.endpoint=e.endpoint COLLATE NOCASE,0){aliases} OR EXISTS(SELECT 1 FROM memberships m JOIN collections c ON(c.a,c.id)=(m.a,m.box) WHERE(m.a,m.entry)=(e.a,e.id) AND c.role='sent'))");
        let sql=format!("WITH facts(a,addr,name,t,w) AS (SELECT a,endpoint,author,date_ms,0 FROM entries WHERE endpoint IS NOT NULL UNION ALL SELECT e.a,r.endpoint,r.name,e.date_ms,coalesce(ac.endpoint=e.endpoint COLLATE NOCASE,0){aliases} OR EXISTS(SELECT 1 FROM memberships m JOIN collections c ON(c.a,c.id)=(m.a,m.box) WHERE(m.a,m.entry)=(e.a,e.id) AND c.role='sent') FROM recipients r JOIN entries e ON(e.a,e.id)=(r.a,r.entry) JOIN accounts ac ON ac.id=e.a WHERE r.endpoint IS NOT NULL)
    SELECT a,lower(addr),coalesce(substr(max(CASE WHEN lower(name)!=lower(addr) THEN printf('%020d',t)||name END),21),addr),max(t),max(w) FROM facts GROUP BY a,lower(addr)");
        {
            let mut stmt = tx.prepare(&sql)?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                index(
                    &tx,
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(2)?,
                    &r.get::<_, String>(1)?,
                    r.get(3)?,
                    r.get(4)?,
                )?;
            }
        }
        // index() counted one per correspondent above; replace with one per message written.
        tx.execute("DELETE FROM correspondent_sent", [])?;
        {
            let mut stmt = tx.prepare(&sent_sql)?;
            let mut rows = stmt.query([])?;
            let mut add = tx.prepare("INSERT INTO correspondent_sent SELECT ?1,?2,?3,1 WHERE EXISTS(SELECT 1 FROM correspondent WHERE a=?1 AND address=?2) ON CONFLICT DO UPDATE SET n=n+1")?;
            while let Some(r) = rows.next()? {
                let t: i64 = r.get(3)?;
                add.execute(params![r.get::<_, String>(0)?, r.get::<_, String>(1)?, t.div_euclid(86_400_000)])?;
            }
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='submission')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            let mut stmt=tx.prepare("SELECT a,due,v.value FROM submission,json_each(draft,'$.fields.bcc') v WHERE state='accepted'")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let recipient: String = r.get(2)?;
                if let Some((name, addr)) = inbox_mail::actor(&recipient) {
                    index(&tx, &r.get::<_, String>(0)?, &name, &addr, r.get(1)?, true)?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// The addresses this account writes to most, most first.
    pub fn most_written(&self, a: &str, n: usize) -> Result<Vec<String>> {
        Ok(self.db.prepare("SELECT lower(address) FROM correspondent WHERE a=?1 AND written>0 ORDER BY written DESC,last_ms DESC LIMIT ?2")?.query_map(params![a, n as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }
    pub fn people(
        &self,
        account: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<PersonHit>> {
        if query.len() > 512 {
            return Err(Error::Invalid("recipient query too long"));
        }
        let q = query.trim().to_lowercase();
        let limit = limit.clamp(1, 32);
        let accounts = if let Some(a) = account {
            vec![a.to_owned()]
        } else {
            self.db.prepare("SELECT id FROM accounts WHERE kind!='synthetic' OR NOT EXISTS(SELECT 1 FROM accounts WHERE kind!='synthetic')")?.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let fq = fold(&q);
        let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64).div_euclid(86_400_000);
        let mut all = BTreeMap::new();
        for a in accounts {
            let freq = "(SELECT coalesce(sum(n),0) FROM correspondent_sent s WHERE (s.a,s.address)=(p.a,p.address) AND s.day>=?9)";
            let mut v=self.db.prepare(&format!("SELECT p.name,p.address,p.written,p.last_ms,{freq} FROM correspondent p WHERE p.a=?1 ORDER BY p.written DESC,p.last_ms DESC,p.address LIMIT ?2"))?.query_map(params![a,if q.is_empty(){limit*4}else{64},0,0,0,0,0,0,today-90],hit)?.collect::<rusqlite::Result<Vec<_>>>()?;
            if !q.is_empty() {
                let more = v.len() == 64;
                v.retain(|p| terms(&p.name, &p.address).iter().any(|t| t.starts_with(&q) || t.starts_with(&fq)));
                if more && v.len() < limit * 2 {
                    v=self.db.prepare(&format!("SELECT DISTINCT p.name,p.address,p.written,p.last_ms,{freq} FROM correspondent_term t INDEXED BY correspondent_match CROSS JOIN correspondent p ON (p.a,p.address)=(t.a,t.address) WHERE t.a=?1 AND (t.term>=?2 AND t.term<?3 OR t.term>=?4 AND t.term<?5) ORDER BY p.written DESC,p.last_ms DESC,p.address LIMIT ?6"))?.query_map(params![a,q,format!("{q}\u{10ffff}"),fq,format!("{fq}\u{10ffff}"),limit*4,0,0,today-90],hit)?.collect::<rusqlite::Result<_>>()?;
                }
            }
            // Someone only ever heard from, through a list or a bulk sender or a role mailbox:
            // left out until the person writes to them.
            // Evidence: List-Id, List-Unsubscribe, Precedence or Feedback-ID on their mail, or Gmail
            // filing it under Promotions. (Updates, Social and Forums hold people's own mail too:
            // round 6 offers those who wrote in, below the people written to.)
            v.retain(|p| p.written_to || !(role_box(&p.address) || self.db.query_row("SELECT EXISTS(SELECT 1 FROM entries e JOIN mail_signals s ON (s.a,s.entry)=(e.a,e.id) WHERE e.a=?1 AND e.endpoint=?2 COLLATE NOCASE AND s.bits&46) OR EXISTS(SELECT 1 FROM entries e JOIN memberships m ON (m.a,m.entry)=(e.a,e.id) WHERE e.a=?1 AND e.endpoint=?2 COLLATE NOCASE AND m.box=?1||':g:l:CATEGORY_PROMOTIONS')", params![a, p.address], |r| r.get::<_, bool>(0)).unwrap_or(false)));
            for p in v.into_iter().take(limit) {
                let best = all.entry(p.address.clone()).or_insert_with(|| p.clone());
                if (p.written_to, p.written_recently, p.last_seen_ms) > (best.written_to, best.written_recently, best.last_seen_ms) {
                    *best = p
                }
            }
        }
        let mut hits = all.into_values().collect::<Vec<_>>();
        hits.sort_by(|a, b| {
            b.written_to
                .cmp(&a.written_to)
                .then(b.written_recently.cmp(&a.written_recently))
                .then(b.last_seen_ms.cmp(&a.last_seen_ms))
                .then(a.address.cmp(&b.address))
        });
        hits.truncate(limit);
        Ok(hits)
    }
}
pub(super) fn observe(tx: &Transaction, a: &str, m: &s::Entry) -> Result<()> {
    let sender = m.author.endpoint.as_deref().unwrap_or("");
    index(tx, a, &m.author.name, sender, m.date_ms, false)?;
    // Sent placement also recognizes mail sent under an alias before identity discovery.
    let (own, google): (Option<String>, bool) = tx.query_row(
        "SELECT endpoint,kind='google' FROM accounts WHERE id=?",
        [a],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut written = own
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case(sender));
    if google && !written {
        written = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM send_as WHERE a=? AND address=? COLLATE NOCASE)",
            params![a, sender],
            |r| r.get(0),
        )?;
    }
    if !written {
        written=tx.prepare("SELECT EXISTS(SELECT 1 FROM memberships m JOIN collections c ON(c.a,c.id)=(m.a,m.box) WHERE m.a=? AND m.entry=? AND c.role='sent')")?.query_row(params![a,m.key],|r|r.get(0))?;
    }
    for p in m.to.iter().chain(&m.cc) {
        if let Some(addr) = &p.endpoint {
            index(tx, a, &p.name, addr, m.date_ms, written)?
        }
    }
    Ok(())
}
pub(super) fn blind(tx: &Transaction, a: &str, recipients: &[String], at: i64) -> Result<()> {
    for r in recipients {
        if let Some((n, addr)) = inbox_mail::actor(r) {
            index(tx, a, &n, &addr, at, true)?
        }
    }
    Ok(())
}
