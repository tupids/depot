use std::collections::HashMap;

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use super::Sources;
use super::front::{self, InFront};
use super::line::Level;
use super::log::Filters;
use crate::app::Picked;
use crate::ui::kept::{Kept, kept_signal};
use crate::ui::loadable::Loadable;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Of {
    Front,
    All,
    App(String),
}

#[derive(Clone, Copy)]
pub(super) struct Sift {
    pub(super) text: RwSignal<String>,
    pub(super) least: RwSignal<Level>,
    pub(super) of: RwSignal<Of>,
    /// The package of the app in front. None on the home screen, and
    /// until the device has said.
    pub(super) front: Signal<Option<String>>,
    /// False for a device whose log is read but which cannot say which app
    /// is in front, such as an iPhone.
    pub(super) fronts: Signal<bool>,
    /// The package whose lines are shown. None shows every app's.
    pub(super) app: Memo<Option<String>>,
    pub(super) names: StoredValue<HashMap<u32, String>, LocalStorage>,
}

/// The filter's choices, kept per device.
#[derive(Clone, Serialize, Deserialize)]
struct Chosen {
    least: Level,
    of: Of,
}

impl Kept for Chosen {
    fn text(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

impl Sift {
    pub(super) fn new(in_front: Signal<Loadable<InFront>>, sources: Memo<Sources>) -> Self {
        let of = RwSignal::new(Of::Front);
        let least = RwSignal::new(Level::Info);
        let device = expect_context::<Picked>().id;
        let kept = kept_signal(format!("log-filter-{device}"), None::<Chosen>);
        let restored = StoredValue::new(false);

        // The kept choices are put back once they are read. Nothing is kept
        // before that, so the defaults do not overwrite them.
        Effect::new(move |_| {
            if restored.get_value() {
                return;
            }

            let Some(was) = kept.get() else {
                return;
            };

            restored.set_value(true);

            if let Some(was) = was {
                least.set(was.least);
                of.set(was.of);
            }
        });
        Effect::new(move |_| {
            let chosen = Chosen {
                least: least.get(),
                of: of.get(),
            };

            if restored.get_value() {
                kept.set(Some(chosen));
            }
        });

        let fronts = Signal::derive(move || {
            let sources = sources.get();

            !sources.contains(Sources::DEVICE) || sources.contains(Sources::FRONT)
        });

        // A device that is not ready yet reads as one that could say, so the
        // front app is only given up once its log is read.
        Effect::new(move |_| {
            if !fronts.get() && of.get() == Of::Front {
                of.set(Of::All);
            }
        });

        let front = Signal::derive(move || front::package(in_front));
        let app = Memo::new(move |_| match of.get() {
            Of::Front => front.get(),
            Of::All => None,
            Of::App(package) => Some(package),
        });

        Sift {
            text: RwSignal::new(String::new()),
            least,
            of,
            front,
            fronts,
            app,
            names: StoredValue::new_local(HashMap::new()),
        }
    }

    /// None once the view has gone. Not tracked.
    pub(super) fn with<T>(self, run: impl FnOnce(&Filters) -> T) -> Option<T> {
        let text = self.text.try_get_untracked()?.to_lowercase();
        let least = self.least.try_get_untracked()?;
        let app = self.app.try_get_untracked()?;

        self.names.try_with_value(|names| {
            run(&Filters {
                text,
                least,
                app,
                names,
            })
        })
    }
}
