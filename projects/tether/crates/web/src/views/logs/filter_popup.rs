use leptos::prelude::*;
use stylance::classes;

use super::line::Level;
use super::sift::{Of, Sift};
use super::style;
use crate::app::{Global, Icon, Picked, icons};
use crate::link::ServerStoreFields;
use crate::ui;
use crate::ui::button::{self, Button};
use crate::ui::dropdown::{Choice, Dropdown};
use crate::ui::load::use_load;
use crate::ui::popup::{self, Popup};
use crate::views::apps::called;
use crate::views::apps::labels::Labels;

#[allow(unreachable_pub)]
#[component]
pub(super) fn FilterPopup(
    sift: Sift,
    #[prop(into)] running: Signal<Vec<String>>,
    /// True while the emulator's own output is in view, which has neither
    /// levels to choose from nor apps.
    #[prop(into)]
    disabled: Signal<bool>,
    #[prop(into)] wrap: Signal<bool>,
    #[prop(into)] on_wrap: Callback<bool>,
    #[prop(into)] on_clear: Callback<()>,
) -> impl IntoView {
    let link = expect_context::<Global>().link;
    let Sift {
        least,
        of,
        front,
        fronts,
        ..
    } = sift;

    // The app filter names the registered apps.
    link.follow(|| Some(protocol::Topic::Apps));

    let Picked { device, listed, .. } = expect_context::<Picked>();
    // Read once the device is ready. An app installed after that goes by its
    // id.
    let packages = use_load(
        move || listed.with(protocol::Device::ready),
        move |_| {
            let device = device.get_untracked();

            async move { device.packages().await }
        },
    );
    // Only the apps the filter offers are named, from the label cache or
    // else the device.
    let offered = Memo::new(move |_| {
        let running = running.get();

        packages
            .get()
            .ready()
            .unwrap_or_default()
            .into_iter()
            .filter(|package| running.contains(&package.id))
            .collect::<Vec<_>>()
    });
    let labels = Labels::start(offered.into());
    let named = move |id: &str| {
        let registered = link
            .server
            .apps()
            .with(|apps| apps.iter().find(|app| app.id == id).map(called));
        let labelled = || {
            offered.with(|offered| {
                let package = offered.iter().find(|package| package.id == id)?;

                labels.name(package)
            })
        };

        registered
            .or_else(labelled)
            .unwrap_or_else(|| id.to_owned())
    };

    let apps = Memo::new(move |_| {
        let registered: Vec<String> = link
            .server
            .apps()
            .with(|apps| apps.iter().map(|app| app.id.clone()).collect());
        let running = running.get();
        let mut others: Vec<&String> = running
            .iter()
            .filter(|id| !registered.contains(id))
            .collect();

        others.sort_by_cached_key(|id| named(id).to_lowercase());
        let in_front = match front.get() {
            Some(front) => format!("Front app · {}", named(&front)),
            None => "Front app".to_owned(),
        };

        fronts
            .get()
            .then(|| Choice::new(Of::Front, in_front))
            .into_iter()
            .chain([Choice::new(Of::All, "All apps")])
            .chain(
                registered
                    .iter()
                    .chain(others)
                    .map(|id| Choice::new(Of::App(id.clone()), named(id))),
            )
            .collect::<Vec<_>>()
    });
    let levels = vec![
        Choice::new(Level::Verbose, "Verbose"),
        Choice::new(Level::Debug, "Debug"),
        Choice::new(Level::Info, "Info"),
        Choice::new(Level::Warning, "Warn"),
        Choice::new(Level::Error, "Error"),
    ];
    let label = move || {
        if disabled.get() {
            return "The emulator's own output is not filtered".to_owned();
        }

        let whose = match of.get() {
            Of::Front => match front.get() {
                Some(front) => format!("the app at the front ({})", named(&front)),
                None => "the app at the front".to_owned(),
            },
            Of::All => "all apps".to_owned(),
            Of::App(app) => named(&app),
        };

        format!(
            "Which lines are shown: {} at least, {whose}",
            least.get().name()
        )
    };

    view! {
        <span class=style::cut>
            <Popup
                button=|| view! { <Icon paths=icons::FILTER /> }
                button_class=classes!(button::style::icon, button::style::framed)
                button_label=Signal::derive(label)
                lit=Signal::derive(move || {
                    least.get() != Level::Info || of.with(|of| *of != Of::Front)
                })
                disabled
                label="Which lines are shown"
                class=style::cut_box
                right=true
            >
                <span class=popup::style::heading>"Minimum Level"</span>
                <Dropdown
                    label="Minimum level"
                    choices=levels.clone()
                    chosen=Signal::derive(move || Some(least.get()))
                    on_choose=move |level: Level| least.set(level)
                />
                <span class=popup::style::heading>"App"</span>
                <Dropdown
                    label="Whose lines are shown"
                    choices=apps
                    chosen=Signal::derive(move || Some(of.get()))
                    on_choose=move |chosen: Of| of.set(chosen)
                />
                <span class=popup::style::rule aria-hidden="true"></span>
                <div class=popup::style::rest>
                    <label
                        class=classes!(ui::style::switched, style::wrap)
                        title="A line that is too long goes on under itself"
                    >
                        <input
                            type="checkbox"
                            class=ui::style::switch
                            prop:checked=move || wrap.get()
                            on:change=move |event| on_wrap.run(event_target_checked(&event))
                        />
                        "Wrap"
                    </label>
                    <Button quiet=true on:click=move |_| on_clear.run(())>
                        "Clear the log"
                    </Button>
                </div>
            </Popup>
        </span>
    }
}
