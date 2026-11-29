//! Marks for accounts and people: an account's initial on a small quiet chip, and a person's
//! initials on a round avatar. One grey for every account, never the provider.

use inbox_core::format::initials;
use inbox_api::Account;
use rune::{El, TextStyle, row, text};
use rune_kit::Kit;

use crate::mail::dir;
use crate::theme;

thread_local! {
    /// Each account's mark, told apart from the others' (Dir::replace sets them).
    static MARKS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The accounts' marks, each different: the name's initial; where two share it, the initial of
/// the address's domain (jordan@fieldnote.example F, jordan@ellis-studio.example E); else the initial and a number.
pub fn set_marks(accounts: &[Account]) {
    let mut out: Vec<(String, String)> = Vec::new();
    let initial = |s: &str| dir::initial(s).to_string();
    for a in accounts {
        let first = initial(&a.info.name);
        let clash = accounts.iter().filter(|b| initial(&b.info.name) == first).count() > 1;
        let mark = if !clash {
            first
        } else {
            let address = a.info.address.clone().unwrap_or_else(|| a.info.name.clone());
            let domain = address.rsplit_once('@').map(|(_, d)| initial(d));
            // Unique among the domains, and not another account's own initial or a mark given.
            let unique = domain.as_ref().filter(|d| {
                accounts.iter().filter(|b| b.info.address.as_deref().or(Some(&b.info.name)).and_then(|x| x.rsplit_once('@')).map(|(_, d)| initial(d)).as_ref() == Some(*d)).count() == 1
                    && !accounts.iter().any(|b| b.info.id != a.info.id && initial(&b.info.name) == **d)
                    && !out.iter().any(|(_, m)| m == *d)
            });
            match unique {
                Some(d) => d.clone(),
                None => format!("{first}{}", out.iter().filter(|(_, m)| m.starts_with(&first)).count() + 1),
            }
        };
        out.push((a.info.id.clone(), mark));
    }
    MARKS.set(out);
}

pub fn mark_of(account: &Account) -> String {
    MARKS.with_borrow(|m| m.iter().find(|(id, _)| *id == account.info.id).map(|(_, x)| x.clone())).unwrap_or_else(|| dir::initial(&account.info.name).to_string())
}

/// An account's mark (its initial, told apart from the others') on a `size` point rounded chip.
pub fn account_mark(k: &Kit, account: &Account, size: f32) -> El {
    let i = theme::ink(k.dark);
    let name = &account.info.name;
    let mark = mark_of(account);
    let size_font = if mark.chars().count() > 1 { (size * 0.46).round().max(8.0) } else { (size * 0.58).round().max(9.0) };
    row()
        .size(size, size)
        .radius((size * 0.28).round())
        .center()
        .fill(i.chip)
        .label(name.clone())
        .help(name.clone())
        .child(text(mark).font(TextStyle::new(size_font, 600.0).lh(size)).color(i.muted).a11y_hidden())
}

/// A person's initials on a round avatar.
pub fn avatar(k: &Kit, name: &str, size: f32) -> El {
    let i = theme::ink(k.dark);
    let font = TextStyle::new(if size < 30.0 { 10.5 } else { 12.0 }, 600.0).lh(14.0);
    row().size(size, size).radius(size / 2.0).center().fill(i.avatar).child(text(initials(name)).font(font).color(i.avatar_text)).a11y_hidden()
}
