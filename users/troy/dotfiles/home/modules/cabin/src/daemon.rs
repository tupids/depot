// SPDX-License-Identifier: GPL-3.0-only

//! cabind: the one process that holds the state and draws every panel.
//!
//! The panels (controls, audio, date menu, System) live on one see-through
//! layer surface over the work area, in the overlay layer, so they sit
//! above every window and each other as they're stacked. Each floats where
//! it was dragged to, by its grip; pinned, it stays up while the others
//! come and go. While an unpinned one shows, the surface takes the whole
//! area's input and the keyboard, as a popup would: a press on nothing
//! closes, Escape too. With only pinned ones up, it takes input on them
//! alone and lets the keyboard go, so the windows under work as ever.
//!
//! The volume's on-screen bar is a surface of its own, near the bottom,
//! and so is the window switcher, over the whole screen while it shows,
//! the workspace overview, and new notifications' popups under the bar.

use std::time::Duration;

use cosmic::{
    Element, Task, app,
    iced::{
        self, Alignment, Background, Color, Length, Limits, Point, Rectangle, Size, Subscription,
        event,
        platform_specific::shell::commands::{
            blur::blur,
            keyboard_shortcuts_inhibit::inhibit_shortcuts,
            layer_surface::{
                Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface,
                set_input_zone, set_keyboard_interactivity,
            },
        },
        runtime::platform_specific::wayland::layer_surface::{
            IcedMargin, IcedOutput, SctkLayerSurfaceSettings,
        },
        window,
    },
    theme, widget,
};

use cosmic::cctk::sctk::reexports::calloop;

use crate::{
    app::{self as controls, App, Card},
    backend::{self, live, windows},
    bus::{self, Owner, Request},
    clock::{self, Clock},
    overview::{self, Overview},
    switcher::{self, Switcher},
    ui::{self, GAP, PANE_WIDTH, palette, popup::Placed},
};

/// A panel: what floats on the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Controls,
    Audio,
    Date,
    System,
}

impl Panel {
    const ALL: [Panel; 4] = [Panel::Controls, Panel::Audio, Panel::Date, Panel::System];

    fn owner(self) -> Owner {
        match self {
            Panel::Controls | Panel::Audio => Owner::Controls,
            Panel::Date => Owner::Date,
            Panel::System => Owner::System,
        }
    }

    fn width(self) -> f32 {
        match self {
            Panel::Date => clock::WIDTH,
            Panel::System => ui::system_pane::WIDTH,
            Panel::Controls | Panel::Audio => PANE_WIDTH,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Where a panel is and whether it stays up.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// Where it was dragged to; at home until then.
    at: Option<Point>,
    pinned: bool,
}

/// A panel being dragged by its grip.
#[derive(Clone, Copy, Debug)]
struct Drag {
    panel: Panel,
    /// Where the pointer and the panel were when it was grabbed.
    from: Point,
    start: Point,
}

/// From the panels' edge to the work area's right edge, and to its top.
const EDGE: f32 = 14.0;
const TOP: f32 = 4.0;
/// How long the volume bar stays after the last change.
const OSD_FOR: Duration = Duration::from_millis(1300);
const OSD_SIZE: Size = Size::new(340.0, 54.0);
/// The overview's glass corners (search, dock, results, menus: 14–24 px):
/// a frost rounder than a menu's corner leaves a sliver unfrosted under the
/// tint rather than frost showing past it.
const OVERVIEW_RADIUS: f32 = 22.0;
/// The popups' surface: room for the most that show at once.
const POPUPS_SIZE: Size = Size::new(PANE_WIDTH, 900.0);
/// How soon after the switcher opens Alt or Super should be seen held; if
/// the keyboard came and they weren't, the shortcut was let go already.
const SWITCHER_LATE: Duration = Duration::from_millis(300);
/// How long Alt or Super must be held before the switcher shows: a quick
/// Alt+Tab switches without it flashing up.
const SWITCHER_REVEAL: Duration = Duration::from_millis(120);
/// How long after the overview goes a window it raises is: while the
/// overview holds the keyboard, cosmic-comp lets no window have it, and
/// the raise goes over another connection, so it could overtake the destroy.
// shortcut: a fixed wait, not a sign the surface is gone; raise it if a
// raise from the overview ever lands without the focus.
const OVERVIEW_RAISE: Duration = Duration::from_millis(50);

#[derive(Clone, Debug)]
pub enum Message {
    Controls(controls::Message),
    Clock(clock::Message),
    Bus(Request),
    /// A surface's size, when the compositor sets it.
    Configured(window::Id, Size),
    Closed(window::Id),
    Cursor(window::Id, Point),
    Released,
    Escape,
    /// A press on a panel: it comes to the front.
    Front(Panel),
    Grab(Panel),
    SnapBack(Panel),
    TogglePin(Panel),
    /// A press on none of the panels.
    PressOutside,
    /// The panels' rectangles as laid out, to frost and take input there.
    Bounds(Vec<Rectangle>),
    Refrost,
    OsdRefrost,
    /// Where the popups' sheet is on its surface: frosted, taking input.
    PopupsBounds(Vec<Rectangle>),
    PopupsRefrost,
    /// The volume bar's time is up, unless something showed it since.
    OsdDone(u64),
    Switcher(switcher::Message),
    Overview(overview::Message),
    Windows(windows::Event),
    /// The live pictures' thread: its ear, or a picture while the overview
    /// or Super+Tab shows them.
    Live(live::Event),
    /// A key down: for the switcher or the overview, whichever shows.
    Key(iced::keyboard::Key, iced::keyboard::Modifiers),
    /// The apps, read again, and the dock's pinned ones.
    Apps(Vec<backend::apps::App>, Vec<String>),
    Done,
}

pub struct Daemon {
    core: app::Core,
    controls: App,
    clock: Clock,
    /// What a panel button opened, if anything: its panels show, and the
    /// pinned ones besides.
    current: Option<Owner>,
    places: [Place; 4],
    /// Back to front, as last pressed.
    order: Vec<Panel>,
    drag: Option<Drag>,
    /// The overlay, while any panel shows, and its size once known.
    overlay: Option<window::Id>,
    size: Option<Size>,
    /// Every child's rectangle on the overlay as last laid out.
    rects: Vec<Rectangle>,
    cursor: Point,
    /// What the overlay was last told: input everywhere (None) or here;
    /// the keyboard taken or not.
    zone: Option<Option<Vec<Rectangle>>>,
    keyboard: Option<KeyboardInteractivity>,
    /// The volume bar: its surface, what it shows, which showing it is.
    osd: Option<window::Id>,
    osd_level: (f32, bool),
    osd_serial: u64,
    /// The notifications' popups, and their sheet's place on that surface.
    popups: Option<window::Id>,
    popups_rects: Vec<Rectangle>,
    /// The bars as last told to the buttons.
    bars: [String; 3],
    /// The open windows, the one used last first, and the way to raise one.
    windows: Vec<windows::Window>,
    window_commands: Option<calloop::channel::SyncSender<windows::Command>>,
    switcher: Option<Switcher>,
    /// Each output's workspaces, and the overview while it shows.
    workspaces: Vec<Vec<windows::Workspace>>,
    overview: Option<Overview>,
    /// The overview is up to pick a window for the screenshot tool.
    picking: bool,
    /// The live pictures of the windows and workspaces, by window id or
    /// workspace key, while the overview or Super+Tab shows them.
    pictures: std::collections::HashMap<
        String,
        iced::platform_specific::shell::subsurface_widget::SubsurfaceBuffer,
    >,
    /// The live pictures' thread's ear, and which it was last told to take.
    live_commands: Option<calloop::channel::SyncSender<live::Want>>,
    live_on: live::Want,
    /// The apps the overview's dock and search show, and the pinned ones.
    apps: Vec<backend::apps::App>,
    favorites: Vec<String>,
}

/// A task of a part's, as the daemon's.
fn lift<A: Send + 'static>(task: app::Task<A>, f: fn(A) -> Message) -> app::Task<Message> {
    task.map(move |action| match action {
        cosmic::Action::App(message) => cosmic::Action::App(f(message)),
        cosmic::Action::Cosmic(action) => cosmic::Action::Cosmic(action),
        cosmic::Action::None => cosmic::Action::None,
    })
}

fn done() -> cosmic::Action<Message> {
    cosmic::action::app(Message::Done)
}

impl Daemon {
    fn shown(&self, panel: Panel) -> bool {
        self.current == Some(panel.owner()) || self.places[panel.index()].pinned
    }

    /// The panels on screen, in a fixed order: the overlay's children, whose
    /// state goes by position, so coming to the front must not move them.
    fn laid(&self) -> Vec<Panel> {
        Panel::ALL.into_iter().filter(|p| self.shown(*p)).collect()
    }

    /// A panel's height in the stack: pinned ones above the rest, then the
    /// last pressed on top.
    fn z(&self, panel: Panel) -> u32 {
        let pressed = self.order.iter().position(|p| *p == panel).unwrap_or(0) as u32;
        if self.places[panel.index()].pinned {
            100 + pressed
        } else {
            pressed
        }
    }

    /// Something shows that a press elsewhere closes: the overlay takes all.
    fn modal(&self) -> bool {
        self.drag.is_some()
            || Panel::ALL
                .iter()
                .any(|p| self.shown(*p) && !self.places[p.index()].pinned)
            || (self.controls.shown && self.controls.menu.is_some())
    }

    /// Where a panel sits when it hasn't been dragged.
    fn home(panel: Panel, size: Size) -> Point {
        let right = size.width - PANE_WIDTH - EDGE;
        match panel {
            Panel::Controls | Panel::System => Point::new(right, TOP),
            Panel::Audio => Point::new(right - GAP - PANE_WIDTH, TOP),
            Panel::Date => Point::new(((size.width - clock::WIDTH) / 2.0).max(GAP), TOP),
        }
    }

    fn position(&self, panel: Panel, size: Size) -> Point {
        self.places[panel.index()]
            .at
            .unwrap_or_else(|| Self::home(panel, size))
    }

    fn front(&mut self, panel: Panel) {
        self.order.retain(|p| *p != panel);
        self.order.push(panel);
    }

    /// The panel under the pointer, the topmost.
    fn hovered(&self) -> Option<Panel> {
        self.laid()
            .into_iter()
            .zip(&self.rects)
            .filter(|(_, rect)| rect.contains(self.cursor))
            .map(|(panel, _)| panel)
            .max_by_key(|panel| self.z(*panel))
    }

    fn open(&mut self, owner: Owner) {
        self.current = Some(owner);
        for panel in Panel::ALL.into_iter().filter(|p| p.owner() == owner) {
            self.front(panel);
        }
    }

    /// The parts told what shows; the overlay made, unmade or set to take
    /// input as it should; the buttons told their bars.
    fn sync(&mut self) -> app::Task<Message> {
        // The controls draw the System panel too.
        if std::mem::take(&mut self.controls.wants_close)
            && matches!(self.current, Some(Owner::Controls | Owner::System))
        {
            self.current = None;
        }
        if std::mem::take(&mut self.controls.wants_open) {
            self.open(Owner::Controls);
        }
        if std::mem::take(&mut self.clock.wants_close) && self.current == Some(Owner::Date) {
            self.current = None;
        }
        let controls = self.shown(Panel::Controls) || self.shown(Panel::Audio);
        if self.controls.shown && !controls {
            self.controls.forget();
        }
        self.controls.shown = controls;
        self.controls.system_shown = self.shown(Panel::System);
        self.controls.sync_fast();
        let date = self.shown(Panel::Date);
        if date && !self.clock.shown {
            self.clock.opened();
        }
        self.clock.shown = date;
        // The system's own notices, pinned over the notifications.
        self.clock.notices = self
            .controls
            .system
            .as_ref()
            .and_then(|s| s.nixos.as_ref())
            .map(backend::nixos::notices)
            .unwrap_or_default();

        let mut tasks = vec![self.publish()];
        let any = Panel::ALL.iter().any(|p| self.shown(*p));
        match (any, self.overlay) {
            (true, None) => tasks.push(self.make_overlay()),
            (false, Some(id)) => {
                self.overlay = None;
                self.size = None;
                self.rects.clear();
                self.drag = None;
                tasks.push(destroy_layer_surface(id));
            }
            (true, Some(id)) => tasks.push(self.set_input(id)),
            (false, None) => {}
        }
        match (self.clock.popping(), self.popups) {
            (true, None) => tasks.push(self.make_popups()),
            (false, Some(id)) => {
                self.popups = None;
                tasks.push(destroy_layer_surface(id));
            }
            _ => {}
        }
        Task::batch(tasks)
    }

    /// The popups' surface, top centre under the panel as the date menu
    /// opens, over the windows but not the panels. See-through and taking
    /// no input but where the sheet is: an autosized surface never tells
    /// its new size, so the frost couldn't follow it.
    fn make_popups(&mut self) -> app::Task<Message> {
        let id = window::Id::unique();
        self.popups = Some(id);
        self.popups_rects.clear();
        get_layer_surface(SctkLayerSurfaceSettings {
            id,
            keyboard_interactivity: KeyboardInteractivity::None,
            input_zone: Some(Vec::new()),
            anchor: Anchor::TOP,
            output: IcedOutput::Active,
            namespace: "cabin-notifications".into(),
            margin: IcedMargin {
                top: TOP as i32,
                ..Default::default()
            },
            exclusive_zone: 0,
            size: Some((
                Some(POPUPS_SIZE.width as u32),
                Some(POPUPS_SIZE.height as u32),
            )),
            size_limits: Limits::NONE
                .min_width(POPUPS_SIZE.width)
                .max_width(POPUPS_SIZE.width)
                .min_height(POPUPS_SIZE.height)
                .max_height(POPUPS_SIZE.height),
            ..Default::default()
        })
    }

    fn popups_frost(&self) -> app::Task<Message> {
        match self.popups {
            Some(id) if !self.popups_rects.is_empty() => blur(
                id,
                Some(ui::popup::rounded_region(&self.popups_rects, ui::PANE_RADIUS)),
            )
            .map(|()| done()),
            _ => Task::none(),
        }
    }

    fn make_overlay(&mut self) -> app::Task<Message> {
        let id = window::Id::unique();
        self.overlay = Some(id);
        self.size = None;
        self.rects.clear();
        let modal = self.modal();
        let keyboard = if modal {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        };
        self.keyboard = Some(keyboard);
        self.zone = Some(None);
        get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: keyboard,
            input_zone: None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            output: IcedOutput::Active,
            namespace: "cabin".into(),
            // Inside the work area: under the panel, which keeps its clicks.
            exclusive_zone: 0,
            size: Some((None, None)),
            size_limits: Limits::NONE.min_width(1.0).min_height(1.0),
            ..Default::default()
        })
    }

    /// Input and keyboard for the overlay: all of it while something a
    /// press elsewhere closes shows, else just the panels.
    fn set_input(&mut self, id: window::Id) -> app::Task<Message> {
        let modal = self.modal();
        let zone = if modal {
            None
        } else {
            Some(self.rects.clone())
        };
        let keyboard = if modal {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        };
        let mut tasks = Vec::new();
        if self.zone.as_ref() != Some(&zone) {
            self.zone = Some(zone.clone());
            tasks.push(set_input_zone(id, zone));
        }
        if self.keyboard != Some(keyboard) {
            self.keyboard = Some(keyboard);
            tasks.push(set_keyboard_interactivity(id, keyboard));
        }
        Task::batch(tasks)
    }

    /// The compositor asked to blur behind the panels, where they are now.
    fn frost(&self) -> app::Task<Message> {
        match self.overlay {
            Some(id) if !self.rects.is_empty() => blur(
                id,
                Some(ui::popup::rounded_region(&self.rects, ui::PANE_RADIUS)),
            )
            .map(|()| done()),
            _ => Task::none(),
        }
    }

    /// The buttons' bars, each told when it changed.
    fn publish(&mut self) -> app::Task<Message> {
        let bars = [
            (
                "status",
                serde_json::to_string(
                    &self
                        .controls
                        .status_bar(self.current == Some(Owner::Controls)),
                ),
            ),
            (
                "clock",
                serde_json::to_string(&self.clock.bar(self.current == Some(Owner::Date))),
            ),
            (
                "system",
                serde_json::to_string(
                    &self
                        .controls
                        .system_bar(self.current == Some(Owner::System)),
                ),
            ),
        ];
        let mut tasks = Vec::new();
        for (i, (kind, bar)) in bars.into_iter().enumerate() {
            let Ok(bar) = bar else {
                continue;
            };
            if self.bars[i] != bar {
                self.bars[i] = bar.clone();
                tasks.push(Task::future(async move {
                    bus::publish_bar(kind, bar).await;
                    done()
                }));
            }
        }
        Task::batch(tasks)
    }

    /// The volume bar shown, or kept up, with the level now.
    fn show_osd(&mut self) -> app::Task<Message> {
        let Some(level) = self.controls.output_shown() else {
            return Task::none();
        };
        self.osd_level = level;
        self.osd_serial += 1;
        let serial = self.osd_serial;
        let hide = Task::future(async move {
            tokio::time::sleep(OSD_FOR).await;
            cosmic::action::app(Message::OsdDone(serial))
        });
        if self.osd.is_some() {
            return hide;
        }
        let id = window::Id::unique();
        self.osd = Some(id);
        let make = get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::None,
            // Nothing takes input: it's only to look at.
            input_zone: Some(Vec::new()),
            anchor: Anchor::BOTTOM,
            output: IcedOutput::Active,
            namespace: "cabin-osd".into(),
            margin: IcedMargin {
                bottom: 110,
                ..Default::default()
            },
            exclusive_zone: -1,
            size: Some((Some(OSD_SIZE.width as u32), Some(OSD_SIZE.height as u32))),
            size_limits: Limits::NONE
                .min_width(OSD_SIZE.width)
                .max_width(OSD_SIZE.width)
                .min_height(OSD_SIZE.height)
                .max_height(OSD_SIZE.height),
            ..Default::default()
        });
        // Asked a few times: an ask before the surface is up is lost.
        let frost = [60, 200, 500].map(|ms| {
            Task::future(async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                cosmic::action::app(Message::OsdRefrost)
            })
        });
        Task::batch([make, hide].into_iter().chain(frost))
    }

    fn osd_frost(&self) -> app::Task<Message> {
        match self.osd {
            Some(id) => {
                let rect = Rectangle {
                    x: 0.0,
                    y: 0.0,
                    width: OSD_SIZE.width,
                    height: OSD_SIZE.height,
                };
                blur(
                    id,
                    Some(ui::popup::rounded_region(&[rect], OSD_SIZE.height / 2.0)),
                )
                .map(|()| done())
            }
            None => Task::none(),
        }
    }

    /// The switcher up over the whole screen, taking the keyboard so it
    /// hears Alt or Super let go; what was open goes, as for any popup. It
    /// takes the keyboard on demand, not exclusively: cosmic-comp lets no
    /// window have the focus while an exclusive surface is up, and the raise
    /// must take it. Seen only once held a moment.
    fn open_switcher(&mut self, step: i32, previews: bool) -> app::Task<Message> {
        if let Some(switcher) = &mut self.switcher {
            switcher.step(step);
            return Task::none();
        }
        // Those on the workspace that shows, the one used last first.
        let here: Vec<windows::Window> = self.windows.iter().filter(|w| w.here).cloned().collect();
        if here.is_empty() {
            return Task::none();
        }
        self.current = None;
        let id = window::Id::unique();
        self.switcher = Some(Switcher::new(id, here, step, previews));
        let make = get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            input_zone: None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            output: IcedOutput::Active,
            namespace: "cabin-switcher".into(),
            // The whole screen, panel and all: centred on it.
            exclusive_zone: -1,
            size: Some((None, None)),
            size_limits: Limits::NONE.min_width(1.0).min_height(1.0),
            ..Default::default()
        });
        let reveal = Task::future(async move {
            tokio::time::sleep(SWITCHER_REVEAL).await;
            cosmic::action::app(Message::Switcher(switcher::Message::Reveal(id)))
        });
        Task::batch([make, switcher_late(id), reveal])
    }

    /// The switcher down, its pick raised if `raise`.
    fn close_switcher(&mut self, raise: bool) -> app::Task<Message> {
        let Some(switcher) = self.switcher.take() else {
            return Task::none();
        };
        // The compositor's shortcuts back, then the surface gone.
        let destroy = inhibit_shortcuts(false)
            .map(|()| done())
            .chain(destroy_layer_surface(switcher.id));
        let (Some(window), Some(commands), true) =
            (switcher.picked(), self.window_commands.clone(), raise)
        else {
            return destroy;
        };
        let handle = window.handle.clone();
        // First in the list at once: the next Alt+Tab may come before the
        // compositor says it's active.
        if let Some(i) = self.windows.iter().position(|w| w.handle == handle) {
            let raised = self.windows.remove(i);
            self.windows.insert(0, raised);
        }
        if commands
            .try_send(windows::Command::Activate(handle))
            .is_err()
        {
            tracing::warn!("the window thread is gone; nothing raised");
        }
        destroy
    }

    fn switcher_frost(&self) -> app::Task<Message> {
        match self
            .switcher
            .as_ref()
            .and_then(|s| Some((s.id, s.frost_region()?)))
        {
            Some((id, region)) => blur(id, Some(region)).map(|()| done()),
            None => Task::none(),
        }
    }

    fn switcher_update(&mut self, message: switcher::Message) -> app::Task<Message> {
        use switcher::Message as M;
        let Some(switcher) = self.switcher.as_mut() else {
            return Task::none();
        };
        match message {
            M::Pick(i) => {
                switcher.selected = i;
                self.close_switcher(true)
            }
            M::Step(by) => {
                switcher.step(by);
                Task::none()
            }
            M::Commit => self.close_switcher(true),
            M::Cancel => self.close_switcher(false),
            M::Modifiers(id, modifiers) if id == switcher.id => {
                switcher.heard += 1;
                // It has the keyboard: from now on Tab comes here, not to the
                // compositor's shortcut, so holding it repeats.
                let inhibit = if switcher.heard == 1 {
                    inhibit_shortcuts(true).map(|()| done())
                } else {
                    Task::none()
                };
                let next = if switcher::holding(modifiers) {
                    switcher.held = true;
                    Task::none()
                } else if switcher.held || switcher.heard >= 2 {
                    // Let go, or let go before it came up (a quick tap):
                    // the compositor's own word, after iced's guess, says so.
                    self.close_switcher(true)
                } else {
                    Task::none()
                };
                Task::batch([inhibit, next])
            }
            M::Late(id) if id == switcher.id => {
                if switcher.held {
                    Task::none()
                } else if switcher.heard > 0 {
                    self.close_switcher(true)
                } else {
                    // No keyboard yet: look again.
                    switcher_late(id)
                }
            }
            M::Reveal(id) if id == switcher.id => {
                switcher.shown = true;
                let again = Task::future(async {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    cosmic::action::app(Message::Switcher(switcher::Message::Refrost))
                });
                Task::batch([self.switcher_frost(), again])
            }
            M::Modifiers(..) | M::Late(_) | M::Reveal(_) => Task::none(),
            M::Refrost => self.switcher_frost(),
        }
    }

    /// The overview up over the work area (the panel stays), or down.
    /// It takes the keyboard exclusively, so a workspace switched to
    /// doesn't take it; on the top layer, not the overlay, so the launcher
    /// can when typing brings it up. Its namespace is cosmic-workspaces':
    /// while a surface by that name shows, cosmic-comp draws no windows on
    /// its output (the desktop shows through), leaves it out of workspace
    /// pictures, and switches workspaces without sliding.
    /// The launcher (`light`; the app library with every app) goes over
    /// everything, on the overlay, under a name of its own: the windows
    /// stay, and it takes no pictures. Asked for while another one's up, it
    /// takes its place.
    fn toggle_overview(&mut self, apps: bool, light: bool) -> app::Task<Message> {
        if self
            .overview
            .as_ref()
            .is_some_and(|o| o.light == light && o.all_apps == apps)
        {
            return self.close_overview(None);
        }
        let other = self.close_overview(None);
        self.current = None;
        let id = window::Id::unique();
        let order = self.windows.iter().map(|w| w.id.clone()).collect();
        let mut overview = Overview::new(id, order, light);
        overview.all_apps = apps;
        self.overview = Some(overview);
        // At once: its live pictures (the thread is warm) come before the
        // surface is up, about 120 ms; the update's end tells the thread.
        let surface = get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: if light { Layer::Overlay } else { Layer::Top },
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            input_zone: None,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            output: IcedOutput::Active,
            namespace: if light {
                "cabin-launcher"
            } else {
                "cosmic-workspace-overview"
            }
            .into(),
            exclusive_zone: 0,
            size: Some((None, None)),
            size_limits: Limits::NONE.min_width(1.0).min_height(1.0),
            ..Default::default()
        });
        // The apps read again (installed or removed since), in the background.
        Task::batch([other, surface, Self::load_apps()])
    }

    /// The overview down, then `raise` raised.
    fn close_overview(
        &mut self,
        raise: Option<cosmic::cctk::cosmic_protocols::toplevel_info::v1::client::zcosmic_toplevel_handle_v1::ZcosmicToplevelHandleV1>,
    ) -> app::Task<Message> {
        let Some(overview) = self.overview.take() else {
            return Task::none();
        };
        let mut destroy = destroy_layer_surface(overview.id);
        // Closed without a pick: the screenshot tool hears none was made.
        if std::mem::take(&mut self.picking) {
            destroy = Task::batch([
                destroy,
                Task::future(async {
                    bus::picked("").await;
                    done()
                }),
            ]);
        }
        let (Some(handle), Some(commands)) = (raise, self.window_commands.clone()) else {
            return destroy;
        };
        destroy.chain(Task::future(async move {
            tokio::time::sleep(OVERVIEW_RAISE).await;
            if commands
                .try_send(windows::Command::Activate(handle))
                .is_err()
            {
                tracing::warn!("the window thread is gone; nothing raised");
            }
            done()
        }))
    }

    /// An overview message handled; if it changed the query, the new one
    /// looked up (once typing stops, for fd), and what the old one found
    /// dropped unless it's of the same kind (a folder's list stands until
    /// the next one's in).
    fn overview_update(&mut self, message: overview::Message) -> app::Task<Message> {
        let before = self.overview.as_ref().map(|o| o.query.clone());
        let task = self.overview_handle(message);
        let Some(overview) = self.overview.as_mut() else {
            return task;
        };
        if before.as_ref() == Some(&overview.query) {
            return task;
        }
        let wait = backend::search::wait(&overview.query);
        if wait.is_none()
            || !before.is_some_and(|b| backend::search::same_kind(&b, &overview.query))
        {
            overview.hits.clear();
        }
        let Some(wait) = wait else {
            return task;
        };
        let query = overview.query.clone();
        let lookup = Task::future(async move {
            tokio::time::sleep(wait).await;
            cosmic::action::app(Message::Overview(overview::Message::Lookup(query)))
        });
        Task::batch([task, lookup])
    }

    fn overview_handle(&mut self, message: overview::Message) -> app::Task<Message> {
        use overview::Message as M;
        let Some(overview) = self.overview.as_mut() else {
            return Task::none();
        };
        match message {
            M::Press(window) => {
                overview.drag = Some(overview::Drag {
                    window,
                    from: overview.cursor,
                    moved: false,
                });
            }
            // The one already showing: done here.
            M::Space(space) if space.active => return self.close_overview(None),
            M::Space(space) => self.send_window(windows::Command::ActivateWorkspace(space.handle)),
            M::CloseWindow(id) => {
                if let Some(window) = self.windows.iter().find(|w| w.id == id) {
                    self.send_window(windows::Command::Close(window.handle.clone()));
                }
            }
            M::Hover(target, true) => overview.hover = Some(target),
            M::DragOver(spot) => {
                overview.hover = spot.as_ref().and_then(overview::Spot::target);
                overview.spring.over(spot);
            }
            M::Frame => {
                if let Some(spot) = overview.spring.due() {
                    return self.overview_handle(spot.press());
                }
            }
            M::Hover(target, false) => {
                if overview.hover.as_ref() == Some(&target) {
                    overview.hover = None;
                }
            }
            M::Query(text) => {
                overview.query = text;
                overview.picked = 0;
            }
            M::Typed(text) => {
                overview.query.push_str(&text);
                overview.picked = 0;
                return focus_search(true);
            }
            M::FocusSearch => return focus_search(true),
            M::Clear => {
                overview.query.clear();
                overview.picked = 0;
                return focus_search(false);
            }
            M::Pick(by) | M::PickRow(by) => {
                let row = matches!(message, M::PickRow(_));
                let found = overview.found(&self.apps, &self.windows);
                let (n, columns) = (found.len(), overview.columns(&found));
                drop(found);
                if n > 0 {
                    let from = overview.picked.min(n - 1) as i32;
                    // A step goes round the ends; a row stops at them.
                    overview.picked = if row {
                        (from + by * columns as i32).clamp(0, n as i32 - 1) as usize
                    } else {
                        (from + by).rem_euclid(n as i32) as usize
                    };
                }
            }
            M::Enter | M::Choose(_) => {
                let found = overview.found(&self.apps, &self.windows);
                let picked = match message {
                    M::Choose(i) => i,
                    _ => overview.picked.min(found.len().saturating_sub(1)),
                };
                if let Some(press) = found.get(picked).map(overview::Found::press) {
                    drop(found);
                    return self.overview_handle(press);
                }
            }
            M::Tab(back) => {
                // In a folder, a folder or file picked completes the search.
                let completed = match backend::search::mode(&overview.query) {
                    backend::search::Mode::Files(_) => {
                        let found = overview.found(&self.apps, &self.windows);
                        match found.get(overview.picked.min(found.len().saturating_sub(1))) {
                            Some(overview::Found::Hit(backend::search::Hit::File(path, dir))) => {
                                Some(backend::search::complete(&overview.query, path, *dir))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let Some(completed) = completed else {
                    return self.overview_handle(M::Pick(if back { -1 } else { 1 }));
                };
                overview.query = completed;
                overview.picked = 0;
                return focus_search(true);
            }
            M::Lookup(query) if query == overview.query => {
                return Task::future(async move {
                    let hits = tokio::task::spawn_blocking({
                        let query = query.clone();
                        move || backend::search::lookup(&query)
                    })
                    .await
                    .unwrap_or_default();
                    cosmic::action::app(Message::Overview(M::Hits(query, hits)))
                });
            }
            M::Hits(query, hits) if query == overview.query => overview.hits = hits,
            M::Lookup(_) | M::Hits(..) => {}
            M::Frost(rects) => {
                let region = ui::popup::rounded_region(&rects, OVERVIEW_RADIUS);
                overview.frost = rects;
                return blur(overview.id, Some(region)).map(|()| done());
            }
            M::Copy(answer) => {
                // wl-copy stays to serve it.
                backend::spawn("wl-copy", &["--", &answer], &[]);
                return self.close_overview(None);
            }
            M::Open(path) => {
                backend::spawn("xdg-open", &[&path.to_string_lossy()], &[]);
                return self.close_overview(None);
            }
            M::Run(command, terminal) => {
                backend::search::run(&command, terminal);
                return self.close_overview(None);
            }
            M::Web(url) => return self.open_web(&url),
            M::Shortcut(shortcut) => {
                overview.query = shortcut;
                overview.picked = 0;
                return focus_search(true);
            }
            M::ToggleApps => {
                overview.all_apps = !overview.all_apps;
                overview.query.clear();
                overview.picked = 0;
                return focus_search(false);
            }
            M::DockMenu(key) => {
                if has_menu(&self.apps, &self.windows, &key) {
                    overview.menu = Some(overview::Menu { key, at: None });
                }
            }
            M::ResultMenu(key) => {
                if has_menu(&self.apps, &self.windows, &key) {
                    let at = Some(overview.cursor);
                    overview.menu = Some(overview::Menu { key, at });
                }
            }
            M::CloseMenu => overview.menu = None,
            M::RaiseWindow(id) => {
                let handle = self
                    .windows
                    .iter()
                    .find(|w| w.id == id)
                    .map(|w| w.handle.clone());
                return self.close_overview(handle);
            }
            M::AppAction(key, index) => {
                if let Some(app) = self.apps.iter().find(|a| a.id == key) {
                    app.launch_action(index);
                }
                return self.close_overview(None);
            }
            M::Quit(key) => {
                overview.menu = None;
                let app = self.apps.iter().find(|a| a.id == key);
                let handles: Vec<_> = self
                    .windows
                    .iter()
                    .filter(|w| {
                        app.map_or(w.app_id.eq_ignore_ascii_case(&key), |a| a.owns(&w.app_id))
                    })
                    .map(|w| w.handle.clone())
                    .collect();
                for handle in handles {
                    self.send_window(windows::Command::Close(handle));
                }
            }
            M::App(key) => return self.open_app(&key),
            M::Scroll(delta) => {
                let by = overview.scrolled(delta, std::time::Instant::now());
                if by != 0 {
                    self.overview_step(by);
                }
            }
            M::Pin(space) => self.send_window(windows::Command::Pin(space.handle, !space.pinned)),
            M::Close => return self.close_overview(None),
        }
        Task::none()
    }

    /// The pointer let go over the overview: a press that stayed put
    /// raises its window, a drag onto a workspace moves it there.
    fn overview_release(&mut self) -> app::Task<Message> {
        let Some((drag, hover)) = self
            .overview
            .as_mut()
            .and_then(|o| Some((o.drag.take()?, o.hover.clone())))
        else {
            return Task::none();
        };
        let Some(window) = self.windows.iter().find(|w| w.id == drag.window) else {
            return Task::none();
        };
        let handle = window.handle.clone();
        match (drag.moved, hover) {
            // Picked for the screenshot tool: told, not raised.
            (false, _) if self.picking => {
                self.picking = false;
                let id = drag.window.clone();
                Task::batch([
                    self.close_overview(None),
                    Task::future(async move {
                        bus::picked(&id).await;
                        done()
                    }),
                ])
            }
            (false, _) => self.close_overview(Some(handle)),
            (true, Some(overview::Target::Space(space) | overview::Target::Pin(space))) => {
                if let (false, Some(output)) =
                    (window.workspaces.contains(&space.handle), space.output)
                {
                    // COSMIC keeps an empty workspace while it's the active
                    // one: if this leaves the one it's on empty and unpinned,
                    // follow the window, and the empty one goes at once.
                    let left_empty = self
                        .workspaces
                        .iter()
                        .flatten()
                        .find(|from| from.active && window.workspaces.contains(&from.handle))
                        .is_some_and(|from| {
                            !from.pinned
                                && !self.windows.iter().any(|w| {
                                    w.id != window.id && w.workspaces.contains(&from.handle)
                                })
                        });
                    self.send_window(windows::Command::Move(handle, space.handle.clone(), output));
                    if left_empty {
                        self.send_window(windows::Command::ActivateWorkspace(space.handle));
                    }
                }
                Task::none()
            }
            (true, _) => Task::none(),
        }
    }

    /// The overview's workspace moved `by` on, round from the last to the
    /// first and back; steps taken before the compositor answers add up.
    fn overview_step(&mut self, by: isize) {
        let spaces = overview::group(&self.workspaces, &self.windows);
        let Some(from) = self
            .overview
            .as_ref()
            .and_then(|o| o.pending)
            .or_else(|| spaces.iter().position(|s| s.active))
        else {
            return;
        };
        let to = (from as isize + by).rem_euclid(spaces.len() as isize) as usize;
        if to == from {
            return;
        }
        let handle = spaces[to].handle.clone();
        if let Some(overview) = self.overview.as_mut() {
            overview.pending = Some(to);
        }
        self.send_window(windows::Command::ActivateWorkspace(handle));
    }

    /// An app from the overview (its id, or a window's app id): its window
    /// used last raised, or the app started; the overview goes either way.
    fn open_app(&mut self, key: &str) -> app::Task<Message> {
        let app = self.apps.iter().find(|a| a.id == key);
        let window = self
            .windows
            .iter()
            .find(|w| app.map_or(w.app_id.eq_ignore_ascii_case(key), |a| a.owns(&w.app_id)));
        match (window, app) {
            (Some(window), _) => {
                let handle = window.handle.clone();
                self.close_overview(Some(handle))
            }
            (None, Some(app)) => {
                app.launch();
                self.close_overview(None)
            }
            (None, None) => Task::none(),
        }
    }

    /// A web search opened in the browser; the overview goes.
    fn open_web(&mut self, url: &str) -> app::Task<Message> {
        backend::spawn("xdg-open", &[url], &[]);
        self.close_overview(None)
    }

    /// The apps and the dock's pinned ones, read again off the main loop.
    fn load_apps() -> app::Task<Message> {
        Task::future(async {
            let loaded =
                tokio::task::spawn_blocking(|| (backend::apps::all(), backend::apps::favorites()))
                    .await
                    .unwrap_or_default();
            cosmic::action::app(Message::Apps(loaded.0, loaded.1))
        })
    }

    /// Which pictures something shows: still ones while picking a window for
    /// the screenshot tool, as its other modes freeze the screen.
    fn live(&self) -> live::Want {
        if self.overview.as_ref().is_some_and(|o| !o.light) {
            if self.picking {
                live::Want::Still
            } else {
                live::Want::Live
            }
        } else if self.switcher.as_ref().is_some_and(|s| s.previews) {
            live::Want::Live
        } else {
            live::Want::Off
        }
    }

    fn send_window(&self, command: windows::Command) {
        if self
            .window_commands
            .as_ref()
            .is_none_or(|commands| commands.try_send(command).is_err())
        {
            tracing::warn!("the window thread is gone");
        }
    }

    fn handle(&mut self, request: Request) -> app::Task<Message> {
        match request {
            Request::Toggle(owner) => {
                if self.current == Some(owner) {
                    self.current = None;
                } else {
                    self.open(owner);
                }
            }
            Request::Open(owner, menu) => {
                self.open(owner);
                if let (Owner::Controls, Some(card)) =
                    (owner, menu.as_deref().and_then(Card::parse))
                {
                    // Shown first, so the card's data is read as on a press.
                    self.controls.shown = true;
                    return lift(
                        self.controls.update(controls::Message::OpenCard(card)),
                        Message::Controls,
                    );
                }
            }
            Request::Close => self.current = None,
            Request::Switch(step, previews) => return self.open_switcher(step, previews),
            Request::Overview => return self.toggle_overview(false, false),
            Request::Launcher(apps) => return self.toggle_overview(apps, true),
            Request::PickWindow => {
                let up = if self.overview.as_ref().is_some_and(|o| !o.light) {
                    Task::none()
                } else {
                    self.toggle_overview(false, false)
                };
                self.picking = true;
                if let Some(overview) = self.overview.as_mut() {
                    overview.pick = true;
                }
                return up;
            }
            Request::CancelPick if self.picking => return self.close_overview(None),
            Request::CancelPick => {}
            Request::Volume(steps) => {
                let step = lift(
                    self.controls.update(controls::Message::ScrollVolume(
                        iced::mouse::ScrollDelta::Lines {
                            x: 0.0,
                            y: steps as f32,
                        },
                    )),
                    Message::Controls,
                );
                return Task::batch([step, self.show_osd()]);
            }
            Request::Notified(notification) => {
                return lift(
                    self.clock.update(clock::Message::Notification(
                        backend::notifications::Event::New(*notification),
                    )),
                    Message::Clock,
                );
            }
            Request::NotificationClosed(id) => {
                return lift(
                    self.clock.update(clock::Message::Notification(
                        backend::notifications::Event::Closed(id),
                    )),
                    Message::Clock,
                );
            }
        }
        Task::none()
    }

    fn panel_view(&self, panel: Panel, hovered: Option<Panel>) -> Element<'_, Message> {
        let place = self.places[panel.index()];
        let dragging = self.drag.is_some_and(|d| d.panel == panel);
        let grip = ui::grip(
            place.pinned,
            hovered == Some(panel),
            dragging,
            Message::Grab(panel),
            Message::SnapBack(panel),
            Message::TogglePin(panel),
        );
        let content: Element<'_, Message> = match panel {
            Panel::Controls => self.controls.main_pane().map(Message::Controls),
            Panel::Audio => self.controls.audio_pane().map(Message::Controls),
            Panel::Date => self.clock.view().map(Message::Clock),
            Panel::System => self.controls.system_pane().map(Message::Controls),
        };
        ui::panel(grip, content, panel.width(), place.pinned)
    }

    fn overlay_view(&self) -> Element<'_, Message> {
        let Some(size) = self.size else {
            return widget::space::horizontal().into();
        };
        let hovered = self.hovered();
        let mut placed = Placed::new(size);
        for panel in self.laid() {
            placed = placed.push_stacked(
                self.panel_view(panel, hovered),
                self.position(panel, size),
                panel.width(),
                self.z(panel),
                Message::Front(panel),
            );
        }
        // A right-click menu in the controls, over everything.
        if let (true, Some((what, at))) = (self.controls.shown, &self.controls.menu) {
            let width = 220.0;
            let at = Point::new(
                at.x.min(size.width - width - GAP).max(0.0),
                (at.y - 8.0).max(0.0),
            );
            placed = placed.push(ui::menu(what).map(Message::Controls), at, width);
        }
        placed
            .on_press_outside(Message::PressOutside)
            .on_bounds(self.rects.clone(), Message::Bounds)
            .into()
    }

    /// The volume bar: the speaker, the level as a bar (red past 100 %,
    /// with a mark there), the number.
    fn osd_view(&self) -> Element<'_, Message> {
        let (level, muted) = self.osd_level;
        let max = backend::audio::MAX;
        let fill = (level / max).clamp(0.0, 1.0);
        let over = level > 1.0 + 0.001;
        let name = if muted || level <= 0.001 {
            "volume-off"
        } else if level < 0.5 {
            "volume-2"
        } else {
            "volume"
        };
        let rail = OsdRail {
            fill,
            mark: (max > 1.0).then_some(1.0 / max),
            over,
        };
        let percent = ui::text::sized_bold(format!("{:.0} %", level * 100.0), 13.0);
        let row = widget::row::with_children(vec![
            ui::icon(name, 20).into(),
            rail.view(),
            widget::container(percent)
                .width(Length::Fixed(44.0))
                .align_x(Alignment::End)
                .into(),
        ])
        .spacing(14)
        .align_y(Alignment::Center);
        widget::container(row)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([0, 18])
            .center_y(Length::Fill)
            .class(theme::Container::custom(|_| widget::container::Style {
                background: Some(Background::Color(palette::rgba(34, 46, 84, 0.86))),
                text_color: Some(palette::TEXT),
                icon_color: Some(palette::TEXT),
                border: iced::Border {
                    radius: (OSD_SIZE.height / 2.0).into(),
                    width: 1.0,
                    color: palette::PANE_BORDER,
                },
                ..Default::default()
            }))
            .into()
    }
}

/// The on-screen bar's rail: the level filled, a mark at 100 %.
struct OsdRail {
    fill: f32,
    mark: Option<f32>,
    over: bool,
}

impl OsdRail {
    fn view<'a>(self) -> Element<'a, Message> {
        let color = if self.over {
            palette::OVER
        } else {
            palette::ACCENT
        };
        let filled = (self.fill * 1000.0).round() as u16;
        let rest = 1000 - filled.min(1000);
        let piece = |portion: u16, background: Color| -> Element<'a, Message> {
            widget::container(widget::space::horizontal())
                .width(Length::FillPortion(portion.max(1)))
                .height(Length::Fixed(6.0))
                .class(theme::Container::custom(move |_| {
                    widget::container::Style {
                        background: Some(Background::Color(background)),
                        border: iced::Border {
                            radius: 3.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                }))
                .into()
        };
        let mut pieces = Vec::new();
        if filled > 0 {
            pieces.push(piece(filled, color));
        }
        if rest > 0 {
            pieces.push(piece(rest, palette::rgba(200, 220, 255, 0.2)));
        }
        let rail: Element<'a, Message> = widget::row::with_children(pieces)
            .width(Length::Fill)
            .into();
        match self.mark {
            Some(at) => {
                let at = (at * 1000.0).round() as u16;
                let tick = widget::container(widget::space::horizontal())
                    .width(Length::Fixed(2.0))
                    .height(Length::Fixed(14.0))
                    .class(theme::Container::custom(|_| widget::container::Style {
                        background: Some(Background::Color(palette::rgba(232, 236, 246, 0.6))),
                        ..Default::default()
                    }));
                let marks = widget::row::with_children(vec![
                    widget::space::horizontal()
                        .width(Length::FillPortion(at.max(1)))
                        .into(),
                    tick.into(),
                    widget::space::horizontal()
                        .width(Length::FillPortion((1000 - at.min(1000)).max(1)))
                        .into(),
                ])
                .width(Length::Fill)
                .align_y(Alignment::Center);
                iced::widget::stack([
                    widget::container(rail).center_y(Length::Fixed(14.0)).into(),
                    marks.into(),
                ])
                .width(Length::Fill)
                .into()
            }
            None => rail,
        }
    }
}

/// Whether the app (by key) has a menu worth opening: windows to go to, or
/// actions of its own. One with neither would be an empty card.
fn has_menu(apps: &[backend::apps::App], windows: &[windows::Window], key: &str) -> bool {
    let app = apps.iter().find(|a| a.id == key);
    app.is_some_and(|a| !a.actions.is_empty())
        || windows
            .iter()
            .any(|w| app.map_or(w.app_id.eq_ignore_ascii_case(key), |a| a.owns(&w.app_id)))
}

/// The overview's search given the keys, its cursor at the end of what's
/// in it if `to_end` (after a character typed while it didn't have them).
fn focus_search(to_end: bool) -> app::Task<Message> {
    let id = overview::SEARCH.clone();
    let focus = widget::text_input::focus(id.clone());
    if to_end {
        Task::batch([focus, widget::text_input::move_cursor_to_end(id)])
    } else {
        focus
    }
}

/// The switcher told when Alt or Super should have been seen held.
fn switcher_late(id: window::Id) -> app::Task<Message> {
    Task::future(async move {
        tokio::time::sleep(SWITCHER_LATE).await;
        cosmic::action::app(Message::Switcher(switcher::Message::Late(id)))
    })
}

/// With `QS_DEBUG_OPEN`, a panel opens a moment after start: "system",
/// "date", "osd", or a controls menu's name.
fn debug_open() -> app::Task<Message> {
    let request = match std::env::var("QS_DEBUG_OPEN").as_deref() {
        Ok("system") => Request::Open(Owner::System, None),
        Ok("date") => Request::Open(Owner::Date, None),
        Ok("osd") => Request::Volume(0.0),
        Ok("controls") => Request::Open(Owner::Controls, None),
        Ok(_) => return lift(controls::debug_open(), Message::Controls),
        Err(_) => return Task::none(),
    };
    Task::future(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        cosmic::action::app(Message::Bus(request))
    })
}

impl cosmic::Application for Daemon {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "dev.troy.Cabin.Daemon";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(mut core: app::Core, _flags: ()) -> (Self, app::Task<Message>) {
        core.set_app_type(cosmic::core::AppType::System);
        // Cabin asks for frost where it wants it; libcosmic's own would frost
        // whole surfaces (the overview's, over its window pictures).
        core.set_auto_blur(Default::default());
        // The design's font, loaded by hand: fontconfig may not see the Nix store.
        let font = ui::text::load_font().map(|()| done());
        let daemon = Self {
            core,
            controls: App::new(),
            clock: Clock::new(),
            current: None,
            places: [Place::default(); 4],
            order: Panel::ALL.to_vec(),
            drag: None,
            overlay: None,
            size: None,
            rects: Vec::new(),
            cursor: Point::ORIGIN,
            zone: None,
            keyboard: None,
            osd: None,
            osd_level: (0.0, false),
            osd_serial: 0,
            popups: None,
            popups_rects: Vec::new(),
            bars: Default::default(),
            windows: Vec::new(),
            window_commands: None,
            switcher: None,
            workspaces: Vec::new(),
            overview: None,
            picking: false,
            pictures: Default::default(),
            live_commands: None,
            live_on: live::Want::Off,
            apps: Vec::new(),
            favorites: Vec::new(),
        };
        (daemon, Task::batch([font, debug_open(), Self::load_apps()]))
    }

    fn style(&self) -> Option<iced::theme::Style> {
        Some(iced::theme::Style {
            background_color: Color::TRANSPARENT,
            text_color: palette::TEXT,
            icon_color: palette::TEXT,
        })
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        let task = match message {
            Message::Controls(message) => lift(self.controls.update(message), Message::Controls),
            Message::Clock(message) => lift(self.clock.update(message), Message::Clock),
            Message::Bus(request) => self.handle(request),
            // The overview's surface up: its search takes the keys.
            Message::Configured(id, _) if self.overview.as_ref().is_some_and(|o| o.id == id) => {
                focus_search(false)
            }
            Message::Configured(id, size) => {
                if Some(id) == self.overlay {
                    self.size = Some(size);
                    Task::none()
                } else if Some(id) == self.osd {
                    self.osd_frost()
                } else if Some(id) == self.popups {
                    self.popups_frost()
                } else if let Some(switcher) = self.switcher.as_mut().filter(|s| s.id == id) {
                    switcher.resized(size);
                    // Asked again: an ask before the surface is up is lost.
                    let again = Task::future(async {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        cosmic::action::app(Message::Switcher(switcher::Message::Refrost))
                    });
                    Task::batch([self.switcher_frost(), again])
                } else {
                    Task::none()
                }
            }
            Message::Closed(id) => {
                if Some(id) == self.overlay {
                    // Closed under us: start over with nothing up.
                    self.overlay = None;
                    self.size = None;
                    self.rects.clear();
                    self.current = None;
                    self.drag = None;
                    self.places = [Place::default(); 4];
                }
                if Some(id) == self.osd {
                    self.osd = None;
                }
                if Some(id) == self.popups {
                    self.popups = None;
                }
                if self.switcher.as_ref().is_some_and(|s| s.id == id) {
                    self.switcher = None;
                }
                if self.overview.as_ref().is_some_and(|o| o.id == id) {
                    self.overview = None;
                }
                Task::none()
            }
            Message::Cursor(id, at) => {
                if let Some(overview) = self.overview.as_mut().filter(|o| o.id == id) {
                    overview.moved(at);
                    return Task::none();
                }
                if Some(id) != self.overlay {
                    return Task::none();
                }
                self.cursor = at;
                if let (Some(drag), Some(size)) = (self.drag, self.size) {
                    // Kept where its grip can still be reached.
                    let width = drag.panel.width();
                    let x =
                        (drag.start.x + at.x - drag.from.x).clamp(80.0 - width, size.width - 80.0);
                    let y = (drag.start.y + at.y - drag.from.y).clamp(0.0, size.height - 40.0);
                    self.places[drag.panel.index()].at = Some(Point::new(x, y));
                }
                lift(
                    self.controls.update(controls::Message::CursorMoved(at)),
                    Message::Controls,
                )
            }
            Message::Released => {
                self.drag = None;
                self.overview_release()
            }
            Message::Escape if self.switcher.is_some() => self.close_switcher(false),
            // One thing at a time: a menu closes, a search clears, every
            // app gives way to the windows (the input let go of the keys on
            // Escape: it takes them back); then the overview closes. The
            // launcher just closes.
            Message::Escape
                if self.overview.as_ref().is_some_and(|o| {
                    o.menu.is_some() || (!o.light && (!o.query.is_empty() || o.all_apps))
                }) =>
            {
                if let Some(overview) = &mut self.overview {
                    if overview.menu.take().is_none() {
                        if overview.query.is_empty() {
                            overview.all_apps = false;
                        }
                        overview.query.clear();
                        overview.picked = 0;
                    }
                }
                focus_search(false)
            }
            Message::Escape if self.overview.is_some() => self.close_overview(None),
            Message::Key(key, modifiers) => {
                if self.switcher.is_some() {
                    match switcher::key(&key, modifiers) {
                        Some(message) => self.switcher_update(message),
                        None => Task::none(),
                    }
                } else if self.overview.is_some() {
                    match overview::key(&key, modifiers) {
                        Some(message) => self.overview_update(message),
                        None => Task::none(),
                    }
                } else {
                    Task::none()
                }
            }
            Message::Apps(apps, favorites) => {
                self.apps = apps;
                self.favorites = favorites;
                Task::none()
            }
            Message::Escape => match self.current {
                Some(Owner::Controls) => lift(
                    self.controls.update(controls::Message::Escape),
                    Message::Controls,
                ),
                Some(_) => {
                    self.current = None;
                    Task::none()
                }
                None => Task::none(),
            },
            Message::Front(panel) => {
                self.front(panel);
                Task::none()
            }
            Message::Grab(panel) => {
                let size = self.size.unwrap_or(Size::new(1280.0, 720.0));
                self.front(panel);
                self.drag = Some(Drag {
                    panel,
                    from: self.cursor,
                    start: self.position(panel, size),
                });
                Task::none()
            }
            Message::SnapBack(panel) => {
                // Home, and no longer pinned.
                self.drag = None;
                self.places[panel.index()] = Place::default();
                Task::none()
            }
            Message::TogglePin(panel) => {
                let place = &mut self.places[panel.index()];
                place.pinned = !place.pinned;
                // Unpinned while its button's panel isn't open: it goes.
                self.front(panel);
                Task::none()
            }
            Message::PressOutside => {
                self.current = None;
                if self.controls.menu.is_some() {
                    lift(
                        self.controls.update(controls::Message::CloseMenu),
                        Message::Controls,
                    )
                } else {
                    Task::none()
                }
            }
            Message::Bounds(rects) => {
                self.rects = rects;
                let again = Task::future(async {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    cosmic::action::app(Message::Refrost)
                });
                Task::batch([self.frost(), again])
            }
            Message::Refrost => self.frost(),
            Message::OsdRefrost => self.osd_frost(),
            Message::PopupsBounds(rects) => {
                self.popups_rects = rects;
                let input = match self.popups {
                    Some(id) => set_input_zone(id, Some(self.popups_rects.clone())),
                    None => Task::none(),
                };
                // Asked again: an ask before the surface is up is lost.
                let again = Task::future(async {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    cosmic::action::app(Message::PopupsRefrost)
                });
                Task::batch([input, self.popups_frost(), again])
            }
            Message::PopupsRefrost => self.popups_frost(),
            Message::OsdDone(serial) => match self.osd {
                Some(id) if serial == self.osd_serial => {
                    self.osd = None;
                    destroy_layer_surface(id)
                }
                _ => Task::none(),
            },
            Message::Switcher(message) => self.switcher_update(message),
            Message::Overview(message) => self.overview_update(message),
            Message::Windows(windows::Event::Workspaces(groups)) => {
                self.workspaces = groups;
                if let Some(overview) = &mut self.overview {
                    overview.pending = None;
                }
                Task::none()
            }
            Message::Windows(windows::Event::Ready(commands)) => {
                self.window_commands = Some(commands);
                Task::none()
            }
            Message::Windows(windows::Event::Windows(list)) => {
                // The workspaces' pictures stay; those of windows gone, go.
                self.pictures.retain(|id, _| {
                    id.starts_with(windows::WORKSPACE_KEY) || list.iter().any(|w| &w.id == id)
                });
                self.windows = list;
                // The overview's cards keep their order: a window new since
                // it opened (a tray icon showing its window) goes at the end
                // and stays there, focused or not; gone ones drop out.
                if let Some(overview) = &mut self.overview {
                    overview
                        .order
                        .retain(|id| self.windows.iter().any(|w| &w.id == id));
                    for w in &self.windows {
                        if !overview.order.contains(&w.id) {
                            overview.order.push(w.id.clone());
                        }
                    }
                }
                match &mut self.switcher {
                    Some(switcher) => {
                        let before = switcher.windows.len();
                        switcher.keep(&self.windows);
                        if switcher.windows.is_empty() {
                            self.close_switcher(false)
                        } else if switcher.windows.len() != before {
                            self.switcher_frost()
                        } else {
                            Task::none()
                        }
                    }
                    None => Task::none(),
                }
            }
            Message::Live(live::Event::Ready(commands)) => {
                self.live_on = live::Want::Off;
                self.live_commands = Some(commands);
                Task::none()
            }
            Message::Live(live::Event::Picture(key, buffer)) => {
                if self.live() != live::Want::Off {
                    self.pictures.insert(key, buffer);
                }
                Task::none()
            }
            Message::Windows(windows::Event::Unavailable) => {
                tracing::warn!("no toplevel protocols: the window switcher stays down");
                self.window_commands = None;
                Task::none()
            }
            Message::Done => Task::none(),
        };
        // Pictures on while something shows them; let go of them after,
        // so the compositor can free them.
        let live = self.live();
        if live == live::Want::Off {
            self.pictures.clear();
        }
        if live != self.live_on
            && self
                .live_commands
                .as_ref()
                .is_some_and(|commands| commands.try_send(live).is_ok())
        {
            self.live_on = live;
        }
        Task::batch([task, self.sync()])
    }

    fn view(&self) -> Element<'_, Message> {
        widget::text("").into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if Some(id) == self.overlay {
            self.overlay_view()
        } else if Some(id) == self.osd {
            self.osd_view()
        } else if Some(id) == self.popups {
            Placed::new(POPUPS_SIZE)
                .push(
                    self.clock.popups_view().map(Message::Clock),
                    Point::ORIGIN,
                    POPUPS_SIZE.width,
                )
                .on_bounds(self.popups_rects.clone(), Message::PopupsBounds)
                .into()
        } else if let Some(switcher) = self.switcher.as_ref().filter(|s| s.id == id) {
            switcher.view(&self.pictures).map(Message::Switcher)
        } else if let Some(overview) = self.overview.as_ref().filter(|o| o.id == id) {
            overview
                .view(
                    &self.windows,
                    &self.workspaces,
                    &self.pictures,
                    &self.apps,
                    &self.favorites,
                )
                .map(Message::Overview)
        } else {
            widget::text("").into()
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        // While a drag waits on something in the overview: frames, to
        // brighten it and press it when due.
        let waiting = if self.overview.as_ref().is_some_and(|o| o.spring.waiting()) {
            iced::time::every(ui::spring::FRAME).map(|_| Message::Overview(overview::Message::Frame))
        } else {
            Subscription::none()
        };
        Subscription::batch([
            waiting,
            bus::serve().map(Message::Bus),
            self.controls.subscription().map(Message::Controls),
            self.clock.subscription().map(Message::Clock),
            windows::subscription().map(Message::Windows),
            // Always: the thread stays warm, taking pictures only when told.
            live::subscription().map(Message::Live),
            window::resize_events().map(|(id, size)| Message::Configured(id, size)),
            event::listen_with(|event, status, id| match event {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::Cursor(id, position))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Left,
                )) => Some(Message::Released),
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                }) => Some(Message::Escape),
                // Ctrl and a digit picks a search result even while the
                // search has the keys: it takes every key, but types
                // nothing with Ctrl held.
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key, modifiers, ..
                }) if modifiers.control() && overview::chosen(&key).is_some() => {
                    Some(Message::Key(key, modifiers))
                }
                // Only keys no widget took: a focused text input (the
                // overview's search, a password) keeps its own.
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key, modifiers, ..
                }) if status == event::Status::Ignored => Some(Message::Key(key, modifiers)),
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => Some(
                    Message::Switcher(switcher::Message::Modifiers(id, modifiers)),
                ),
                iced::Event::Window(window::Event::Opened { size, .. }) => {
                    Some(Message::Configured(id, size))
                }
                _ => None,
            }),
        ])
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        Some(Message::Closed(id))
    }
}

pub fn run() -> iced::Result {
    cosmic::app::run::<Daemon>(
        app::Settings::default()
            .no_main_window(true)
            .exit_on_close(false),
        (),
    )
}
