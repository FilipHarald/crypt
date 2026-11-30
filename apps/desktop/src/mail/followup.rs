//! "Remind me if no reply" as the engine has it, for the reader's line under the subject and the
//! command menu.
use super::Mail;
use inbox_api::Key;
use inbox_api::followup::FollowUp;

impl Mail {
    /// The engine's follow-ups (FollowUps), waiting and back.
    pub fn set_followups(&mut self, all: Vec<FollowUp>) {
        if self.followups != all {
            self.followups = all;
            self.revs.reader += 1;
        }
    }
    /// The conversation's follow-up, waiting or back.
    pub fn followup_of(&self, key: &Key) -> Option<&FollowUp> {
        self.followups.iter().find(|f| f.a == key.account && f.conversation.as_deref() == Some(key.id.as_str()))
    }
    /// Whether a conversation takes one: Gmail's (the engine's rule for now), never the demo's,
    /// and only where the person wrote last (a reply is someone else's message after theirs).
    pub fn can_follow_up(&self, key: &Key) -> bool {
        if !self.directory().account(&key.account).is_some_and(|a| a.info.kind == "google") {
            return false;
        }
        let own = crate::compose::own_addresses_of(self.directory(), &key.account);
        self.summary(key).and_then(|s| s.facts.sender_address.as_deref()).is_some_and(|e| own.iter().any(|o| o.eq_ignore_ascii_case(e.trim())))
    }
}
