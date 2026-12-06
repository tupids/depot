use leptos::prelude::*;
use stylance::classes;

use super::installed::Installed;
use super::labels::Labels;
use super::row::{AppRow, Entry};
use super::{Shown, called, style};
use crate::app::{Global, Picked};
use crate::link::ServerStoreFields;
use crate::ui::menu::MenuOf;
use crate::ui::search::{Empty, matches};
use crate::views::logs::front::{self, use_front};

/// The list is its rows up to this many, and fills the pane beyond.
const FEW: usize = 5;

#[allow(unreachable_pub)]
#[component]
pub(super) fn OnDevice(
    #[prop(into)] sought: Signal<String>,
    #[prop(into)] shown: Signal<Shown>,
    #[prop(into)] system_shown: Signal<bool>,
    #[prop(into)] running_only: Signal<bool>,
    installed: Installed,
    labels: Labels,
    menu: MenuOf<Entry>,
) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let listed = expect_context::<Picked>().listed;
    let front = use_front();
    let front = Memo::new(move |_| front::package(front));
    let entries = Memo::new(move |_| {
        let packages = installed.packages().ready();
        let apps = link.server.apps().get();
        let sought = sought.get();
        let shown = shown.get();
        let system_shown = system_shown.get();
        let running_only = running_only.get();
        let mut entries: Vec<Entry> = packages
            .into_iter()
            .flatten()
            .filter(|package| system_shown || !package.system)
            .filter(|package| !running_only || package.running)
            .map(|package| Entry {
                app: apps.iter().find(|app| app.id == package.id).cloned(),
                label: labels.name(&package),
                package,
            })
            .filter(|entry| match shown {
                Shown::All => true,
                Shown::Registry => entry.app.is_some(),
                Shown::Others => entry.app.is_none(),
            })
            .filter(|entry| matches(&sought, &[&entry.name(), &entry.package.id]))
            .collect();

        // The others stay in the order of their ids as their names arrive,
        // so rows do not jump about while they are read.
        entries.sort_by_cached_key(|entry| {
            let named = entry.app.as_ref().map_or(entry.package.id.clone(), called);

            (entry.app.is_none(), named.to_lowercase())
        });

        entries
    });
    let all = Signal::derive(move || installed.packages().ready().into_iter().flatten().count());
    let count = Memo::new(move |_| entries.with(Vec::len));
    let counted = move || match count.get() {
        1 => "1 app".to_owned(),
        count => format!("{count} apps"),
    };

    view! {
        <div class=style::heading>
            <h2>{move || format!("On {}", listed.with(|listed| listed.name.clone()))}</h2>
            <span class=style::counted>{counted}</span>
        </div>
        <Empty all shown=count none="No apps." />
        <div class=move || {
            classes!(style::grid, style::list, (count.get() <= FEW).then_some(style::few))
        }>
            <For each=move || entries.get() key=Entry::key let:entry>
                <AppRow entry installed labels menu front />
            </For>
        </div>
    }
}
