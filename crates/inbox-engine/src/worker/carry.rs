//! Portable draft and attachment ids are data; only locally generated blob names reach disk.
use super::*;
use inbox_store::blobs;

impl Worker {
    fn carried_origin(
        &self,
        account: &str,
        mode: ComposeMode,
        parent: Option<&str>,
        from: Option<&str>,
        id: &str,
    ) -> Result<Draft> {
        uuid::Uuid::parse_str(id).map_err(|_| Fault::Invalid)?;
        let owners = self.store.own_addresses(account)?;
        let origin = parent
            .map(|p| self.store.origin(account, p))
            .transpose()?
            .flatten();
        let primary = self.store.identity(account).ok().map(|v| v.1);
        let addressed = origin
            .as_ref()
            .map(|o| {
                inbox_mail::arrived_at(
                    &owners,
                    primary.as_deref(),
                    &o.delivery_addresses,
                    &o.to,
                    &o.cc,
                )
                .into_iter()
                .chain(o.to.iter().cloned())
                .chain(o.cc.iter().cloned())
                .chain(o.delivery_addresses.iter().cloned())
                .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let selected = self.store.select_from(account, from, &addressed)?;
        let offset = origin
            .as_ref()
            .and_then(|o| o.date_ms)
            .map_or(0, |at| inbox_core::LocalClock::system(at).offset_s);
        let mut d = inbox_mail::make_draft_at(account, &owners, mode, origin, offset)
            .ok_or(Fault::Invalid)?;
        d.id = id.to_owned();
        d.from = Some(selected.address);
        Ok(d)
    }
    #[allow(clippy::too_many_arguments, reason = "the command's fields")]
    pub(super) fn put_draft(
        &mut self,
        id: &str,
        account: &str,
        mode: ComposeMode,
        parent: Option<&str>,
        from: Option<&str>,
        revision: i64,
        mut fields: DraftFields,
        quote: String,
    ) -> Result<Draft> {
        uuid::Uuid::parse_str(id).map_err(|_| Fault::Invalid)?;
        if revision < 1 || !inbox_mail::fields_fit(&fields) || quote.len() > 2 * 1024 * 1024 {
            return Err(Fault::Invalid);
        }
        let mut d = match self.store.carried_draft(id)? {
            Some(d) if d.account != account || d.mode != mode => return Err(Fault::Stale),
            Some(d) if d.revision > revision => return Ok(d),
            Some(d) => d,
            None => self.carried_origin(account, mode, parent, from, id)?,
        };
        if let Some(addr) = from {
            d.from = Some(self.store.select_from(account, Some(addr), &[])?.address);
        }
        inbox_mail::normalize_recipients(&mut fields);
        d.set_parts(fields, quote);
        if !inbox_mail::fields_fit(&d.fields) {
            return Err(Fault::Invalid);
        }
        d.revision = revision;
        let stored = self.store.put_carried_draft(&d)?;
        self.changed(vec![account.into()], vec![], true, false, false, false)?;
        Ok(stored)
    }
    pub(super) fn begin_draft_as(
        &mut self,
        request: u64,
        id: &str,
        account: &str,
        mode: ComposeMode,
        parent: Option<&str>,
        from: Option<&str>,
    ) -> Result<()> {
        uuid::Uuid::parse_str(id).map_err(|_| Fault::Invalid)?;
        let draft = if let Some(d) = self.store.carried_draft(id)? {
            if d.account != account || d.mode != mode {
                return Err(Fault::Stale);
            }
            d
        } else {
            if let Some(p) = parent
                && !self.store.has_compose_headers(account, p)?
            {
                return Err(Fault::Stale);
            }
            let d = self.carried_origin(account, mode, parent, from, id)?;
            self.store.save_new_draft(&d)?;
            if let (ComposeMode::Forward, Some(parent)) = (mode, parent) {
                self.forward_files(d, account, parent)?
            } else {
                d
            }
        };
        self.reply(request, Ok(Answer::Draft(draft)));
        Ok(())
    }
    pub(super) fn attach_bytes_as(
        &mut self,
        request: u64,
        file: &str,
        draft: &str,
        name: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<()> {
        uuid::Uuid::parse_str(file).map_err(|_| Fault::Invalid)?;
        let d = self.store.draft(draft)?;
        if let Some(att) = d.attachments.iter().find(|att| att.id == file) {
            self.reply(
                request,
                Ok(Answer::Attached {
                    attachment: att.clone(),
                    draft: d,
                }),
            );
            return Ok(());
        }
        if name.trim().is_empty()
            || name.len() > 1024
            || !mime.contains('/')
            || mime.contains(['\r', '\n', ';'])
            || bytes.len() as u64 > blobs::FILE_LIMIT
            || d.attachments.len() >= blobs::FILES_PER_DRAFT
        {
            return Err(Fault::Invalid);
        }
        self.space_ok()?;
        let taken = blobs::take(
            &self.dir,
            bytes.as_slice(),
            Some(bytes.len() as u64),
            outfiles::sha(),
        )?;
        let mut att = outfiles::row(
            &name,
            mime,
            taken.blob,
            taken.size,
            inbox_mail::AttachState::Ready,
            None,
        );
        att.id = file.into();
        att.sha256 = taken.sha256;
        self.finish_attached(request, draft.into(), Ok(att));
        Ok(())
    }
}
