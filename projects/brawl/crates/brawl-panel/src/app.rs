use brawl_server_api::{Api, Error, Repositories as _, Repository, Sessions as _};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::link;

stylance::import_style!(
    #[allow(unreachable_pub)]
    style,
    "app.module.scss"
);

/// What the page knows of its connection to the server.
#[derive(Clone)]
enum Link {
    Connecting,
    Open(Api),
    Lost(String),
}

// shortcut: a lost connection stays lost until the page is loaded again. Connect again from
// here once the page holds state a reload would throw away.
// The macro makes a `pub` struct of the component's properties.
#[allow(unreachable_pub)]
#[component]
pub(crate) fn App() -> impl IntoView {
    let link = RwSignal::new_local(Link::Connecting);

    spawn_local(async move {
        link.set(match link::connect().await {
            Ok(api) => Link::Open(api),
            Err(error) => Link::Lost(format!("{error:#}")),
        });
    });

    view! {
        <main class=style::page>
            <h1>"brawl"</h1>
            {move || match link.get() {
                Link::Connecting => view! { <p>"Connecting"</p> }.into_any(),
                Link::Lost(error) => {
                    view! { <p class=style::lost>"The server cannot be reached: " {error}</p> }
                        .into_any()
                }
                Link::Open(api) => {
                    view! {
                        <Session api=api.clone() />
                        <Repositories api link />
                    }
                        .into_any()
                }
            }}
        </main>
    }
}

/// Who is signed in, with the way in or out.
#[component]
fn Session(api: Api) -> impl IntoView {
    let sessions = api.sessions.clone();
    let user = LocalResource::new(move || {
        let sessions = sessions.clone();

        async move { sessions.current().await.ok().flatten() }
    });
    let sign_out = move |_| {
        let sessions = api.sessions.clone();

        spawn_local(async move {
            // The server reads who is signed in when the connection opens, so the page
            // loads again to open one without the session.
            if sessions.logout().await.is_ok() {
                let _ = window().location().reload();
            }
        });
    };

    view! {
        <p class=style::session>
            {move || match user.get() {
                None => None,
                Some(None) => Some(view! { <a href="/auth/github">"Sign in with GitHub"</a> }.into_any()),
                Some(Some(user)) => {
                    Some(
                        view! {
                            <span>{user.login}</span>
                            <button on:click=sign_out.clone()>"Sign out"</button>
                        }
                            .into_any(),
                    )
                }
            }}
        </p>
    }
}

/// The repositories the viewer can see, as the server has them now.
#[component]
fn Repositories(api: Api, link: RwSignal<Link, LocalStorage>) -> impl IntoView {
    let repositories = RwSignal::new(Vec::new());

    spawn_local(async move {
        let error = follow(&api, repositories).await;
        link.set(Link::Lost(error.to_string()));
    });

    view! {
        <ul class=style::repositories>
            <For
                each=move || repositories.get()
                // A row is drawn again when anything it shows changes.
                key=|repository| (repository.id, repository.name.clone(), repository.private)
                let:repository
            >
                <li>
                    {repository.name}
                    {repository.private.then(|| view! { <span class=style::tag>"private"</span> })}
                </li>
            </For>
        </ul>
        <Show when=move || repositories.read().is_empty()>
            <p>"No repositories yet"</p>
        </Show>
    }
}

/// Keeps `repositories` as the server has them, and gives the error that ended it.
async fn follow(api: &Api, repositories: RwSignal<Vec<Repository>>) -> Error {
    loop {
        // The server ends a watch once what the viewer may see has changed. The next one
        // starts from what they may see then.
        let mut watch = match api.repositories.list().await {
            Ok(watch) => watch,
            Err(error) => return error,
        };
        repositories.set(watch.state.clone());

        while watch.changed().await {
            repositories.set(watch.state.clone());
        }
    }
}
