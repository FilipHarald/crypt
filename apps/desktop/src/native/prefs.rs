//! The app's Mac choices, kept in the preferences file under `mac`: the Dock badge, which new
//! mail notifies, and whether the person has been asked to allow notifications. Opening at
//! login isn't kept here: the system's Login Items list is the truth for it.

use serde::{Deserialize, Serialize};

/// Which new inbox mail posts a notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notify {
    /// Everything that lands in an inbox, except mail bundled as promotions or notifications.
    All,
    /// Mail from people (the bundles' "People"): the default.
    #[default]
    People,
    Off,
}

impl Notify {
    pub const ALL: [Notify; 3] = [Notify::All, Notify::People, Notify::Off];

    pub fn name(self) -> &'static str {
        match self {
            Notify::All => "All mail",
            Notify::People => "People",
            Notify::Off => "Off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// The inbox's unread count on the Dock icon.
    #[serde(default = "yes")]
    pub badge: bool,
    #[serde(default)]
    pub notify: Notify,
    /// The service (the engine, syncing) goes on when the app quits.
    #[serde(default = "yes")]
    pub keep_running: bool,
    /// The system has asked the person about notifications (once a real account synced).
    #[serde(default)]
    pub asked: bool,
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { badge: true, notify: Notify::default(), keep_running: true, asked: false }
    }
}

/// What Settings shows of the Mac choices.
#[derive(Clone, Debug, PartialEq)]
pub struct MacState {
    pub prefs: Prefs,
    /// The system's answer about notifications.
    pub permission: inbox_mac::Permission,
    pub login: inbox_mac::LoginItem,
    /// Why turning opening at login on or off didn't take, said once.
    pub login_error: Option<String>,
    /// Which app opens email links (`native::read_mail_links`).
    pub mail_links: inbox_mac::MailLinks,
    #[cfg(all(crypt_release, not(debug_assertions)))]
    pub update_label: Option<&'static str>,
}

/// A change Settings asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum MacChange {
    #[cfg(all(crypt_release, not(debug_assertions)))]
    Update,
    Badge(bool),
    Notify(Notify),
    Login(bool),
    /// The service goes on when the app quits.
    KeepRunning(bool),
    /// System Settings at Login Items, to allow it.
    OpenLoginItems,
    /// System Settings at Notifications, where the person turned them off.
    OpenNotificationSettings,
    /// Email links open in Inbox: the system asks the person to confirm.
    UseForMailLinks,
}
