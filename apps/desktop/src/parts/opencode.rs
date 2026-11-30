//! Settings › OpenCode: the server new mail is read by, in the Accounts pattern (a name, a line
//! of state, one action), with the one sentence that says what goes to it. Off until Connect;
//! another server's address and password are typed here when this Mac's OpenCode isn't running.

use rune::{Anim, El, Tx, col, row, text};
use rune_kit::Kit;

use super::settings::{choice, setting};
use crate::host::Host;
use crate::mail::{Event, Mail};
use crate::theme::{self, ty, weight};
use crate::words as w;

/// A quiet text button (strong fills it), as the sheet's own.
fn button<S: Host>(
    k: &Kit,
    key: &str,
    label: &str,
    strong: bool,
    enabled: bool,
    event: Event,
) -> El {
    let i = theme::ink(k.dark);
    let mut b = row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(30.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .focusable(enabled)
        .focus_ring(2.0, 1.0, i.accent)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .cursor(rune::Cursor::Pointer)
        .child(
            text(label.to_owned())
                .font(if strong || !enabled {
                    ty::UI_MEDIUM
                } else {
                    ty::UI
                })
                .color(i.text)
                .a11y_hidden(),
        );
    if strong {
        b = b.fill(i.chip);
    }
    if !enabled {
        return b.disabled(true).layer_opacity(0.5);
    }
    k.interactive(b)
        .on_press_tx(move |s: &mut S, tx: &mut Tx| s.send(event.clone(), tx))
}

/// A field in the box Settings' own fields have (a signature's, the add account form's), so it
/// reads as something to type in even when it is empty.
fn boxed(k: &Kit, input: El) -> El {
    let i = theme::ink(k.dark);
    col()
        .grow(1.0)
        .min_w(140.0)
        .h(32.0)
        .px(10.0)
        .justify_center()
        .radius(8.0)
        .border(1.0, i.edge)
        .fill(i.page)
        .child(input)
}

/// One quiet line under the row: what is sent, or how it stands; a problem in the danger red.
fn note(k: &Kit, key: &str, words: String, problem: bool) -> El {
    let i = theme::ink(k.dark);
    let mut line = text(words)
        .font(ty::META)
        .color(if problem { k.c.danger.fg } else { i.muted })
        .wrap()
        .shrink();
    if problem {
        // Read as it appears: what to fix, not a passing status.
        line = line.role("alert");
    }
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(22.0)
        .px(24.0)
        .pb(4.0)
        .child(line)
}

pub fn section<S: Host>(k: &Kit, mail: &Mail) -> El {
    let i = theme::ink(k.dark);
    let state = mail.opencode();
    let status = state.status.clone().unwrap_or(inbox_api::OpenCode {
        on: false,
        model: None,
        models: Vec::new(),
        address: None,
        absent: false,
        problem: None,
        resumes_at_ms: None,
    });
    let model = status
        .model
        .as_ref()
        .map_or_else(String::new, |m| m.name.clone());
    let action = if status.on {
        Some(button::<S>(
            k,
            "opencode-disconnect",
            "Disconnect",
            false,
            !state.busy,
            Event::OpenCodeDisconnect,
        ))
    } else if state.remote {
        // The form below has the only one: Connect, to that server.
        None
    } else {
        Some(button::<S>(
            k,
            "opencode-connect",
            "Connect",
            true,
            !state.busy,
            Event::OpenCodeConnect,
        ))
    };
    // The Accounts pattern's first row: its name, and the one action.
    let mut c = col().key("opencode-section").w_full().gap(2.0).child(
        row()
            .key("opencode-row")
            .w_full()
            .h(48.0)
            .px(24.0)
            .gap(16.0)
            .center_y()
            .justify_between()
            .child(text(w::OPENCODE).font(ty::CONTROL).color(i.text))
            .children(action),
    );
    // What leaves this Mac, said the same way whether it is on or off.
    c = c.child(note(
        k,
        "opencode-sends",
        w::OPENCODE_SENDS.to_owned(),
        false,
    ));
    c = c.child(note(k, "opencode-asks", w::OPENCODE_ASKS.to_owned(), false));
    c = c.child(note(k, "opencode-drafts", w::OPENCODE_DRAFTS.to_owned(), false));
    if status.on {
        // What it is doing now: the model, or the free tier's end in its place.
        let now = mail.clock().now_ms;
        let line = match status.resumes_at_ms.filter(|t| *t > now) {
            Some(until) => Some(note(
                k,
                "opencode-state",
                w::opencode_limit(&mail.clock().time(until)),
                false,
            )),
            None => (!model.is_empty())
                .then(|| note(k, "opencode-state", w::opencode_sorting(&model), false)),
        };
        c = c.children(line);
        // Its registration or its answers are gone: said while it is on too, since nothing is
        // being sorted then.
        if status.absent {
            c = c.child(note(
                k,
                "opencode-absent",
                w::OPENCODE_NOT_RUNNING.to_owned(),
                false,
            ));
        }
        if let Some(address) = status.address.clone() {
            c = c.child(note(k, "opencode-server", address, false));
        }
        // The models the server offers, by name, the one in use in stronger text (as a tab is);
        // the line above names it.
        if status.models.len() > 1 && !model.is_empty() {
            let current = status
                .model
                .as_ref()
                .map(|m| (m.provider.as_str(), m.id.as_str()));
            let n = status.models.len();
            let mut group = col()
                .key("opencode-models")
                .w_full()
                .px(12.0)
                .role("radiogroup")
                .label(w::opencode_sorting(&model))
                .focus_group();
            for (at, m) in status.models.iter().enumerate() {
                let on = current == Some((m.provider.as_str(), m.id.as_str()));
                group = group.child(
                    choice::<S>(
                        k,
                        format!("opencode-model-{}", m.id),
                        m.name.clone(),
                        on,
                        (at, n),
                        Event::OpenCodeModel {
                            provider: m.provider.clone(),
                            id: m.id.clone(),
                        },
                    )
                    .w_full()
                    .justify_start()
                    .px(12.0)
                    .child(
                        text(m.name.clone())
                            .font(if on { weight(ty::UI, 510.0) } else { ty::UI })
                            .color(i.text)
                            .a11y_hidden(),
                    ),
                );
            }
            c = c.child(group);
        }
        return c;
    }
    // Off: why this Mac's own server isn't the way, or what it said when it was asked.
    if status.absent {
        c = c.child(note(
            k,
            "opencode-absent",
            w::OPENCODE_NOT_RUNNING.to_owned(),
            false,
        ));
    }
    if let Some(problem) = status.problem {
        c = c.child(note(
            k,
            "opencode-problem",
            w::opencode_problem(problem).to_owned(),
            true,
        ));
    }
    if !state.remote {
        return c.child(
            row().key("opencode-other").w_full().px(24.0).pb(8.0).child(
                button::<S>(
                    k,
                    "opencode-other-button",
                    w::OPENCODE_OTHER,
                    false,
                    !state.busy,
                    Event::OpenCodeRemote,
                )
                // Its words line up with the sentence above it, not its button's box.
                .ml(-12.0),
            ),
        );
    }
    // Another server: its address and password, then Connect.
    let address = rune::text_input(&state.address, ty::ROW)
        .key("opencode-address")
        .single_line()
        .w_full()
        .color(i.text)
        .caret(i.text, k.selection())
        .label("Address")
        .on_edit(|s: &mut S| &mut s.opencode_edit().address);
    let password = rune::text_input(&state.password, ty::ROW)
        .key("opencode-password")
        .single_line()
        .secure()
        .w_full()
        .color(i.text)
        .caret(i.text, k.selection())
        .label("Password")
        .on_edit(|s: &mut S| &mut s.opencode_edit().password);
    c.child(setting(
        k,
        "opencode-address-row",
        "Address",
        boxed(k, address),
    ))
    .child(setting(
        k,
        "opencode-password-row",
        "Password",
        boxed(k, password),
    ))
    .child(setting(
        k,
        "opencode-connect-row",
        "",
        button::<S>(
            k,
            "opencode-connect-to",
            "Connect",
            true,
            !state.busy,
            Event::OpenCodeConnect,
        ),
    ))
}
