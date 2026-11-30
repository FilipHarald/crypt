//! Settings › Agents: the person's own agents on this Mac, one row each in the Accounts pattern
//! (a name, one quiet button that copies the command). OpenCode and Claude Code are always
//! there; one that has connected, and any other agent that has, says when it was last used and
//! what it may do (`crate::agents` makes the calls).

use rune::{Anim, Color, El, Tx, col, el, row, text};
use rune_kit::Kit;

use super::remote::on_off;
use super::settings::{heading, setting};
use crate::agents::{Act, Agents, CLAUDE_CODE_ID, Client, Hook, May, OPENCODE_ID, RunState, Tool};
use crate::host::Host;
use crate::mail::{Event, Mail};
use crate::parts::rows::RowState;
use crate::theme::{self, ty};
use crate::words as w;

/// A quiet text button, as the sheet's own.
fn button<S: Host>(k: &Kit, key: &str, label: &str, act: Act) -> El {
    let i = theme::ink(k.dark);
    let b = row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(30.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .cursor(rune::Cursor::Pointer)
        .child(text(label.to_owned()).font(ty::UI).color(i.text).a11y_hidden())
        .on_press_tx(move |s: &mut S, tx: &mut Tx| s.agents_act(act.clone(), tx));
    k.interactive(b)
}

/// One agent: its name, "Last used …" under it once it has connected, Copy setup at the right
/// for the two Inbox has a setup for, then (connected) its two choices.
fn agent<S: Host>(k: &Kit, mail: &Mail, agents: &Agents, key: &str, name: &str, tool: Option<Tool>, client: Option<&Client>) -> El {
    let i = theme::ink(k.dark);
    let used = client.and_then(|c| c.seen_ms).map(|ms| w::last_used(&mail.clock().list_date(ms)));
    let who = col().grow(1.0).min_w(0.0).gap(1.0).child(text(name.to_owned()).font(ty::CONTROL).color(i.text).truncate()).children(used.map(|u| text(u).font(ty::META).color(i.muted).truncate()));
    let copy = tool.map(|tool| {
        let label = if agents.copied(tool) { w::COPIED } else { w::COPY_SETUP };
        button::<S>(k, &format!("{key}-copy"), label, Act::Copy(tool)).label(format!("{label}, {name}"))
    });
    let mut c = col().key(key.to_owned()).w_full().child(row().key(format!("{key}-row")).w_full().min_h(48.0).px(24.0).gap(16.0).center_y().justify_between().child(who).children(copy));
    let Some(client) = client else { return c };
    for (may, label, part) in [(May::Send, w::CAN_SEND, "send"), (May::Manage, w::CAN_MANAGE, "manage")] {
        let id = client.id.clone();
        let choice = on_off::<S>(k, &format!("{label}, {name}"), agents.may(client, may), move |s, on, tx| s.agents_act(Act::Set(id.clone(), may, on), tx));
        c = c.child(setting(k, &format!("{key}-{part}"), label, choice));
    }
    c
}

pub fn section<S: Host>(k: &Kit, mail: &Mail, agents: &Agents) -> El {
    let i = theme::ink(k.dark);
    let mut c = col().key("agents-section").w_full();
    c = c.child(heading(k, "agents-heading", w::AGENTS));
    c = c.child(row().key("agents-note").w_full().min_h(22.0).px(24.0).pb(4.0).child(text(w::AGENTS_NOTE).font(ty::UI).color(i.muted).wrap().shrink()));
    let clients = agents.clients.as_deref().unwrap_or_default();
    // The two with a setup, always, in this order; then any other that has connected.
    for (id, name, tool) in [(OPENCODE_ID, w::OPENCODE, Tool::OpenCode), (CLAUDE_CODE_ID, w::CLAUDE_CODE, Tool::ClaudeCode)] {
        let client = clients.iter().find(|c| c.id == id);
        c = c.child(agent::<S>(k, mail, agents, &format!("agent-{id}"), name, Some(tool), client));
    }
    for client in clients.iter().filter(|c| c.id != OPENCODE_ID && c.id != CLAUDE_CODE_ID) {
        c = c.child(agent::<S>(k, mail, agents, &format!("agent-{}", client.id), &client.name, None, Some(client)));
    }
    c = c.children(hooks(k, mail, agents));
    if let Some(p) = &agents.problem {
        c = c.child(row().key("agents-problem").w_full().min_h(30.0).px(24.0).pb(6.0).center_y().child(text(p.clone()).font(ty::UI).color(k.c.danger.fg).role("alert").wrap().shrink()));
    }
    c
}

/// How a hook's last run went, in one line, and whether it's a problem.
fn last_run(mail: &Mail, hook: &Hook) -> (String, bool) {
    if hook.off {
        return (w::HOOK_OFF.to_owned(), false);
    }
    let Some(run) = &hook.last else { return (w::HOOK_NOT_RUN.to_owned(), false) };
    let time = run.at_ms().map(|ms| mail.clock().list_date(ms)).unwrap_or_default();
    let result = run.result.as_deref().unwrap_or_default();
    let line = match run.state {
        RunState::Done => w::hook_ran(&time),
        RunState::Running => w::HOOK_RUNNING.to_owned(),
        RunState::Retrying => w::hook_retrying(result),
        RunState::Waiting | RunState::Other => result.to_owned(),
        RunState::Unsure => w::hook_unsure(&time),
        RunState::Failed => w::hook_failed(&time, result),
    };
    // A part that wasn't given leaves no stray separator behind.
    (line.trim_end_matches(" · ").trim_end().to_owned(), run.state == RunState::Failed)
}

/// "When mail comes in": each hook with how its last run went, or why hooks.json can't be used.
/// Nothing at all while there are neither. Agents and the file change them; nothing here does.
fn hooks(k: &Kit, mail: &Mail, agents: &Agents) -> Option<El> {
    if agents.hooks.is_empty() && agents.hooks_problem.is_none() {
        return None;
    }
    let i = theme::ink(k.dark);
    let mut c = col().key("agents-hooks").w_full();
    c = c.child(row().key("agents-hooks-heading").w_full().px(24.0).pt(12.0).pb(2.0).child(text(w::HOOKS_HEADING).font(ty::META).color(i.muted).role("heading")));
    if let Some(p) = &agents.hooks_problem {
        return Some(c.child(row().key("agents-hooks-problem").w_full().min_h(30.0).px(24.0).pb(6.0).center_y().child(text(p.clone()).font(ty::UI).color(k.c.danger.fg).wrap().shrink())));
    }
    let mut list = col().key("agents-hook-list").w_full().role("list");
    for (n, hook) in agents.hooks.iter().enumerate() {
        let (line, problem) = last_run(mail, hook);
        let who = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(1.0)
            .child(text(hook.name.clone()).font(ty::CONTROL).color(i.text).truncate().a11y_hidden())
            .children((!line.is_empty()).then(|| text(line.clone()).font(ty::META).color(if problem { k.c.danger.fg } else { i.muted }).truncate().a11y_hidden()));
        let label = if line.is_empty() { hook.name.clone() } else { format!("{}, {line}", hook.name) };
        list = list.child(row().key(format!("agents-hook-{n}")).role("listitem").label(label).w_full().min_h(48.0).px(24.0).center_y().child(who));
    }
    Some(c.child(list))
}

/// Contributed commands shown under the pointer on a row (contributed.rs), the first two: their
/// short words in Done and Remind me's size, radius, hover fill, tooltip and key hint. Each acts
/// on its row (alone, while others are picked), as Done does. None where there are none.
pub fn hover_buttons<S: Host>(k: &Kit, mail: &Mail, key: &inbox_api::Key) -> Option<El> {
    let entries = crate::contributed::hovering(mail);
    if entries.is_empty() {
        return None;
    }
    let i = theme::ink(k.dark);
    let mut r = row().key("quick-more").center_y();
    for e in entries {
        let words = e.hover.clone().unwrap_or_default().into_owned();
        let name = e.name.clone().into_owned();
        let (target, id) = (key.clone(), e.id.clone().into_owned());
        let mut b = row()
            .key(format!("quick-{id}"))
            .role("button")
            .label(name.clone())
            .help(name)
            .h(28.0)
            .px(8.0)
            .center()
            .radius(7.0)
            .hover_motion(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
            .cursor(rune::Cursor::Pointer)
            .child(text(words).font(ty::META).color(i.muted).a11y_hidden());
        if let Some(hotkey) = e.key {
            b = b.shortcut_hint(crate::keys::label(&hotkey));
        }
        let b = b.on_press_tx(move |s: &mut S, tx: &mut Tx| {
            let inner = Box::new(Event::Contributed(id.clone()));
            let event = if s.mail().picking() { Event::Alone(target.clone(), inner) } else { Event::Bound(target.clone(), inner) };
            s.send(event, tx);
        });
        r = r.child(k.interactive(b));
    }
    Some(r)
}

/// `more` before Done and Remind me (`quick`), on the row's own colour, so the words under them
/// don't show through; a short fade at its start, as the preview's own end fades. It sits over
/// the row's end as Done and Remind me do: nothing on the row moves.
pub fn beside(k: &Kit, more: Option<El>, quick: El, state: RowState) -> El {
    let Some(more) = more else { return quick };
    let i = theme::ink(k.dark);
    let fill = match state {
        RowState::Rest => Color::TRANSPARENT,
        RowState::Selected => i.hover,
        RowState::Focused => i.selected,
    };
    let right = std::f32::consts::FRAC_PI_2;
    let fade = el().w(24.0).h_full().linear_gradient(right, [(0.0, i.page.alpha(0.0)), (1.0, i.page)]).child(el().w_full().h_full().linear_gradient(right, [(0.0, fill.alpha(0.0)), (1.0, fill)]));
    let buttons = row().h_full().center_y().fill(fill).child(more).child(quick);
    row().key("quick-all").h_full().center_y().child(fade).child(row().h_full().fill(i.page).child(buttons))
}
