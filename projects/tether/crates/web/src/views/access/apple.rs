//! The Apple ID that tetherd signs iPhone apps with. tetherd runs the sign-in
//! and keeps the session (crates/server/src/signing.rs). The page only shows
//! where it is and passes the password and code on.

use leptos::prelude::*;
use protocol::{Request, Signing, Team, Topic};

use super::style;
use crate::app::Global;
use crate::link::ServerStoreFields;
use crate::ui;
use crate::ui::action::use_action;
use crate::ui::button::{Button, Tone};
use crate::ui::dropdown::{Choice, Dropdown};

/// The Settings row's line about signing.
pub(super) fn summary() -> Signal<String> {
    let link = expect_context::<Global>().link;

    link.follow(|| Some(Topic::Signing));

    Signal::derive(move || {
        link.server.signing().with(|signing| match signing {
            None | Some(Signing::SignedOut { .. }) => {
                "Not set up. Needed to install on iPhones.".to_owned()
            }
            Some(Signing::SigningIn { email }) => format!("Signing in as {email}"),
            Some(Signing::Code { email, .. }) => format!("{email} needs a code from Apple"),
            Some(Signing::SignedIn { email, teams, team }) => {
                match teams.iter().find(|known| Some(&known.id) == team.as_ref()) {
                    Some(team) => format!("{email} · {}", team.name),
                    None => format!("{email} · no team picked"),
                }
            }
        })
    })
}

#[allow(unreachable_pub)]
#[component]
pub(super) fn AppleId(open: RwSignal<bool>) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let signing = Memo::new(move |_| link.server.signing().get());
    let (stopping, stop) = use_action(None, move |()| link.call(Request::SignOut));

    move || match signing.get() {
        None | Some(Signing::SignedOut { .. }) => view! { <SignIn open /> }.into_any(),
        Some(Signing::SigningIn { email }) => {
            view! {
                <span class=ui::style::hint>{format!("Signing in as {email}.")}</span>
                <div class=style::foot>
                    <Button busy=stopping on:click=move |_| stop.run(())>
                        "Stop"
                    </Button>
                </div>
            }
                .into_any()
        }
        Some(Signing::Code { pending, texted, phones, error, .. }) => {
            view! { <Code pending texted phones error /> }.into_any()
        }
        Some(Signing::SignedIn { email, teams, team }) => {
            view! { <SignedIn open email teams team /> }.into_any()
        }
    }
}

#[allow(unreachable_pub)]
#[component]
fn SignIn(open: RwSignal<bool>) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let email = NodeRef::<leptos::html::Input>::new();
    let password = NodeRef::<leptos::html::Input>::new();
    let failed = Memo::new(move |_| {
        link.server.signing().with(|signing| match signing {
            Some(Signing::SignedOut { error }) => error.clone(),
            _ => None,
        })
    });
    let (signing_in, sign_in) = use_action(None, move |()| {
        let email = email
            .get_untracked()
            .map(|input| input.value())
            .unwrap_or_default();
        let field = password.get_untracked();
        let password = field.as_ref().map(|input| input.value()).unwrap_or_default();

        // The password goes to tetherd once, and the page does not keep it either.
        if let Some(field) = field {
            field.set_value("");
        }

        link.call(Request::SignIn { email, password })
    });

    view! {
        <form on:submit=move |event| {
            event.prevent_default();
            sign_in.run(());
        }>
            <span class=ui::style::hint>"Apps signed with a free account run for 7 days."</span>
            {move || {
                failed.get().map(|error| view! { <span class=style::error>{error}</span> })
            }}
            <label class=ui::style::field>
                "Apple ID" <input node_ref=email type="email" autocomplete="username" required />
            </label>
            <label class=ui::style::field>
                "Password"
                <input
                    node_ref=password
                    type="password"
                    autocomplete="current-password"
                    required
                />
            </label>
            <div class=style::foot>
                <Button on:click=move |_| open.set(false)>"Cancel"</Button>
                <Button submit=true tone=Tone::Blue busy=signing_in>
                    "Sign in"
                </Button>
            </div>
        </form>
    }
}

#[allow(unreachable_pub)]
#[component]
fn Code(
    pending: bool,
    texted: Option<protocol::Phone>,
    phones: Vec<protocol::Phone>,
    error: Option<String>,
) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let code = NodeRef::<leptos::html::Input>::new();
    let (checking, check) = use_action(None, move |()| {
        let code = code.get_untracked().map(|input| input.value()).unwrap_or_default();

        link.call(Request::SigningCode { code })
    });
    let (sending, send) = use_action(None, move |phone: Option<u32>| {
        link.call(Request::ResendCode { phone })
    });
    let (stopping, stop) = use_action(None, move |()| link.call(Request::SignOut));
    let sent_to = match &texted {
        Some(phone) => format!("Enter the code Apple texted to {}.", phone.number),
        None => "Enter the code Apple showed on your other devices.".to_owned(),
    };
    let ways = phones
        .into_iter()
        .map(|phone| {
            view! {
                <Button quiet=true busy=sending on:click=move |_| send.run(Some(phone.id))>
                    {format!("Text {}", phone.number)}
                </Button>
            }
        })
        .collect_view();

    view! {
        <form on:submit=move |event| {
            event.prevent_default();
            check.run(());
        }>
            {error.map(|error| view! { <span class=style::error>{error}</span> })}
            {if pending {
                view! {
                    <span class=ui::style::hint>{sent_to}</span>
                    <label class=ui::style::field>
                        "Code"
                        <input
                            node_ref=code
                            class=style::mono
                            inputmode="numeric"
                            autocomplete="one-time-code"
                            required
                        />
                    </label>
                }
                    .into_any()
            } else {
                view! { <span class=ui::style::hint>"Choose where Apple sends the code."</span> }
                    .into_any()
            }}
            <div class=style::file>
                <Button quiet=true busy=sending on:click=move |_| send.run(None)>
                    "Send to my devices"
                </Button>
                {ways}
            </div>
            <div class=style::foot>
                <Button busy=stopping on:click=move |_| stop.run(())>
                    "Stop"
                </Button>
                <Show when=move || pending>
                    <Button submit=true tone=Tone::Blue busy=checking>
                        "Check"
                    </Button>
                </Show>
            </div>
        </form>
    }
}

#[allow(unreachable_pub)]
#[component]
fn SignedIn(open: RwSignal<bool>, email: String, teams: Vec<Team>, team: Option<String>) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let (_, pick) = use_action(None, move |team: String| link.call(Request::PickTeam { team }));
    let (leaving, leave) = use_action(None, move |()| link.call(Request::SignOut));
    let several = teams.len() > 1;
    let choices = teams
        .into_iter()
        .map(|team| Choice::new(team.id, team.name))
        .collect::<Vec<_>>();

    view! {
        <span class=ui::style::hint>{format!("Signed in as {email}.")}</span>
        <Show when=move || several>
            <label class=ui::style::field>
                "Team"
                <Dropdown
                    label="Team"
                    placeholder="Pick a team"
                    choices=choices.clone()
                    chosen=team.clone()
                    on_choose=pick
                />
            </label>
        </Show>
        <div class=style::foot>
            <Button busy=leaving on:click=move |_| leave.run(())>
                "Sign out"
            </Button>
            <Button tone=Tone::Blue on:click=move |_| open.set(false)>
                "Done"
            </Button>
        </div>
    }
}
