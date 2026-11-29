//! Senders whose remote images always show: an address ("ann@x.com") or a whole domain
//! ("@x.com"), when it was added and from which account. Settings lists and removes them; the
//! reader asks per message (Header.images_allowed).
use crate::{Error, Result, Store};
use rusqlite::{OptionalExtension, params};
pub use inbox_api::mail::ImageSender;

/// "Ann <ANN@x.com>" or "ann@x.com" -> "ann@x.com"; "@X.com" or "x.com" -> "@x.com".
pub fn normalize(v: &str) -> Option<String> {
    let v = v.trim();
    let v = v.rsplit_once('<').map_or(v, |(_, r)| r.trim_end_matches('>')).trim().to_lowercase();
    if v.is_empty() || v.len() > 320 || v.contains(char::is_whitespace) {
        return None;
    }
    match v.split_once('@') {
        Some(("", d)) if d.contains('.') => Some(format!("@{d}")),
        Some((l, d)) if !l.is_empty() && d.contains('.') => Some(v),
        None if v.contains('.') => Some(format!("@{v}")),
        _ => None,
    }
}
impl Store {
    pub(crate) fn init_image_senders(&self) -> Result<()> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS image_sender(sender TEXT PRIMARY KEY,account TEXT,added_ms INTEGER NOT NULL) WITHOUT ROWID;")?;
        Ok(())
    }
    pub fn image_senders(&self) -> Result<Vec<ImageSender>> {
        Ok(self
            .db
            .prepare("SELECT sender,account,added_ms FROM image_sender ORDER BY added_ms DESC,sender")?
            .query_map([], |r| Ok(ImageSender { sender: r.get(0)?, account: r.get(1)?, added_ms: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Add (or put back, with its old time, to undo a removal).
    pub fn allow_images(&self, sender: &str, account: Option<&str>, added_ms: i64) -> Result<ImageSender> {
        let s = normalize(sender).ok_or(Error::Invalid("not an address or domain"))?;
        self.db.execute(
            "INSERT INTO image_sender VALUES(?1,?2,?3) ON CONFLICT(sender) DO UPDATE SET account=excluded.account,added_ms=excluded.added_ms",
            params![s, account, added_ms],
        )?;
        Ok(ImageSender { sender: s, account: account.map(str::to_owned), added_ms })
    }
    /// Remove; answers what was removed so it can be put back.
    pub fn forbid_images(&self, sender: &str) -> Result<Option<ImageSender>> {
        let s = normalize(sender).ok_or(Error::Invalid("not an address or domain"))?;
        let old = self
            .db
            .query_row("SELECT sender,account,added_ms FROM image_sender WHERE sender=?1", [&s], |r| Ok(ImageSender { sender: r.get(0)?, account: r.get(1)?, added_ms: r.get(2)? }))
            .optional()?;
        self.db.execute("DELETE FROM image_sender WHERE sender=?1", [&s])?;
        Ok(old)
    }
    /// Whether a sender's address (or its domain) is on the list.
    pub fn images_allowed(&self, address: Option<&str>) -> Result<bool> {
        let Some(a) = address.and_then(normalize).filter(|v| !v.starts_with('@')) else { return Ok(false) };
        let domain = format!("@{}", a.rsplit_once('@').map_or("", |(_, d)| d));
        Ok(self.db.prepare_cached("SELECT EXISTS(SELECT 1 FROM image_sender WHERE sender IN (?1,?2))")?.query_row([&a, &domain], |r| r.get(0))?)
    }
}
