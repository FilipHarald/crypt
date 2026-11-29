//! What the Accounts settings and the add account form hold between frames: the form's
//! fields (the password in a secure field, wiped as soon as it's been handed to the engine or
//! the form closes), where a test, an add or a Google sign-in stands, and which account's
//! removal is being confirmed. The engine does the connecting and the signing in; nothing here
//! touches the network or the disk.

use inbox_api::{Fault, GoogleInput, ImapInput, MailIdentity, Tls};
use rune::TextEdit;
use zeroize::Zeroizing;

/// The kinds of account the form can add, each with its own fields; the chooser shows while
/// there's more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Imap,
    /// Signed in with Google in the browser.
    Google,
    /// Signed in with Microsoft in the browser, with the person's own app registration.
    Microsoft,
}

impl Kind {
    // Google first: most people's mail.
    pub const ALL: &'static [Kind] = &[Kind::Google, Kind::Microsoft, Kind::Imap];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Imap => "Other (IMAP)",
            Kind::Google => "Google",
            Kind::Microsoft => "Microsoft",
        }
    }
}

/// How the form's connection is secured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Tls,
    Starttls,
}

impl Security {
    pub const ALL: [Security; 2] = [Security::Tls, Security::Starttls];

    pub fn name(self) -> &'static str {
        match self {
            Security::Tls => "TLS",
            Security::Starttls => "STARTTLS",
        }
    }

    /// The port this security uses unless the person says otherwise.
    pub fn port(self) -> u16 {
        match self {
            Security::Tls => 993,
            Security::Starttls => 143,
        }
    }
}

/// Where the form's test or add stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Editing,
    /// Continue asked the engine what the address is (Discover: two seconds at most).
    Looking,
    Testing,
    /// The test connected.
    Tested,
    Adding,
    /// Google sign-in has started; the browser hasn't been handed the page yet.
    Opening,
    /// The browser has the sign-in page and will hand the result back on its own.
    Browser,
    /// The browser can't hand the result back (its port is taken): the person pastes the
    /// address it ended up on.
    Paste,
    /// The result is with the engine, which is finishing the sign-in.
    Finishing,
    /// The engine refused, with its reason.
    Failed(Fault),
    /// The form isn't complete: which field, and what to do about it.
    Incomplete(Field, &'static str),
}

/// Where adding an account stands: the address alone first; then, from what the address is,
/// the browser (Google) or the password (everything else).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Address,
    /// Google sign-in needs a client of the person's own, and none fits yet: its ID and secret.
    Client,
    Google,
    Password,
}

/// What an address's mail is, as `discover` found it.
#[derive(Clone, Debug, PartialEq)]
pub enum Provider {
    Google,
    /// Outlook, Hotmail, Live, and domains hosted by Microsoft 365: Microsoft's sign-in.
    Microsoft,
    Imap {
        host: String,
        port: u16,
        security: Security,
        /// The username is the address's local part (else the whole address).
        local_username: bool,
        /// A username the provider gives as it is (neither the address nor its local part).
        username: Option<String>,
        app_password: Option<AppPassword>,
    },
}

/// A provider that takes an app-specific password, not the account's own: its name, the
/// sentence, and where to make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPassword {
    pub provider: String,
    pub words: String,
    pub button: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Discovery {
    pub provider: Provider,
    /// How the engine found it: "known", "autoconfig", "mx", "srv" or "guess".
    pub source: &'static str,
    /// What the form says about it before the password ("Couldn't find the mail server for
    /// example.com. Fill it in below."), when there's something to say.
    pub note: Option<String>,
    /// The server settings open: the engine couldn't tell (and only then).
    pub open_server: bool,
}

/// The engine's Discover (round 5) as the form takes it: Google, Microsoft, or an IMAP server
/// with its settings, the kind of password and where an app password is made; what to say when
/// it couldn't tell (offline, not found, out of time), with the server fields open then.
pub fn from_engine(d: inbox_api::Discovery) -> Discovery {
    use inbox_api::{DiscoverySource, ProviderKind, SignIn, UsernameForm};
    let domain = d.address.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let source = match d.source {
        DiscoverySource::KnownProvider => "known",
        DiscoverySource::Autoconfig => "autoconfig",
        DiscoverySource::Mx => "mx",
        DiscoverySource::Srv => "srv",
        DiscoverySource::Guess => "guess",
    };
    let app_password = match &d.sign_in {
        SignIn::Password { app_password: Some(p) } => Some(AppPassword {
            words: crate::words::fill(if p.needs_two_factor { "{provider} needs an app password, made once two-step sign-in is on. Not the password you sign in with." } else { "{provider} needs an app password, not the one you sign in with." }, &[("provider", &p.provider)]),
            // Where it's made, as the person will see it: in the provider's own site ("Make one
            // in Fastmail"), else at the page's host (iCloud's are made at account.apple.com, 118).
            button: {
                let host = p.page.split("://").nth(1).unwrap_or(&p.page).split('/').next().unwrap_or("").trim_start_matches("www.").to_owned();
                let named = p.provider.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                if host.is_empty() || (!named.is_empty() && host.to_ascii_lowercase().contains(&named)) {
                    crate::words::fill("Make one in {provider}", &[("provider", &p.provider)])
                } else {
                    crate::words::fill("Make one at {host}", &[("host", &host)])
                }
            },
            url: p.page.clone(),
            provider: p.provider.clone(),
        }),
        _ => None,
    };
    let provider = match d.provider {
        ProviderKind::Google => Provider::Google,
        ProviderKind::Microsoft => Provider::Microsoft,
        ProviderKind::Imap | ProviderKind::Unknown => {
            let first = d.imap.first();
            let (local_username, username) = match first.map(|s| &s.username) {
                Some(UsernameForm::LocalPart) => (true, None),
                Some(UsernameForm::Literal(u)) => (false, Some(u.clone())),
                _ => (false, None),
            };
            Provider::Imap {
                host: first.map(|s| s.host.clone()).unwrap_or_default(),
                port: first.map_or(993, |s| s.port),
                security: match first.map(|s| s.security) {
                    Some(inbox_api::Security::Starttls) => Security::Starttls,
                    _ => Security::Tls,
                },
                local_username,
                username,
                app_password,
            }
        }
    };
    // Found (a known provider, its own autoconfig, MX, SRV): nothing to say. Not found, out of
    // time or offline: say so, and the server fields open, with a guess where there is one.
    let unsure = matches!(d.provider, ProviderKind::Unknown) || matches!(d.source, DiscoverySource::Guess) || (!d.complete && d.imap.is_empty());
    let note = match d.reason {
        Some("bridgeRequired") => Some("Proton Mail works only through Proton Mail Bridge: fill in the server and the password Bridge shows.".to_owned()),
        Some("offline") if unsure => Some(crate::words::fill("You're offline, so {domain}'s server couldn't be looked up. Fill in its settings, or try again once you're connected.", &[("domain", &domain)])),
        _ if unsure => Some(crate::words::fill("Couldn't find the server for {domain}. Fill in its settings.", &[("domain", &domain)])),
        _ => None,
    };
    Discovery { provider, source, note, open_server: unsure }
}

/// A field of the form, for edits and focus.
/// Where letters typed on a control are going: to a field asked for the keys (and the frames
/// it's waited for them), or nowhere on the control that has them (its key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typing {
    Field(Field, u8),
    On(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
    Server,
    Port,
    Username,
    Password,
    /// The address the browser ended up on, for a sign-in it couldn't hand back.
    Redirect,
    /// A Google client's ID, secret and (from Settings) name.
    ClientId,
    ClientSecret,
    ClientName,
}

pub struct Form {
    pub kind: Kind,
    /// Where adding stands (the address first).
    pub step: Step,
    /// What the address's mail is, once Continue has asked.
    pub discovery: Option<Discovery>,
    /// Add Account tests first; this adds once the test passes.
    pub add_after_test: bool,
    /// Signing an existing account in again: its name, and the form shows no fields.
    pub reauth: Option<String>,
    /// That account's address, for saying which account Google must sign in as (7R5).
    pub reauth_address: Option<String>,
    /// The address that was waiting on the browser when Inbox last closed (7N5): said while the
    /// field still holds it.
    pub interrupted: Option<String>,
    /// Allowing this Google account (its id) to change its mail, through the same sign-in.
    pub modify: Option<String>,
    /// The pasted address, cleared once it's been handed to the engine.
    pub redirect: TextEdit,
    pub name: TextEdit,
    pub address: TextEdit,
    pub server: TextEdit,
    pub port: TextEdit,
    pub username: TextEdit,
    pub password: TextEdit,
    pub security: Security,
    /// The person typed these themselves, so the form stops filling them in.
    pub port_set: bool,
    pub username_set: bool,
    pub server_set: bool,
    /// The server settings are open (the person asked, or a problem names one of them).
    pub show_server: bool,
    pub status: Status,
    /// The engine request the status waits on.
    pub request: Option<u64>,
    /// A client of the person's own: its ID, its secret (a secure field) and, added from
    /// Settings, its name.
    pub client_id: TextEdit,
    pub client_secret: TextEdit,
    pub client_name: TextEdit,
    /// The client this sign-in uses (its ID), named on the browser step.
    pub client: Option<String>,
    /// The browser step's list of the other clients is open.
    pub picking_client: bool,
    /// Adding a client from Settings: the client step alone, no address and no sign-in.
    pub client_only: bool,
}

impl Default for Form {
    fn default() -> Self {
        Form {
            kind: Kind::Google,
            step: Step::Address,
            discovery: None,
            add_after_test: false,
            reauth: None,
            reauth_address: None,
            interrupted: None,
            modify: None,
            redirect: TextEdit::new(""),
            name: TextEdit::new(""),
            address: TextEdit::new(""),
            server: TextEdit::new(""),
            port: TextEdit::new(Security::Tls.port().to_string()),
            username: TextEdit::new(""),
            password: TextEdit::new("").secure(),
            security: Security::Tls,
            port_set: false,
            username_set: false,
            server_set: false,
            show_server: false,
            status: Status::Editing,
            request: None,
            client_id: TextEdit::new(""),
            client_secret: TextEdit::new("").secure(),
            client_name: TextEdit::new(""),
            client: None,
            picking_client: false,
            client_only: false,
        }
    }
}

/// No password typed.
pub const NO_PASSWORD: &str = "Fill in the password.";

impl Form {
    pub fn edit(&mut self, field: Field) -> &mut TextEdit {
        match field {
            Field::Name => &mut self.name,
            Field::Address => &mut self.address,
            Field::ClientId => &mut self.client_id,
            Field::ClientSecret => &mut self.client_secret,
            Field::ClientName => &mut self.client_name,
            Field::Server => &mut self.server,
            Field::Port => &mut self.port,
            Field::Username => &mut self.username,
            Field::Password => &mut self.password,
            Field::Redirect => &mut self.redirect,
        }
    }

    /// A field changed: keep the defaults that follow it, and forget a result the change made
    /// stale.
    pub fn edited(&mut self, field: Field) {
        match field {
            Field::Address => {
                let address = self.address.text.trim().to_owned();
                if !self.username_set {
                    self.username.replace_text(address.clone());
                }
                // The server from the address, until the person types their own.
                if !self.server_set {
                    self.server.replace_text(guess_server(&address).unwrap_or_default());
                }
            }
            Field::Server => self.server_set = !self.server.text.trim().is_empty() && Some(self.server.text.trim().to_owned()) != guess_server(self.address.text.trim()),
            Field::Username => self.username_set = !self.username.text.is_empty() && self.username.text != self.address.text,
            Field::Port => self.port_set = self.port.text != self.security.port().to_string(),
            // A sign-in in progress keeps its state while the address is pasted.
            Field::Redirect => return,
            // The download Google offers, pasted whole into either field: both filled.
            Field::ClientId | Field::ClientSecret => {
                let pasted = if field == Field::ClientId { self.client_id.text.clone() } else { self.client_secret.text.clone() };
                match crate::clients::from_download(&pasted) {
                    Some(Ok((id, secret))) => {
                        self.client_id.replace_text(id);
                        self.client_secret.replace_text(secret);
                    }
                    // A download that isn't a Desktop client's (or doesn't read): out of the
                    // field at once (it holds the secret, and the ID field isn't secure), and why.
                    Some(Err(why)) => {
                        self.edit(field).replace_text(String::new());
                        self.status = Status::Incomplete(field, why);
                        return;
                    }
                    None => {}
                }
            }
            _ => {}
        }
        if !self.busy() {
            self.status = Status::Editing;
        }
    }

    pub fn set_security(&mut self, s: Security) {
        self.security = s;
        if !self.port_set {
            self.port.replace_text(s.port().to_string());
        }
        if !self.busy() {
            self.status = Status::Editing;
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Looking | Status::Testing | Status::Adding | Status::Opening | Status::Browser | Status::Paste | Status::Finishing)
    }

    /// A Google sign-in is under way and can still be called off.
    pub fn signing_in(&self) -> bool {
        matches!(self.status, Status::Opening | Status::Browser | Status::Paste)
    }

    /// The Google sign-in's input: the account's name as the engine takes it (the typed name,
    /// else "Google", made unique among `taken`), the client configuration's path and, for a
    /// fixture profile only, a loopback stand-in for Google's servers. Signing an account in
    /// again keeps its name, which is how the engine knows it's the same account.
    pub fn google_input(&self, taken: &[String], config: Option<&std::path::Path>, base: Option<String>) -> Result<GoogleInput, (Field, &'static str)> {
        let Some(config) = config else { return Err((Field::Name, NO_GOOGLE)) };
        let name = match &self.reauth {
            Some(name) => name.clone(),
            None => {
                // The engine takes names as typed, spaces and all.
                let typed = self.name.text.trim().to_owned();
                if !typed.is_empty() && taken.iter().any(|t| t.eq_ignore_ascii_case(&typed)) {
                    return Err((Field::Name, "There's already an account with that name."));
                }
                if typed.is_empty() {
                    (1..).map(|n| if n == 1 { "Google".to_owned() } else { format!("Google-{n}") }).find(|c| !taken.iter().any(|t| t.eq_ignore_ascii_case(c))).unwrap_or_default()
                } else {
                    typed
                }
            }
        };
        Ok(GoogleInput { name, oauth_config: config.to_path_buf(), api_base: base, paste: paste_sign_in() })
    }

    /// The account's name as the engine takes it (letters, digits, - and _): the typed name,
    /// else the address's local part.
    pub fn engine_name(&self) -> String {
        let typed = self.name.text.trim();
        if typed.is_empty() { self.address.text.split('@').next().unwrap_or("").to_owned() } else { typed.to_owned() }
    }

    /// Who the account's mail is from and to: the email as typed, else the username when it
    /// looks like an address, and the account's name.
    pub fn identity(&self) -> Option<MailIdentity> {
        let typed = self.address.text.trim();
        let user = self.username.text.trim();
        let address = if typed.contains('@') { typed } else if user.contains('@') { user } else { return None };
        Some(MailIdentity { name: self.engine_name(), address: address.to_owned() })
    }

    /// The connection input, the password copied out once into memory that's wiped when the
    /// engine drops it; or what's missing. A fixture profile (every headless or isolated run)
    /// only connects to a server on this computer: it trusts `ca` and keeps the password in a
    /// file beside the profile, so automated runs never reach the keychain.
    pub fn input(&self, fixture: bool, ca: Option<std::path::PathBuf>) -> Result<ImapInput, (Field, &'static str)> {
        let name = self.engine_name();
        let host = self.server.text.trim().to_owned();
        let user = self.username.text.trim().to_owned();
        let typed = self.address.text.trim();
        if typed.is_empty() && user.is_empty() {
            return Err((Field::Address, "Fill in your email address."));
        }
        if !typed.is_empty() && !looks_like_address(typed) {
            return Err((Field::Address, "That isn't a complete address, like you@example.com."));
        }
        if name.is_empty() {
            return Err((Field::Name, "Give the account a name."));
        }
        if host.is_empty() {
            return Err((Field::Server, "Fill in the server."));
        }
        let port = self.port.text.trim().parse::<u16>().ok().filter(|p| *p > 0).ok_or((Field::Port, "The port is a number, like 993."))?;
        if user.is_empty() {
            return Err((Field::Username, "Fill in the username."));
        }
        if self.password.text.is_empty() {
            return Err((Field::Password, NO_PASSWORD));
        }
        if fixture && !source_is_loopback(&host) {
            return Err((Field::Server, "A test profile only adds a server on this Mac."));
        }
        Ok(ImapInput {
            name,
            host,
            user,
            port,
            tls: match self.security {
                Security::Tls => Tls::Implicit,
                Security::Starttls => Tls::Starttls,
            },
            password: Zeroizing::new(self.password.text.clone()),
            test_ca: ca.filter(|_| fixture),
            fixture_secret_file: fixture,
        })
    }

    /// The server it will connect to, for the sentences ("imap.example.com didn't accept …").
    pub fn host(&self) -> String {
        let h = self.server.text.trim();
        if h.is_empty() { "The server".to_owned() } else { h.to_owned() }
    }

    /// The app password a provider wants, if the address's provider is one.
    pub fn app_password(&self) -> Option<AppPassword> {
        match &self.discovery {
            Some(Discovery { provider: Provider::Imap { app_password, .. }, .. }) => app_password.clone(),
            _ => None,
        }
    }

    /// Forgets the password and any pasted address: the secure field wipes its buffers as it's
    /// dropped.
    pub fn forget_password(&mut self) {
        self.forget_secrets();
        // Its ID too: not kept past the sheet.
        self.client_id = TextEdit::new("");
    }

    /// Back a step in the sheet: the password and a client's secret go, a client's ID (not a
    /// secret) stays for the person to go on with (7N4).
    pub fn forget_secrets(&mut self) {
        self.password = TextEdit::new("").secure();
        self.redirect = TextEdit::new("");
        self.client_secret = TextEdit::new("").secure();
    }
}

/// Whether the person pastes the address a sign-in ended on: a browser that isn't on the service's
/// own computer can't hand it back there.
pub fn paste_sign_in() -> bool {
    #[cfg(target_arch = "wasm32")]
    return !crate::web::same_machine();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// An address with a name, an @ and a domain with a dot in it.
pub fn looks_like_address(a: &str) -> bool {
    let Some((user, domain)) = a.split_once('@') else { return false };
    !user.is_empty() && !a.contains(char::is_whitespace) && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

/// The IMAP server for an address: the big providers' own, else imap. and the domain (the
/// engine has no settings discovery from an address yet).
pub fn guess_server(address: &str) -> Option<String> {
    if !looks_like_address(address) {
        return None;
    }
    let domain = address.rsplit('@').next()?.to_ascii_lowercase();
    let known = match domain.as_str() {
        "gmail.com" | "googlemail.com" => "imap.gmail.com",
        "icloud.com" | "me.com" | "mac.com" => "imap.mail.me.com",
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "outlook.office365.com",
        "yahoo.com" | "ymail.com" => "imap.mail.yahoo.com",
        "fastmail.com" | "fastmail.fm" => "imap.fastmail.com",
        "aol.com" => "imap.aol.com",
        "proton.me" | "protonmail.com" => "127.0.0.1",
        _ => "",
    };
    Some(if known.is_empty() { format!("imap.{domain}") } else { known.to_owned() })
}

/// What the form says when this computer has no Google sign-in configuration.
pub const NO_GOOGLE: &str = concat!("Sign-in with Google isn't set up on ", mac!(), ".");

fn source_is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// What the person asked of an account or the form.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Open the add account form.
    Open,
    SetKind(Kind),
    /// Start signing in with Google.
    SignIn,
    /// Stop waiting for the browser.
    CancelSignIn,
    /// Hand the pasted address to the engine.
    SubmitRedirect,
    /// The waiting step's other way: the address the browser ended on, pasted.
    PasteInstead,
    /// The client's downloaded file, chosen.
    ChooseClientFile,
    /// Sign an account that needs it in again.
    SignInAgain(String),
    /// An IMAP account's new password, from the sheet that asks for it.
    SetPassword,
    Test,
    Add,
    SetSecurity(Security),
    Edited(Field),
    /// Show or hide the server settings.
    ToggleServer,
    /// Stop waiting for a connection test (a server that accepted and never answered).
    CancelTest,
    Sync(String),
    AskRemove(String),
    CancelRemove,
    Remove(String),
    /// Start renaming an account: its name becomes a field.
    StartRename(String),
    /// Save the new name (Enter).
    Rename,
    /// Leave the name as it was (Escape).
    CancelRename,
    /// Start switching sending on for an account (allowing changes first where Google needs it).
    SwitchOn(String),
    /// The account the test message goes to.
    CheckTo(String),
    /// Send the test message.
    RunCheck,
    CancelCheck,
    /// The folder step: this folder (None: no folder) for this role, until Done.
    PickRole(&'static str, Option<String>),
    /// The folder step: name the folders chosen (SetMailboxRole) and close.
    RolesDone,
    /// The folder step: leave the roles as they are and close.
    RolesSkip,
    /// Settings' folder rows: name this account's folder for a role at once.
    SetRole { account: String, role: &'static str, mailbox: Option<String> },
    /// Not back from the browser: give it the sign-in page again (a new sign-in).
    OpenAgain,
    /// A confirmed removal, taken back before it happens.
    UndoRemove,
    /// The read-only step: ask Google to allow changes for this account now.
    AllowNow(String),
    /// "Allow changes" on an IMAP or Microsoft account: ConfigureImapWrites.
    AllowWrites(String),
    /// The folder the person chose as the account's Archive or Trash ("archive"/"trash", its id).
    WritesFolder(&'static str, String),
    /// Adopt this account's client now, macOS allowed to ask (client_adoption held as
    /// keychainWouldAsk).
    AdoptNow(String),
    /// The read-only step: leave it read-only, close the sheet.
    NotNow,
    /// Keep the account Google signed in as, though it isn't the address typed.
    KeepOther,
    /// Not that one: it goes, and the sign-in starts again for the address typed.
    SignInAgainForTyped,
    /// An account Google stopped accepting through its client: sign it in again with another.
    ChooseClientFor(String),
    /// The client step: keep the client typed and go on to sign in (or, from Settings, close).
    SaveClient,
    /// Google's page for making a client, in the browser.
    OpenConsole(String),
    /// The browser step: show the other clients, or sign in with this one.
    ToggleClients,
    PickClient(String),
    /// The browser step: a new client for this address (the client step).
    NewClient,
    /// Settings: add a client (the client step alone).
    AddClient,
    StartClientRename(String),
    ClientRename,
    CancelClientRename,
    RemoveClient(String),
    /// A client's More in Settings: its actions, or closed again.
    ClientMore(String),
    /// "Signing in didn't finish": Sign in again (the address step, the keys in it).
    FailedSignInAgain,
    /// A client's ID to the clipboard (an administrator trusts a client by its ID).
    CopyClientId(String),
    /// Copy a link to send someone (a Microsoft administrator's consent link).
    CopyLink(String),
    /// The address step: find out what the address's mail is and go on to its step.
    Continue,
    /// Back to the address (Change).
    Back,
    /// Open the provider's page for making an app password.
    AppPasswordPage,
    /// Typed on one of the form's or Settings' controls, not a field: the letters go to the
    /// form's first field (`form`) or nowhere, and a Space or Return in the same burst is typing,
    /// never a press (None: the burst's Return).
    Typed { text: Option<String>, form: bool },
    /// A key that isn't a letter, Space or Return: the typing on a control is over.
    TypingEnd,
}

/// The roles an IMAP server may leave unnamed, in the order the step asks for them.
/// In the sidebar's order (round 18): Drafts, Sent, Archive, Spam, Trash.
pub const ROLES: [&str; 5] = ["drafts", "sent", "archive", "junk", "trash"];

/// After an IMAP account is added whose server doesn't say which folder is Sent, Drafts,
/// Archive, Trash or Junk: which is which, pre-filled from the engine's suggestions.
#[derive(Clone, Debug, Default)]
pub struct RolesStep {
    /// The new account, once the directory shows it.
    pub account: Option<String>,
    /// The accounts there were before the add (the new one is the one that isn't).
    pub known: Vec<String>,
    /// The account's folders: (ID, name).
    pub folders: Vec<(String, String)>,
    /// Per role: the folder chosen, and whether the server (or an earlier choice) named it.
    pub picks: Vec<(&'static str, Option<String>, bool)>,
}

/// Switching sending on for an account: a delivery check from it to another of the person's
/// accounts.
pub struct Check {
    pub account: String,
    /// The account the test message goes to (the account itself, with no other).
    pub to: String,
    pub stage: CheckStage,
    /// Started from a notice where the person asked to write: the composer to open once
    /// sending is on.
    pub then: Option<crate::compose::Mode>,
    /// The conversation it was asked about (a reply or forward).
    pub thread: Option<inbox_api::Key>,
    /// When it passed: held this long for the directory to say the account can send.
    pub passed_at: Option<rune::time::Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckStage {
    /// The one line saying what will be sent, and to which account.
    Confirm,
    /// Google is asked to allow changes first.
    Allowing,
    /// The test message on its way: the engine's request and what's happening, in words.
    Running { request: u64, words: String },
    Done { ok: bool, words: String },
}

#[derive(Default)]
pub struct Accounts {
    /// The folder step after adding an IMAP account (shown in the add account sheet).
    pub roles: Option<RolesStep>,
    /// After adding a Google account whose grant is read-only: (the accounts there were before;
    /// the new one once it shows). The sheet says what won't work and offers Allow changes.
    pub granted: Option<(Vec<String>, Option<String>)>,
    /// Google signed in as another account than the address typed (6W5): the new account's id,
    /// the address it signed in as, and the one typed. Keep, or Sign in again.
    pub other: Option<(u64, String, String)>,
    /// The address typed when the Google sign-in started (the form's field is cleared by the
    /// time the account arrives).
    pub typed_at_add: String,
    /// The new Google account was added under a made-up name ("Google", "Google-2"): it takes its
    /// address once Google says what it is.
    pub name_by_address: bool,
    /// The same for a new IMAP account added without a name: the address it was added with.
    pub imap_rename: Option<String>,
    /// The read-only step is for an IMAP account: nothing here can change that yet.
    pub granted_imap: bool,
    /// Letting Inbox change an IMAP or Microsoft account's mail (ConfigureImapWrites): the
    /// request on its way, and the folders chosen when the server names no Archive or Trash.
    pub writes: Option<WritesAsk>,
    /// That account's folders to choose from (account, folder id, name).
    pub folders_of: Vec<(String, String, String)>,
    /// A removal confirmed and waiting its 8 s (Undo takes it back): the account, since when.
    pub held_remove: Option<(String, rune::time::Instant)>,
    /// No account of the person's own yet: the sheet is "Add your mail".
    pub first: bool,
    /// When the browser was given the Google sign-in page, and whether it's been long enough
    /// with nothing back to say so (45 s).
    pub browser_at: Option<rune::time::Instant>,
    pub browser_late: bool,
    /// Letters typed on one of the form's controls are on their way (the composer's rule, its
    /// note of round 10): a Space or Return meanwhile is typing too, never a press. No clock.
    pub typing: Option<Typing>,
    /// The accounts there were when the last add was asked for.
    pub known_at_add: Vec<String>,
    pub form: Form,
    /// The account whose Remove is asking to be confirmed.
    pub confirm: Option<String>,
    /// How each account's mail comes to this Mac, where another one fetches it, and those this Mac
    /// could be signed in to too (and the Mac each comes through).
    pub through: std::collections::HashMap<String, crate::servers::Through>,
    pub sign_in_too: std::collections::HashMap<String, String>,
    /// And the message being written is its, with no other account to go on from.
    pub confirm_writing: bool,
    /// Accounts with a Sync now in flight.
    pub busy: Vec<String>,
    /// Accounts with a Remove in flight; removing one cancels its Sync now.
    pub removing: Vec<String>,
    /// The last Sync now that failed, per account, as a sentence.
    pub failed: Vec<(String, Fault)>,
    /// This computer has a Google sign-in configuration (checked as the form opens).
    pub google_ready: bool,
    /// The account being renamed and its name as typed.
    pub renaming: Option<(String, rune::TextEdit)>,
    /// Sending being switched on.
    pub check: Option<Check>,
    /// Google sign-in clients the person brought, and which account uses which.
    pub clients: crate::clients::Clients,
    /// A client being renamed in Settings (its ID) and its name as typed.
    pub client_renaming: Option<(String, rune::TextEdit)>,
    /// A client whose Remove was refused (its ID), and the accounts that use it.
    pub client_refused: Option<(String, Vec<String>)>,
    /// Why a client's new name wasn't taken (7R3), shown under its field.
    pub client_rename_problem: Option<&'static str>,
    /// A client added from Settings that was already here (its id, the name typed): said in
    /// its row (7R3).
    pub client_kept: Option<(String, String)>,
    /// The address Google signed in as (accounts.other) is already an account here (7R4).
    pub other_here: bool,
    /// That happened signing an account in again: no Keep, only Sign in again (the engine's round 12).
    pub other_reauth: bool,
    /// Accounts whose adoption the person asked for, waiting; and the last one that didn't go.
    pub adopting: Vec<String>,
    /// The person's Microsoft app registration for this session (crate::microsoft: the engine
    /// keeps them once its shape lands).
    pub ms_app: Option<crate::microsoft::App>,
    /// The Microsoft account being added (its name, its registration's ID).
    pub ms_adding: Option<(String, String)>,
    /// Microsoft accounts this app added, by account id, and their registration's ID
    /// (store::Frame::microsoft); and one just added, by name, until the directory lists it.
    pub ms_accounts: Vec<(String, String)>,
    pub ms_unresolved: Option<(String, String, Vec<String>)>,
    pub adopt_failed: Option<String>,
    /// The client the last add signed in with, for the account it adds.
    pub client_at_add: Option<String>,
    /// The person's clients that fit the address on the step (DiscoverAccount), best first;
    /// None: the engine didn't say.
    pub fits: Option<Vec<String>>,
    /// The client whose ID was just copied ("Copied" on its button until the next action).
    pub copied: Option<String>,
    /// The client whose More is open in Settings (Copy ID, Rename, Remove).
    pub client_more: Option<String>,
    /// "Signing in didn't finish" was answered with Sign in again: the address step shows.
    pub failed_seen: bool,
    /// Bumped when any of this changes, for the views that draw it.
    pub revision: u64,
}

/// Letting Inbox change an IMAP or Microsoft account's mail.
#[derive(Clone, Debug, Default)]
pub struct WritesAsk {
    pub account: String,
    /// The engine's request on its way.
    pub request: Option<u64>,
    /// The folder the engine needs chosen: "archive" or "trash" (noArchiveFolder, noTrashFolder).
    pub need: Option<&'static str>,
    pub archive: Option<String>,
    pub trash: Option<String>,
    /// What went wrong, in words.
    pub failed: Option<String>,
    /// Allowed: the step says so, with Done.
    pub done: bool,
    /// Allowed, waiting for the directory to bring the account's new rights (polls left).
    pub settling: u16,
    /// Allowed, but the server can't move mail (no MOVE): star and read only.
    pub no_move: bool,
}
