# Inbox's style

One app, one frame. The core's older view specs (Runway, Editorial, Shelf and the rest) stay for settings saved by earlier builds and for the engine's bundles; nothing offers them.

## Shared

- **Colours**: one palette per appearance (below), greys on the page tone and one accent used only for the unread dot, keyboard focus and text selection. Light and dark are the same design. Overlays sit on a raised colour that's lighter than the page in dark mode too, with a hairline edge and the kit's overlay shadow, over a scrim one clear step darker than the page in both modes (14% ink light, 42% black dark).
- **Type**: the platform UI face (`System Font`: SF on macOS, Segoe UI on Windows), Inter where none is installed. Shared roles live in `theme::ty`.
- **Cursor**: there's always one. A list that comes up with none puts it on the first row, so the first key acts and the right column has someone to show.
- **Unread** shows twice everywhere: a dot and heavier type. Never colour alone, so it holds with any accent, Ink included.
- **Undo notice**: while it shows, the list and the reader end above it, so it never covers a row. It centres left of the right column; its countdown bar shows only beside Undo. A sentence with nothing to undo wraps to two lines.
- **Label colours are deliberately not shown.** The engine gives Gmail's own (`BoxInfo.color`, round 6), and the app leaves them out: the palette is neutral greys and one sparing accent, and a sidebar of coloured dots (or coloured chips on rows) breaks it. Don't add them.
- **Notices, one at a time**: there is one notice. It sits 28 pt above the foot of the pane it's about (a draft's or a sent message's over the conversation, the rest over the list), up to 420 pt wide, less in a narrow pane; it is a status, so VoiceOver reads it as it appears. It stays five seconds (a message's hold, ten; "changed elsewhere", ten; "Draft saved", three; the download's news, eight). The person's own newest action always takes the place, and Z still reaches every earlier one from the history, newest first: an undo that lives only in its notice (a message in its hold, a discarded draft) moves into that history when it's replaced, good until its time was up. Anything the person didn't just cause (news, "changed elsewhere", a server's late refusal) never replaces a notice whose Undo is up: it waits for that notice's time to end, then shows for its own; a refusal of the very action whose notice is up takes its place at once. Under a sheet (Settings, Add account, "Delete label?") every notice waits for the sheet to close. One waits at a time, the newest; it takes only an empty place (or, as a sheet closes, one with no Undo), never the person's newest; a waiting hold keeps its deadline, and its undo stays Z's even if it never shows. Each bulk action keeps its own count of what didn't change, and its "3 of 5 couldn't be" carries Undo only while that action is still the newest.

## Appearance

Settings › Appearance applies to every layout, live, and persists; "Reset appearance" puts mode, accent, page, text size and the layout's density back. A small preview in the sheet shows the look on the page tone: an unread row under the cursor, a read row, a focused button and selected text. No free-form colour picker (a follow-up).

- **Mode**: System, Light, Dark.
- **Accent**: eight hues plus a neutral Ink, each tuned separately for light (deep enough to read as text on every page tone) and dark (lighter, a touch less chroma). Swatches sit in 32 pt targets, the current one ringed with a check and named after the row.
- **Page**: four tones, each with its own dark variant; the greys, the right column, avatars and overlays take their hue from the tone. Each is its colour and its name, since the light pages differ by a breath.
- **Keys**: Settings opens on its body (nothing armed; arrows scroll); Tab walks the controls in order; every choice, the swatch rows included, is one Tab stop whose arrows pick; Escape closes.
- **The system's settings**: Increase Contrast takes a stronger step for every grey, hairline, fill and accent (`Look::contrast`); Reduce Motion is Rune's (travel snaps, fades stay short). Headless: `RUNE_INCREASE_CONTRAST=1`, and `INBOX_REDUCE_MOTION=1` because Rune has no capture switch for motion.
- **Dates**: every instant is read in the person's zone with that instant's rules (daylight saving), times follow the system's 12- or 24-hour setting, and at each minute the app checks the day, the zone and that setting, asking the list again when one changed (day headings, "Today", weekday names). Headless: `TZ`, `INBOX_NOW` (an RFC 3339 instant that moves on with the run) and `INBOX_HOUR12`.
- **Density**: compact, default, roomy: one-line rows of 36, 40 and 46 pt.
- **Text size**: 90, 100, 110, 125%. It's Rune's UI zoom (`cx.zoom`), so type, rows, controls and the band scale together; the frame is laid out in the zoomed points.

| Accent (OKLCH) | Light | Dark |
|---|---|---|
| Indigo (default) | 0.515 0.15 268 | 0.72 0.12 268 |
| Blue | 0.51 0.134 247 | 0.73 0.13 245 |
| Teal | 0.50 0.085 196 | 0.75 0.10 192 |
| Green | 0.495 0.125 150 | 0.75 0.14 150 |
| Amber | 0.515 0.115 62 | 0.80 0.135 74 |
| Vermilion | 0.53 0.18 36 | 0.72 0.16 40 |
| Rose | 0.53 0.178 8 | 0.73 0.14 5 |
| Violet | 0.525 0.17 302 | 0.73 0.14 302 |
| Ink | 0.30 0.005 285 | 0.88 0.004 285 |

| Page (OKLCH) | Light | Dark |
|---|---|---|
| Paper (default) | 0.988 0.0015 95 | 0.178 0.003 285 |
| White | 1.0 0 0 | 0.150 0 0 |
| Mist | 0.976 0.006 245 | 0.188 0.011 255 |
| Sand | 0.972 0.009 82 | 0.182 0.008 65 |

The kit is `Kit::from_palette_focus` seeded with the page, text and accent, with the app's tokens laid over it, so rune-kit's own controls follow the look. The view sets the look once per run (`theme::set`); memos that cache drawn parts key on it.

## Accounts

Settings opens on Accounts, above Layout and Appearance. With only the demo mail it's one line ("The mail here is a demo.") and Add account. Otherwise each account is a row: its initial chip, name, kind ("IMAP", "Google") and "Read-only", then its address and where its mail stands in plain words (up to date at a time, syncing with a count, offline, sign-in needed, certificate problem; problems in the danger red), with Sync now (Sign in again when a Google grant lapsed) and Remove. The address and the state share one line when both fit; when they don't, the state takes a line of its own under the address, which is never cut short to make room for it. Remove stays available while Sync now is checking; removing cancels the check. Remove grows into its confirm in place: the row takes a dim red tint, one line says what happens, Cancel and a red Remove. "Accounts are read-only for now." sits beside Add account.

Add account takes the Settings sheet's place, so the sheet's height springs between the two; Escape goes back to Settings. A Kind chooser (IMAP, Google) leads. IMAP asks only for the email and the password. The server follows from the address (the big providers' own, else imap. and the domain), the username is the address, port and security keep their defaults; all of it shows as one quiet "Server settings" line ("imap.fastmail.com · 993 · TLS") that opens on a press, or by itself when a problem names one of them or the server can't be reached, refuses or isn't trusted. The account's name is in there too. Test connection before Add account. Google is an optional account name and a full-width "Sign in with Google" button in the form (the ink's fill, no logo or brand colours); then "Continue in your browser." with Cancel in the foot; only when the browser can't hand the sign-in back does a sentence and a field for the address appear, with Continue. A problem with a field is one sentence under it in the danger red, the field marked; a connection's problem is one sentence beside the buttons; never a banner. The form doesn't explain the interface.

While the mail is the demo's, Add account sits in sight, one press from the form (the right column's foot, the band where there's no column, the drawer's foot); it goes once an account is added. Google's button is disabled with "Sign-in with Google isn't set up on this computer." when no configuration is found (INBOX_GOOGLE_OAUTH_CONFIG, else `google_oauth_config` in the app's prefs.json, else `~/.config/inbox-dev/google-oauth.env`).

An empty list whose accounts are still on their first sync or first download says so in its empty line ("Syncing Work…", "Waiting for Work to be reachable.", "Work needs to be signed in again.") instead of "Nothing here".

Read-only shows quietly where the account is named: the reader's byline, the drawer and Settings. Refused actions aren't offered (rows' hover actions, toolbars, keys, the command menu).

A message's text shows as the engine has it, each message on its own as it arrives: quiet bars at the body's line height while it loads (as many as its text part's size suggests, three when unknown), the text, or "Couldn't load this message." with the reason and Try again. The newest message, the one the engine reads first (the newest unread) and any the person unfolds show in full; the rest stay folded to a line. When six or more messages come before the one the engine reads first, the conversation opens on it, with the folded message before it just under the action line. Earlier messages that arrive while a conversation is open (a conversation still being indexed) appear above without moving what's on screen. Until the conversation's headers arrive (a local read) the reader shows nothing in their place, so a conversation fetched ahead opens with no loading state at all; the reader anchors its scroll so text arriving above doesn't move what's on screen. A row not yet sent holds its place at the row's height.

A message with sender HTML shows it in place of its text, laid out at the reader's measure in the app's font and colours where the mail sets none (and where it only colours or picks fonts for its text: those replies follow the app). In dark mode, mail designed for a light page sits on a square band of the light page's own tone that reaches the reader column's edges, dimmed a touch; mail designed for dark, or aware of it, sits on the dark page. No cards. Remote images stay blocked; the message's header line says "Images hidden · Show", and Show loads that message's images (https only). A hovered link's address shows small at the reader's lower left. The command menu has "Show plain text" (and back) and "Open in browser" for the open conversation's HTML message. When the renderer would show a message worse than its text, the text shows.

While a Google account downloads older mail after a new-mail check confirmed the newest is in, its line says "Up to date · downloading older mail"; Sync now stays available then and reads "Checking…" until the check answers. No progress bar for what's fetched ahead.

## The frame

One window, one place at a time. The list, a conversation, a new message and search each take the whole window left of the right column and swap in one frame (`shell/zen.rs`; what else the list's place can hold is in `shell/places.rs`).

- **Band** (`theme::HEAD`, 84): a 40 pt strip for the traffic lights, then one row of controls; all of it drags the window. Under 520 pt of window height it's one 52 pt row past the lights, carrying an open conversation's subject. The folders' glyph stands over the rows' unread dots and the first word over their senders. Search and New message end the list's band, and Settings where there's no right column.
- **Tabs**: an inbox shows its splits, Important (mail from people), Feed (the newsletters not read yet, one calm list to read: an issue read stays while the person is on the Feed and is in Other the next time they come to it; nothing moves on the server) and Other (the rest, by the engine's bulk evidence: `PresetId::Splits`), then the pinned labels. An issue opened from the Feed is set to be read: type a size up on a wider measure, and no reply box at its end (R still replies). Then the person's own splits, each a saved search over that inbox in the order made (⌘K's "New split: “from:github.com”" under "Search mail for …", or "Make this search a split"), named from their words ("Github", "Invoice"), its count the unread that match, never hidden; one shows its conversations newest first under the tabs, the band unchanged; "Rename this split" and "Remove this split" (with Undo) are in ⌘K on it. The current tab is stronger text only; counts are unread, quiet, and shown only when they're true: none during a first download (nor its "3 of 206"; they come the moment it's whole), and none beside the splits while a pinned label is on screen. A split with nothing in it hides unless it's the one on screen. The count of the split on screen moves in the frame a conversation is done with or read. Anywhere else the place's name takes the tabs' room. An account chosen in the drawer keeps its splits. Labels pin from the command menu or the drawer's right-click. Each split keeps its cursor when Tab leaves it, and Tab steps on from one that's been emptied. Mark all as read in a split is the split's; a place's, in the drawer, is all of it.
- **List**: the full width; one 40 pt line a conversation (36 compact, 46 roomy): the unread dot, who it's from in 200 pt (with how many messages), the subject and the message's start in the same type a tone back, marks only when true (attachment, star, a draft or a message on its way), the account's letter only where several accounts' mail is listed, then (from 1,000 pt of list, where an account has several addresses) which of them it came to in one 116 pt column, its domain or the part before the @ where two share one, the time right-aligned in tabular figures. Sender and subject 14.5/20; unread is the dot and the sender at 510 against 400, nothing bolder. No rules between rows. Days are quiet words with 22 pt over them. A row's fill is the one sign of the cursor: ink at 7.5%, radius 8, no bar, no ring. The pointer moves the cursor as a key does; a row moving under a still pointer doesn't. Under the pointer Done and Remind me take the time's place, and up to two of the person's own actions join them (Send to OpenCode, once OpenCode is connected; the first two that ask), in the same style; nothing else moves, and a right-click has the rest. Where nothing can hover (a touch screen) none is there.
- **Edges** (`theme::frame`): fills 16 pt in, the dot's centre at 42, text at 60, the last character 34 from the edge; narrower under 760; the band, headings, search and the lines over the list share them.
- **Right column** (280 pt, from 1,080 pt of window; hidden with ⌘\ and kept so): a step of neutral ground (`Ink::sidebar`), the person the conversation is with, never the person themself under any of their addresses (someone else in it, else no one), their address, and up to six of the latest conversations with them, one a subject, from the engine's index (asked once the cursor rests, never while searching); then the accounts by name and Settings at its foot. It stays in place in a conversation; in a new message it's the first recipient. Nothing shows while it's being found. A conversation opened from it goes back to the row it was opened from.
- **Conversation**: over the list, which stays as it was underneath, out of reach of the keys, the pointer and assistive technology; Esc is back on the same row. A centred column (720, designed mail up to 800; in a window only too narrow for the right column it stays where that would leave it): the subject at 26, its account and how many messages, then the messages. Space parts them, never a rule: folded ones are one 36 pt line, "New" is a quiet word. A message's own reply, forward and more show under the pointer, the keys or the cursor. The band has Back, Done, Remind me (where the account can), More and "4 of 29" with its steps. J and K go on reading; Done, Delete and a move out of the place open the next conversation; Z brings back what went, and opens it again while reading.
- **Reply**: "Reply to Ana" is a line of the page; it opens as the next message in the same column, with no box, and fills what the conversation leaves so Send sits at the page's foot.
- **New message**: a page in the same place. To and From are rows with a 48 pt label and no rules, recipients are names in the line (their fill and mark come under the pointer or the keys; a bad address is red), the subject is in the heading's type, the message fills the page, Send at its foot. ⌘↩ sends, ⇧⌘↩ sends a reply and marks its conversation done: one notice for as long as it's held, and Z takes back both and opens the reply.
- **Folders**: a drawer over the list from the left, opened by the glyph or ← and closed by Esc or → or a press outside: the places with the pair of keys that goes to each, the accounts, the labels or folders, then the account's state and Settings. No account tiles. An open account's labels come after every account, under its name; G L opens it on the first label, every account's where none is in view. J, K and the arrows move over the rows, which scroll to them, Return goes. Rows being dragged open it, undimmed, to drop on.
- **Command menu** (⌘K): every action with its keys at the right as quiet words, found by other words too ("archive" finds Mark done, "snooze" Remind me). A name lists that person's four latest conversations and all their mail, above every command but those with a word that is what's typed (where no one found is called that, a word that starts so). Results name whoever else the conversation is with, never the person.
- **What's seen is what's acted on**: a menu or the command menu acts on the conversation it was opened on; when that has left, "That conversation isn't here any more." and nothing is done. A key never acts on a row scrolled out of sight: it brings it back, and the next press acts. Mail arriving never pushes the cursor's row out of sight. A field that isn't on screen never takes the keys: a reply whose conversation goes is put away, saved.
- **A new message covers the list**: the command menu and the letters do nothing to the row behind it.
- **Search** (/): the band holds the field; under it one line of words, where to look and the filters, the chosen ones stronger, folding to Filters where they don't fit. Results are the list's own rows under "Top results" and months, matched words tinted, newest first under their days. / in a conversation opened from the results goes back to the field, its words selected.
- **Drafts and Scheduled**: the list's own one-line rows ("To Ana"), with what stopped a draft from going in red. From a conversation opened there J and K go to the next draft's, and the keys act on the conversation shown.
- **Reminders** (H): the conversation leaves the inbox until a time (the engine's snooze) and comes back unread at the top. The time is a preset or typed ("in 3 hours", "fri", "dec 5 14:00", "tomorrow 9"; Send later reads the same), and words that aren't a time ahead say so. With conversations picked it's set on each. In Reminders, Done, Delete and Move back to inbox let the reminder go and H changes its time. A folder account needs a folder named "Snoozed by Inbox".
- **Rules** (Settings › Rules, ⌘K "New rule", or a sentence typed in ⌘K: "when a receipt arrives, label it Receipts and mark it done" offers "New rule: A receipt → Label Receipts, mark done"): a sheet like Add account's, the sentence at its top read again at every change into When rows (From, To, Subject has, Mentions, Is a kind of mail, Mailing list, Has a file) and Then rows (Label, Mark done, Star, Mark as read, Remind me), each editable by hand; under them what it matches in the inbox now, with five of them, and "Also do this to these 14 now". A rule only does what Undo takes back. It acts on new mail as it arrives, on this Mac, by plain matching (no model per message); Settings › Rules lists the rules with On | Off and Edit, and "Recently" what they did with Undo for a day. Words not understood are named under the sentence ("Not understood: “delete it”").
- **Trash and Spam**: only what's true there is offered, in menus, hover, the picks' band and drops, as the engine does it: ⇧E moves it to the inbox, out of Trash or Spam; a move to a label or folder takes it out too; Delete in Spam is to Trash. On Gmail there's no Done in either, nor Delete in Trash anywhere; the key says where the mail is ("It's in Trash. ⇧E moves it to Inbox.").
- **A message that didn't go** is in Drafts ("Not sent", with why) and in a notice that names it; it never takes the window or the keys. Opened, the draft says why.
- **Empty places**: one quiet line on the pane's optical centre, nothing else.
- **Narrow**: usable to 640. Under 520 (a phone's browser) rows take two lines, controls are 40 pt, keys aren't shown, and Settings is at the drawer's foot.
- **Accounts in trouble**: one line under the band with its one action; the drawer's foot has the rest.
- **Picking**: X, Shift-J/K, Shift-click, ⌘-click, ⌘A; a check takes the dot's place and a line under the band has the count and the actions. In a split, "Select all" is that split's conversations (one by one, `SubmitMailKeys`), never the engine's whole-mailbox action.
- **Motion**: none between places, the drawer and the command menu included (what a pane holds lands with it); a notice takes another's place in a frame; no text fades through text.

### Keys

| Key | Does |
| --- | --- |
| J K, ↓ ↑ | Next, previous |
| ↩ O | Open; in a conversation ↩ replies to all and O opens or folds a message |
| E, ⇧E | Mark done, back to the inbox |
| H, B | Remind me (B as in Gmail) |
| R A F C | Reply, reply all, forward, new message |
| S, U | Star, read or unread |
| #, ! | Delete, mark as spam (in Spam: not spam, as ⇧E is) |
| X, ⌘A | Select, select all |
| L V | Label, move |
| Z, ⇧Z | Undo, redo |
| / , ⌘K | Search, command menu |
| Tab, ⇧Tab | Next, previous tab (the list has the keys) |
| ← | Folders |
| G then I S D T E ! # H L | Inbox, Starred, Drafts, Sent, All mail or Done, Spam, Trash, reminders, labels (G A too, for All mail, as in Gmail) |
| Space | Page; on to the next conversation at the end |
| ⌘↩, ⇧⌘↩ | Send, send and mark done |
| Y M D | Answer an invitation, only with the keys on its answers |
| An action's own key | That action, on the row under the pointer or the picks (never one of the keys above) |
| ? | Keyboard shortcuts: every key the place has, from the same table (Escape or ? closes) |

## Words for states

One set of words for an account that isn't syncing and a message that's waiting, wherever they show (the drawer's foot, Settings' account rows, Sent's strip, a conversation's sent block). They're written once, in `apps/desktop/src/words.rs`: call `words::trouble`, `words::trouble_acts` and `words::waiting` rather than wording them again, and change them there.

- **An account's trouble** (`Account.trouble`), then " · trying again at 9:52 PM" when the engine has a next try:
  - Offline: "Offline since 9:40 PM" (a weekday or date once it isn't today, as list rows show).
  - The server can't be reached (the engine's `serverUnreachable`): "Can't reach Gmail since 9:40 PM", the server named as the account knows it.
  - Sign-in: "Needs to be signed in again" (red; Sign in again beside it).
  - Certificate: "The server's certificate isn't trusted" (red).
  - Server refusing: "The server has refused Inbox since 9:40 PM".
  - Rate limited: "The server asked Inbox to slow down".
  - Unavailable: "The server has been unavailable since 9:40 PM".
  - Storage: "Mail couldn't be saved on this Mac" (red).
  - Other: "Not syncing since 9:40 PM".
- **Offline and not syncing are two states, each with one wording.**
  - Offline is the Mac without a network: "Offline" as the short form (the drawer's foot, an account's row), `trouble`'s "Offline since 9:40 PM" with a time, and `OFFLINE_LINE`, "You're offline. Mail comes in when you're back online.", where a line says why mail isn't here (the band's line below the sidebar's width, a conversation not downloaded yet, once). Never the server's fault while offline.
  - Not syncing is the network up and the account's server refusing, unavailable or not answering: `trouble`'s sentence with its time everywhere it's said in full (Settings' account row too: never "Couldn't sync. Trying again soon"), "Not syncing" only as the foot's short form when the sentence doesn't fit.
- **A message past its hold that hasn't gone** (`Outgoing.waiting`), with Try now and Edit:
  - It goes by itself when it can: "Waiting to send · offline"; "Waiting to send · the server isn't answering · trying again at 9:52 PM"; "Waiting to send · the server refused it · trying again at 9:52 PM"; "Waiting to send · the server asked Inbox to slow down"; "Waiting to send · trying again at 9:52 PM" when there's no reason, "Waiting to send" when there's neither.
  - Only when the person must fix something, "Couldn't send" and what to fix, in red: "Couldn't send · sign in to this account again in Settings › Accounts"; "Couldn't send · there's no space left on this Mac to keep it".
  - Automatic sending off ("manual"): "Waiting to send · it won't go by itself", with Try now beside it.
  - The engine looking in Sent: "Checking whether it went".
  - In the hold it's "Sending…" with Undo, as before.

## Words

One voice, a copy editor's: plain sentences, sentence case, no blame, nothing that explains the interface, and every error says what happened and what to do. Native menus (the menu bar, pop-up and context menus) and native alert buttons follow macOS's title case; everything the app draws is sentence case. US spelling ("organize", "labeled"). One name for each thing:

| Thing | Say | Not |
| --- | --- | --- |
| The app | Inbox | the app |
| This computer | this Mac | this computer |
| The account's server | the server, or its name where it's known ("Can't reach Gmail") | the mail server, the request, the provider |
| A thread | conversation | thread |
| Gmail's labels / IMAP's folders | label on Gmail, folder elsewhere | |
| Gmail's every-message box | All mail | All Mail |
| Junk | Spam (the mailbox and the folder that holds it) | Junk |
| Removing mail | Delete (it goes to Trash) | Bin |
| Signing in again | "Needs to be signed in again"; the button "Sign in again" | Sign-in needed |
| A changed certificate | "The server's certificate isn't trusted" | Certificate problem |
| Getting new mail now | Check for new mail | Sync now |
| Writing a new one | New message | Compose |
| Done with a conversation | Mark done; Done on a button; "Marked done"; a folder account's Archive place is Done, Gmail's All mail keeps its name | Archive (the command menu still finds it by that word) |
| Unwanted mail | Mark as spam; "Marked as spam"; Not spam, "Moved to Inbox"; Spam | Junk |
| Out of the inbox until a time | Remind me; Reminders | Snooze |
| A password made for Inbox | app password | app-specific password |
| An address missing a part | not a complete address | not a whole address |
| Done on the phone or the web | elsewhere | on another device |
| A send that may not have gone | Not sure it was sent | Not sent?, Not sure this was sent |
| A message without one | (No subject) | (no subject) |
| The mail Inbox keeps on this Mac | the mail on this Mac; your mail | mail store, store, database |
| Google's OAuth client of the person's own | your own Google Cloud client | a Desktop app client with the Gmail API enabled (that's the how-to, beside the link) |
| No longer | anymore | any more |
| Microsoft's app of the person's own | your own Microsoft app registration; its "Application (client) ID" | Azure app, client |
| The addresses an account sends from (Gmail's send-as) | addresses you send from; the one new mail goes from is "Default" | identities, aliases, send-as |

### Which of your addresses

One rule for "me", across accounts and their send-as addresses (the frame owns rows, the reader agent owns the header; both follow it):

- **"me"** is the conversation's own account at its default address, and any address of an account that has only one. Nothing more is said then: "to me" stays short.
- **Another address of the same account** (one of six send-as addresses, not the default) is the address alone in the header: "to jordan@postbox.example", "cc sales@…" (never "me · " before it: the lead's round-17 rule). Rows have its telling part in their own column, and the whole of it for a screen reader.
- **The person as the author** is "Me", the address it's from beside it, quiet as anyone's is, where they have several.
- **Another of the person's accounts** is "me · <account>", the account by its name, or by its address when two accounts share a name.
- Settings › Addresses you send from lists every address with "Default" on one; an address Gmail hasn't verified (or no longer lists) is shown with why it can't be used, and never offered in From.

Engine reason codes ("serverUnreachable"), raw system errors and server reply codes never reach the screen; "IMAP", "SMTP" and port numbers appear only in an account's server settings.

## Light and dark

Dark is the same design in the other key: the same hierarchy, the same ideas of chosen, primary and raised, with only the lightness turned round. Anything that is a different idea in dark (a sunken cell where light raises one, a white slab where light uses ink) is a bug. The tokens are in theme.rs (`Ink`).

- **Raised** (menus, sheets, the switcher, the notice): one step off the page. Light floats it on a shadow; dark sets it a step lighter than the scrimmed page with an edge (`raised`, `edge`). No glow.
- **Chosen** (every segmented control, search's scope): a track a step below the page (`track`); the chosen cell a step above it with an edge (`chosen`, `chosen_edge`), its words full ink at 600, the others the secondary tone. With Increase Contrast the edge is 3:1 or more against the track.
- **Primary** (the one solid action of a surface: Send, Add your mail): ink with the page's colour on it in light; in dark a raised surface with full-ink words and an edge (`primary`, `on_primary`, `primary_edge`), never the brightest thing on screen. Strong secondary actions (Continue, Done, Add account) are the chip in both.
- **Increase Contrast** moves every pair the same way in both themes (`v(base, more)`): text 4.5:1, faint 3:1 or more, edges stronger.
- **The sender's colours** in formatted mail stay theirs; the HTML adaptation keeps them readable.

## Dates and times

Every date or time the app shows comes from `inbox_core::time::LocalClock` (`mail.clock()`), in one of these named forms. They are in the region's order, with English names and Latin digits, on the person's 12- or 24-hour clock, and the patterns come from the system's formatter (`time::Formats`). Nothing else formats a date itself; a new place picks one of these.

| Form | Says | Used for |
|---|---|---|
| `time` | "9:41 AM", "21:41" | Rows dated today and yesterday under their heading; a sent message's time; "trying again at …"; "Up to date at …"; the drawer's foot today |
| `list_date` | today's time, a weekday this week, "25 Nov" this year, "25 Nov 2025" before | Rows in every layout, bundles, search's "… to …", "since …", a message's date in a narrow reader |
| `full_date` | "Tue 25 Nov, 14:05", with the year outside this year | A message's header, Settings' "Last synced …", the drawer's foot on other days, a file's "from … · date", an invitation's start and end |
| `long_date` | "25 November 2026" | An all-day invitation; the demo's newsletters |
| `day_month` | "25 Nov" | The demo's attributions |
| `month_heading` | "November", "November 2025" | List day headings past this week, the date bubble |
| `span` | "Wednesday 26 November, 14:00–15:00" | An invitation within one day |
| `print_date` | "Wednesday 25 November 2026 at 9:24 PM" | Printing and exports: one form for every printed header (82); a message's exact time (its tooltip) |
| `mail_date` | "Wed, 25 Nov 2026 at 14:05" | Text that goes out in mail: a reply's attribution, a forward's header. Fixed and English, since others read it |

The words around them ("Today", "Yesterday", "Earlier this week", "since", "at") are in `inbox_core::list` and `words.rs`. A sender's own unparsed Date line is never shown as a date: an attached message whose Date can't be read says "Date unreadable" in its row's secondary line, with the line as written in the row's tooltip and spoken description.

## Keys not acted on

A key the person pressed does nothing only at these moments, each for the reason given. Anything else that drops a key is a bug. State ends each moment, never a clock, except the two marked timed.

1. **A field just asked for hasn't got the keys yet** (R, A, F, C, /, ⌘K, a click on Compose). Typing goes into that field, not to letter commands. The moment ends when the field has the keys, when its surface closes, or after two frames without it.
2. **The letter that opened a field, pressed again.** Its auto-repeat, or a second press before it came back up or before its field has the keys, is the same keystroke doubled. It does nothing, and any other key ends this.
3. **A held key's repeats,** except the moving keys (J, K, the arrows, N, P, Shift-J and Shift-K extending a range). Done, delete, star, mark, send and the other commands act once per press. The reader's Space pages on repeats but doesn't cross into the next conversation.
4. **Letters within 0.8 s of a refused field-opening command** (L, V, R, A, F, C or / that couldn't open, its line saying why). The person is mid-word, so only letters are dropped. The pause is the only signal here, so this one stays timed.
5. **The composer holds the keys:** its controls, its empty space, or the conversation behind it while it holds the person's words. Letters go into the message, and only Escape and ⌘ chords act otherwise.
6. **An input method's composition is open:** every key is the input method's.
7. **A sheet is over the mailbox** (Settings, add account), or search has found nothing: the mailbox behind takes no letter commands. On the search place's own controls (its scope, Close, the filter chips) letters go into its field, and other keys act only as Escape and ⌘ chords.
8. **Letters typed on a sheet's control, not a field.** On the add account form they go into its first field, and a Space or Return before that field has the keys is typing too. Elsewhere on a sheet (Settings' accounts, Google's step) the letters go nowhere, and the first Space or Return after them ends the word without pressing; the next one presses. The moment ends when the keys leave that control or another key is pressed (`accounts::Typing`).
9. **Space at a conversation's end while the reader is still moving** (a page's glide, or the conversation just opened, under 0.3 s ago): it neither pages nor crosses into the next one, so Return then Space never skips a conversation. Timed: being at rest is the only signal (`parts/thread.rs`, `SPACE_REST`).

## Key numbers

On the Paper tone (other tones keep the same lightness steps from their own page):

| Colour (OKLCH) | Light | Dark |
|---|---|---|
| Page | 0.988 0.0015 95 | 0.178 0.003 285 |
| The right column's ground | page − 0.016 | page + 0.025 |
| Raised (menus, notice) | 1.0 0 0 | page + 0.044 |
| Text | 0.235 0.004 285 | 0.94 0.003 285 |
| Muted | 0.455 0.004 285 | 0.75 0.004 285 |
| Faint | 0.565 0.004 285 | 0.615 0.004 285 |
| Hairline | ink at 8.5% | white at 8% |
| Hover / cursor (menus) | ink at 4% / 9% | white at 4.5% / 9.5% |
| The cursor's row (`selected`) | ink at 7.5% | white at 7.5% |

Contrast targets, met on all four tones in light and dark and on every fill text sits on (measured from the app's element trees across the tester's matrix): text and body at least 7:1, muted 4.5:1, faint 3:1, an accent 4.5:1 as text and 3:1 as the unread dot on any row fill. Faint is for what a person never needs to read to act (counts, times beside a heading); form labels and anything actionable take muted or text.
| Accent | the chosen accent | the chosen accent |

- Radii: rows, controls and drop targets 8; overlays 14; notice 12.
- Type (`theme::ty`): UI 13.5/19, controls 14/20, headings 13/18, meta 13/17 tabular, navigation 14/20 (600 current), tabs 15/20 at 450 (620 the current one), rows 14.5/20, previews in lists 14.5/20 a tone back.
- Notice: 420 by 46 pt, centred over the list 28 pt above the foot; its 2 pt bar empties over five seconds.
- A tab's count sits on its name's baseline (2 pt down from centred).
- A row is spoken once: its label is who, subject, date, then its state (unread, starred, draft, with attachments); the preview is its description, read after a pause; its parts and hover actions are out of the accessibility tree.

## Decisions noted

- Rune notes: a flex row sizes its children by their content, so rows give their columns fixed widths to keep one text edge; `memo::layout_size` is one frame late; sticky lines use `sticky_top` with `stuck_reveal`; hover swaps use `hover_group` with `group_opacity`.
