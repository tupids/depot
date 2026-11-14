// SPDX-License-Identifier: GPL-3.0-only

//! The explorer drawn: a sheet of the panels' slate glass (the compositor
//! frosts behind it, so what's behind shows as light and shade, not text),
//! tabs for a title bar, the toolbar under the tab that's open, the places
//! and the folder, the status line; menus and questions over it all.

use std::path::{Path, PathBuf};

use cosmic::{
    Element,
    iced::{
        self, Alignment, Background, Border, Color, Length, Padding, Point, Shadow, Vector,
        advanced::widget::tree,
        clipboard::dnd::DndAction,
    },
    theme, widget,
};

use super::{
    Act, CELL_H, CELL_W, Dialog, Entry, FileList, Files, HEADER_H, Loc, MenuKind, Message, PAD,
    ROW_H, STATUS_H, Sort, TITLE_H, TOOL_H, Win, count, fs, mime, ops, portal,
};
use crate::ui::icon;
use crate::ui::{self, palette::{self, alpha, rgba}, text};

type E<'a> = Element<'a, Message>;
type Id = cosmic::iced::window::Id;

const RADIUS: f32 = 8.0;
/// A tab's height, down to the toolbar; the caption buttons' width.
const TAB_H: f32 = 36.0;
const CAPTION_W: f32 = 46.0;
/// A control's corners (buttons, fields, rows), as Windows rounds them.
const CORNER: f32 = 4.0;
const MENU_W: f32 = 248.0;
const MENU_ROW: f32 = 32.0;
const MENU_PAD: f32 = 4.0;
const MENU_SEP: f32 = 9.0;

// The panels' glass: the same slate, over the compositor's frost.
/// The sheet.
const GROUND: Color = palette::PANE;
/// The tab strip, a shade darker on the sheet.
const STRIP: Color = rgba(6, 10, 26, 0.32);
/// The open tab, and the toolbar under it: a shade lighter.
const BAR: Color = rgba(200, 220, 255, 0.07);
const LINE: Color = rgba(200, 220, 255, 0.12);
const MENU: Color = palette::CTX;
const FIELD: Color = rgba(8, 12, 28, 0.35);
const FIELD_EDGE: Color = rgba(200, 220, 255, 0.12);
const CONTROL: Color = rgba(200, 220, 255, 0.1);
const CONTROL_HOVER: Color = rgba(200, 220, 255, 0.16);
const HOVER: Color = rgba(200, 220, 255, 0.08);
/// A toggle that's on, the place that's open.
const ON: Color = rgba(200, 220, 255, 0.13);
const SELECTED: Color = rgba(169, 195, 236, 0.22);
const SELECTED_HOVER: Color = rgba(169, 195, 236, 0.28);
const FOCUS_EDGE: Color = rgba(169, 195, 236, 0.6);
const TEXT: Color = palette::TEXT;
const TEXT2: Color = palette::MUTED;
const TEXT3: Color = palette::FAINT;
const ACCENT: Color = palette::ACCENT;
const ACCENT_HOVER: Color = palette::ACCENT_HOVER;
const ON_ACCENT: Color = palette::ON_ACCENT;
const DANGER: Color = palette::RED;
const DANGER_HOVER: Color = palette::RED_HOVER;
const ON_DANGER: Color = palette::ON_RED;
/// The close button under the pointer.
const CLOSE: Color = palette::LOW;
/// The list's margin either side: the path bar starts where its rows do.
const LIST_PAD: f32 = 8.0;
const SIZE_W: f32 = 96.0;
const DATE_W: f32 = 150.0;
const KIND_W: f32 = 170.0;
/// The footer of an Open or Save dialog.
pub const CHOOSER_H: f32 = 60.0;

fn fill(color: Color, radius: f32) -> theme::Container<'static> {
    theme::Container::custom(move |_| widget::container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            radius: radius.into(),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn tinted(color: Color) -> theme::Container<'static> {
    theme::Container::custom(move |_| widget::container::Style {
        icon_color: Some(color),
        text_color: Some(color),
        ..Default::default()
    })
}

/// A flat button: clear, faintly lit under the pointer, lit when on.
fn flat(on: bool, radius: f32) -> theme::Button {
    flat_colored(on, radius, TEXT, HOVER)
}

fn flat_colored(on: bool, radius: f32, fg: Color, hover: Color) -> theme::Button {
    let style = move |hovered: bool, disabled: bool| widget::button::Style {
        background: Some(Background::Color(if on {
            ON
        } else if hovered && !disabled {
            hover
        } else {
            Color::TRANSPARENT
        })),
        border_radius: radius.into(),
        icon_color: Some(if disabled { alpha(fg, 0.3) } else { fg }),
        text_color: Some(if disabled { alpha(fg, 0.3) } else { fg }),
        ..widget::button::Style::new()
    };
    theme::Button::Custom {
        active: Box::new(move |_, _| style(false, false)),
        disabled: Box::new(move |_| style(false, true)),
        hovered: Box::new(move |_, _| style(true, false)),
        pressed: Box::new(move |_, _| style(true, false)),
    }
}

/// A dialog's button: the accent (or red) for the one that does it.
fn solid(color: Color, hover: Color, fg: Color) -> theme::Button {
    let style = move |hovered: bool| widget::button::Style {
        background: Some(Background::Color(if hovered { hover } else { color })),
        border_radius: CORNER.into(),
        icon_color: Some(fg),
        text_color: Some(fg),
        ..widget::button::Style::new()
    };
    theme::Button::Custom {
        active: Box::new(move |_, _| style(false)),
        disabled: Box::new(move |_| style(false)),
        hovered: Box::new(move |_, _| style(true)),
        pressed: Box::new(move |_, _| style(true)),
    }
}

/// A button's words. Colour set on a container: a button's own text colour
/// doesn't reach its content.
fn button_label<'a>(label: impl Into<String>, style: theme::Button, fg: Color, on_press: Option<Message>) -> E<'a> {
    let fg = if on_press.is_some() { fg } else { alpha(fg, 0.45) };
    widget::button::custom(
        widget::container(text::title(label.into()))
            .padding([0, 18])
            .center_y(Length::Fixed(32.0))
            .class(tinted(fg)),
    )
    .padding(0)
    .class(style)
    .on_press_maybe(on_press)
    .into()
}

fn secondary<'a>(label: impl Into<String>, on_press: Message) -> E<'a> {
    button_label(label, solid(CONTROL, CONTROL_HOVER, TEXT), TEXT, Some(on_press))
}

fn primary<'a>(label: impl Into<String>, on_press: Option<Message>) -> E<'a> {
    button_label(label, solid(ACCENT, ACCENT_HOVER, ON_ACCENT), ON_ACCENT, on_press)
}

fn danger<'a>(label: impl Into<String>, on_press: Message) -> E<'a> {
    button_label(label, solid(DANGER, DANGER_HOVER, ON_DANGER), ON_DANGER, Some(on_press))
}

/// A round icon button in the toolbar or the title bar.
fn tool<'a>(name: &str, on_press: Option<Message>, on: bool) -> E<'a> {
    let fg = if on_press.is_some() { TEXT } else { alpha(TEXT, 0.3) };
    widget::button::custom(widget::container(icon(name, 18)).center(Length::Fixed(34.0)).class(tinted(fg)))
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(32.0))
        .padding(0)
        .class(flat(on, CORNER))
        .on_press_maybe(on_press)
        .into()
}

fn input_style(radius: f32) -> theme::TextInput {
    let appearance = move |edge: Color| widget::text_input::Appearance {
        background: Background::Color(FIELD),
        border_radius: radius.into(),
        border_offset: None,
        border_width: 1.0,
        border_color: edge,
        label_color: TEXT,
        placeholder_color: TEXT3,
        selected_text_color: TEXT,
        icon_color: Some(TEXT2),
        text_color: Some(TEXT),
        selected_fill: alpha(ACCENT, 0.35),
    };
    theme::TextInput::Custom {
        active: Box::new(move |_| appearance(FIELD_EDGE)),
        error: Box::new(move |_| appearance(FIELD_EDGE)),
        hovered: Box::new(move |_| appearance(alpha(TEXT, 0.16))),
        focused: Box::new(move |_| appearance(ACCENT)),
        disabled: Box::new(move |_| appearance(FIELD_EDGE)),
    }
}

fn hspace(width: f32) -> E<'static> {
    widget::space::horizontal().width(Length::Fixed(width)).into()
}

fn vspace(height: f32) -> E<'static> {
    widget::space::vertical().height(Length::Fixed(height)).into()
}

fn grow() -> E<'static> {
    widget::space::horizontal().width(Length::Fill).into()
}

/// A thin bar: how far a job is.
fn bar<'a>(fraction: f32) -> E<'a> {
    let fraction = fraction.clamp(0.0, 1.0);
    let part = |portion: f32, color: Color| -> E<'a> {
        widget::container(widget::space::horizontal())
            .width(Length::FillPortion((portion * 1000.0).round().max(1.0) as u16))
            .height(Length::Fixed(3.0))
            .class(fill(color, 2.0))
            .into()
    };
    widget::container(widget::row::with_children(vec![part(fraction, ACCENT), part(1.0 - fraction, Color::TRANSPARENT)]))
        .width(Length::Fill)
        .class(fill(alpha(TEXT, 0.14), 2.0))
        .into()
}

/// A line across, or down.
fn line<'a>(width: Length, height: Length) -> E<'a> {
    widget::container(widget::space::horizontal())
        .width(width)
        .height(height)
        .class(fill(LINE, 0.0))
        .into()
}

/// A file's icon from the vscode-icons pack, as the editor shows it; the
/// kind's glyph in its tint until the pack is read, or without it.
fn glyph<'a>(entry: &Entry, size: u16) -> E<'a> {
    if let Some(handle) = super::file_icons::icon(entry) {
        return widget::svg(handle)
            .width(Length::Fixed(size as f32))
            .height(Length::Fixed(size as f32))
            .opacity(if entry.hidden { 0.6_f32 } else { 1.0 })
            .into();
    }
    let look = mime::look(entry.mime);
    let tint = if entry.hidden { alpha(look.tint, 0.6) } else { look.tint };
    let name = if entry.link && entry.dir { "folder-open" } else { look.icon };
    widget::container(icon(name, size)).class(tinted(tint)).into()
}

fn cut(text: &str, max: usize) -> String {
    crate::switcher::ellipsize(text, max)
}

/// A path's end, its start left out ("…/headless/play").
fn tail(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_owned();
    }
    std::iter::once('…').chain(chars[chars.len() + 1 - max..].iter().copied()).collect()
}

/// A long name with its middle left out, so names alike but for their end
/// ("Screenshot From … 19-52-49.png") stay apart.
fn middle(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_owned();
    }
    let tail = max / 2;
    let head = max - tail - 1;
    chars[..head].iter().chain(['…'].iter()).chain(chars[chars.len() - tail..].iter()).collect()
}

impl Files {
    pub(super) fn window<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let chooser = win.chooser.is_some();
        let mut body: Vec<E<'a>> = Vec::new();
        if win.sidebar() > 0.0 {
            body.push(self.sidebar(id, win));
            body.push(line(Length::Fixed(1.0), Length::Fill));
        }
        body.push(self.content(id, win));
        let foot = if chooser { self.chooser_bar(id, win) } else { self.status(id, win) };
        let column = widget::column::with_children(vec![
            self.title_bar(id, win),
            self.toolbar(id, win),
            widget::row::with_children(body).height(Length::Fill).into(),
            foot,
        ]);
        let radius = if win.square { 0.0 } else { RADIUS };
        // The panels' grain over the tint breaks up what the frost leaves.
        let sheet = widget::container(ui::behind::Behind::new(ui::grain::view(radius), column))
            .width(Length::Fill)
            .height(Length::Fill)
            .class(theme::Container::custom(move |_| widget::container::Style {
                background: Some(Background::Color(GROUND)),
                text_color: Some(TEXT),
                icon_color: Some(TEXT),
                border: Border {
                    radius: radius.into(),
                    width: if radius > 0.0 { 1.0 } else { 0.0 },
                    color: palette::PANE_BORDER,
                },
                ..Default::default()
            }));
        let mut layers: Vec<E<'a>> = vec![sheet.into()];
        if let Some(menu) = &win.menu {
            layers.push(self.menu(id, win, &menu.kind, menu.at));
        }
        if let Some(dialog) = &win.dialog {
            layers.push(self.dialog(id, win, dialog));
        }
        iced::widget::stack(layers).into()
    }

    // ---- the title bar: tabs, and the window's buttons

    fn title_bar<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let mut row: Vec<E<'a>> = vec![hspace(8.0)];
        match &win.chooser {
            Some(chooser) => {
                let title = if chooser.choice.title.is_empty() {
                    match chooser.choice.mode {
                        portal::Mode::Open { .. } => "Open".to_owned(),
                        _ => "Save".to_owned(),
                    }
                } else {
                    chooser.choice.title.clone()
                };
                row.push(
                    widget::container(text::heading(title))
                        .padding([0, 10])
                        .center_y(Length::Fill)
                        .into(),
                );
            }
            None => {
                let room = win.size.width - 3.0 * CAPTION_W - 60.0;
                let width = (room / win.tabs.len() as f32).clamp(90.0, 240.0);
                for (i, tab) in win.tabs.iter().enumerate() {
                    row.push(self.tab_button(id, i, tab, i == win.active, width, win.tabs.len() > 1));
                }
                row.push(
                    widget::container(tool("plus", Some(Message::NewTab(id, None)), false))
                        .padding([0, 4])
                        .center_y(Length::Fill)
                        .into(),
                );
            }
        }
        // The rest drags the window; a double click fills the screen.
        row.push(
            widget::mouse_area(widget::container(widget::space::horizontal()).width(Length::Fill).height(Length::Fill))
                .on_drag(Message::Drag(id))
                .on_double_click(Message::ToggleMaximize(id))
                .into(),
        );
        // Windows' caption buttons: wide, square, the close one red under
        // the pointer and rounded with the window's corner.
        let corner = if win.square { 0.0 } else { RADIUS - 1.0 };
        let caption = |name: &str, message: Message, hover: Color, radius: [f32; 4]| -> E<'a> {
            let style = move |hovered: bool| widget::button::Style {
                background: Some(Background::Color(if hovered { hover } else { Color::TRANSPARENT })),
                border_radius: radius.into(),
                icon_color: Some(TEXT),
                text_color: Some(TEXT),
                ..widget::button::Style::new()
            };
            widget::button::custom(widget::container(icon(name, 16)).center(Length::Fill).class(tinted(TEXT)))
                .width(Length::Fixed(CAPTION_W))
                .height(Length::Fill)
                .padding(0)
                .class(theme::Button::Custom {
                    active: Box::new(move |_, _| style(false)),
                    disabled: Box::new(move |_| style(false)),
                    hovered: Box::new(move |_, _| style(true)),
                    pressed: Box::new(move |_, _| style(true)),
                })
                .on_press(message)
                .into()
        };
        if win.chooser.is_none() {
            row.push(caption("minus", Message::Minimize(id), HOVER, [0.0; 4]));
            row.push(caption(
                if win.maximized { "squares" } else { "square" },
                Message::ToggleMaximize(id),
                HOVER,
                [0.0; 4],
            ));
        }
        row.push(caption("x", Message::Close(id), CLOSE, [0.0, corner, 0.0, 0.0]));
        widget::container(
            widget::row::with_children(row)
                .height(Length::Fixed(TITLE_H))
                .align_y(Alignment::End),
        )
        .class(theme::Container::custom(move |_| widget::container::Style {
            background: Some(Background::Color(STRIP)),
            border: Border {
                radius: [corner, corner, 0.0, 0.0].into(),
                ..Default::default()
            },
            ..Default::default()
        }))
        .into()
    }

    /// A tab as Windows draws one: the open one in the toolbar's colour,
    /// joined to it, its top corners rounded; the others on the strip.
    fn tab_button<'a>(&'a self, id: Id, index: usize, tab: &'a super::Tab, active: bool, width: f32, closable: bool) -> E<'a> {
        let title = match &tab.search {
            Some(search) => format!("“{}”", search.query),
            None => tab.loc.title(),
        };
        let chars = ((width - 70.0) / 7.0).max(4.0) as usize;
        let glyph: &str = if tab.search.is_some() { "search" } else { tab.loc.icon() };
        let mut parts: Vec<E<'a>> = vec![
            widget::container(icon(glyph, 16)).class(tinted(if active { TEXT } else { TEXT2 })).into(),
            widget::container(text::body(cut(&title, chars)))
                .width(Length::Fill)
                .class(tinted(if active { TEXT } else { TEXT2 }))
                .into(),
        ];
        if closable {
            parts.push(
                widget::button::custom(widget::container(icon("x", 14)).center(Length::Fixed(24.0)).class(tinted(TEXT2)))
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(24.0))
                    .padding(0)
                    .class(flat(false, CORNER))
                    .on_press(Message::Do(id, Act::CloseTab(index)))
                    .into(),
            );
        }
        let content = widget::row::with_children(parts)
            .spacing(10)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .padding([0, 6, 0, 12]);
        let style = move |hovered: bool| widget::button::Style {
            background: Some(Background::Color(if active {
                BAR
            } else if hovered {
                rgba(255, 255, 255, 0.05)
            } else {
                Color::TRANSPARENT
            })),
            border_radius: [RADIUS, RADIUS, 0.0, 0.0].into(),
            ..widget::button::Style::new()
        };
        let button = widget::button::custom(content)
            .width(Length::Fixed(width))
            .height(Length::Fixed(TAB_H))
            .padding(0)
            .class(theme::Button::Custom {
                active: Box::new(move |_, _| style(false)),
                disabled: Box::new(move |_| style(false)),
                hovered: Box::new(move |_, _| style(true)),
                pressed: Box::new(move |_, _| style(true)),
            })
            .on_press(Message::PickTab(id, index));
        widget::mouse_area(button)
            .on_middle_press(Message::Do(id, Act::CloseTab(index)))
            .on_right_press(Message::Menu(id, MenuKind::Tab(index)))
            .into()
    }

    // ---- the toolbar: back, forward, up, the path, the search, the view

    fn toolbar<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let tab = win.tab();
        let path: E<'a> = match &tab.path_edit {
            Some(edit) => widget::text_input("Type a folder", edit.clone())
                .id(win.path_id.clone())
                .on_input(move |t| Message::PathInput(id, t))
                .on_submit(move |_| Message::PathGo(id))
                .size(14)
                .padding([6, 12])
                .width(Length::Fill)
                .style(input_style(CORNER))
                .into(),
            None => self.crumbs(id, win),
        };
        let query = tab.search.as_ref().map(|s| s.query.clone()).unwrap_or_default();
        let search_icon = widget::container(icon("search", 18))
            .padding([0, 0, 0, 10])
            .class(tinted(TEXT2));
        let placeholder = match &tab.loc {
            Loc::Trash => "Search the Trash".to_owned(),
            loc => format!("Search {}", cut(&loc.title(), 18)),
        };
        let search = widget::text_input(placeholder, query)
            .id(win.search_id.clone())
            .on_input(move |q| Message::SearchInput(id, q))
            .on_submit(move |_| Message::SearchSubmit(id))
            .leading_icon(search_icon.into())
            .size(14)
            .padding([6, 10])
            .width(Length::Fixed(if win.size.width > 900.0 { 260.0 } else { 180.0 }))
            .style(input_style(CORNER));
        let can_up = match &tab.loc {
            Loc::Dir(dir) => dir.parent().is_some(),
            Loc::Trash => true,
        };
        let grid = self.prefs.grid;
        let views = widget::row::with_children(vec![
            tool("list", Some(Message::Do(id, Act::Grid(false))), !grid),
            tool("layout-grid", Some(Message::Do(id, Act::Grid(true))), grid),
        ])
        .spacing(2);
        // Back's arrow over the places' icons; the path where the list's
        // rows start; the last button where they end.
        let nav = widget::row::with_children(vec![
            hspace(13.0),
            tool("arrow-left", (!tab.back.is_empty()).then_some(Message::Back(id)), false),
            tool("arrow-right", (!tab.forward.is_empty()).then_some(Message::Forward(id)), false),
            tool("arrow-up", can_up.then_some(Message::Up(id)), false),
        ])
        .spacing(2)
        .align_y(Alignment::Center);
        let nav = if win.sidebar() > 0.0 {
            widget::container(nav).width(Length::Fixed(win.sidebar() + 1.0 + LIST_PAD))
        } else {
            widget::container(nav).padding([0.0, LIST_PAD, 0.0, 0.0])
        };
        let row = widget::row::with_children(vec![
            nav.into(),
            path,
            hspace(8.0),
            search.into(),
            hspace(4.0),
            views.into(),
            tool("dots", Some(Message::Menu(id, MenuKind::More)), matches!(win.menu.as_ref().map(|m| &m.kind), Some(MenuKind::More))),
            hspace(LIST_PAD),
        ])
        .spacing(2)
        .height(Length::Fixed(TOOL_H - 1.0))
        .align_y(Alignment::Center);
        widget::container(widget::column::with_children(vec![
            row.into(),
            line(Length::Fill, Length::Fixed(1.0)),
        ]))
        .class(fill(BAR, 0.0))
        .into()
    }

    /// The path as buttons, Home or Computer first; a click beside them
    /// types it instead.
    fn crumbs<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let tab = win.tab();
        let mut crumbs: Vec<(String, Option<Loc>)> = Vec::new();
        match &tab.loc {
            Loc::Trash => crumbs.push(("Trash".into(), Some(Loc::Trash))),
            Loc::Dir(dir) => {
                let home = fs::home();
                let (start, rest) = match dir.strip_prefix(&home) {
                    Ok(rest) => (("Home".to_owned(), home.clone()), rest.to_owned()),
                    Err(_) => (("Computer".to_owned(), PathBuf::from("/")), dir.strip_prefix("/").unwrap_or(dir).to_owned()),
                };
                crumbs.push((start.0, Some(Loc::Dir(start.1.clone()))));
                let mut at = start.1;
                for part in rest.components() {
                    at = at.join(part);
                    crumbs.push((part.as_os_str().to_string_lossy().into_owned(), Some(Loc::Dir(at.clone()))));
                }
            }
        }
        // As many as fit, from the end.
        let room = (win.size.width - 520.0).max(160.0);
        let width = |label: &str| label.chars().count().min(24) as f32 * 7.4 + 22.0 + 18.0;
        let mut used = 0.0;
        let mut first = crumbs.len();
        while first > 0 && used + width(&crumbs[first - 1].0) < room {
            used += width(&crumbs[first - 1].0);
            first -= 1;
        }
        first = first.min(crumbs.len() - 1);
        let last = crumbs.len() - 1;
        let mut row: Vec<E<'a>> = Vec::new();
        if first > 0 {
            row.push(
                widget::button::custom(widget::container(text::body("…")).padding([0, 8]).center_y(Length::Fixed(26.0)))
                    .padding(0)
                    .class(flat(false, CORNER))
                    .on_press(Message::EditPath(id))
                    .into(),
            );
            row.push(widget::container(icon("chevron-right", 16)).class(tinted(TEXT3)).into());
        }
        for (i, (label, loc)) in crumbs.into_iter().enumerate().skip(first) {
            let label = cut(&label, 24);
            let content: E<'a> = if i == last { text::title(label).into() } else { text::body(label).into() };
            let target = i != last && win.chooser.is_none();
            let mut button = widget::button::custom(widget::container(content).padding([0, 8]).center_y(Length::Fixed(26.0)))
                .padding(0)
                .class(flat(false, CORNER))
                .on_press_maybe(loc.clone().map(|l| Message::Go(id, l)));
            if i == last {
                button = button.on_press(Message::EditPath(id));
            }
            let button: E<'a> = match (target, loc) {
                (true, Some(Loc::Dir(dir))) => self.drop_target(id, button, dir),
                _ => button.into(),
            };
            row.push(button);
            if i != last {
                row.push(widget::container(icon("chevron-right", 16)).class(tinted(TEXT3)).into());
            }
        }
        let crumbs = widget::row::with_children(row).spacing(2).align_y(Alignment::Center);
        let field = widget::container(crumbs)
            .padding([0, 3])
            .width(Length::Fill)
            .height(Length::Fixed(32.0))
            .center_y(Length::Fixed(32.0))
            .class(theme::Container::custom(|_| widget::container::Style {
                background: Some(Background::Color(FIELD)),
                border: Border {
                    radius: CORNER.into(),
                    width: 1.0,
                    color: FIELD_EDGE,
                },
                ..Default::default()
            }));
        widget::mouse_area(field).on_press(Message::EditPath(id)).into()
    }

    /// Something files can be dropped on: into this folder.
    fn drop_target<'a>(&'a self, id: Id, child: impl Into<E<'a>>, dir: PathBuf) -> E<'a> {
        let (on_drop, enter) = (dir.clone(), dir);
        widget::dnd_destination::dnd_destination_for_data::<FileList, Message>(child, move |data, action| {
            Message::Dropped(id, on_drop.clone(), data, action)
        })
        .on_enter(move |_, _, _| Message::DragOver(id, Some(enter.clone())))
        .on_leave(move || Message::DragOver(id, None))
        .into()
    }

    // ---- the sidebar

    /// The places, each a row of the list's height, the first level with
    /// the list's first row, so the two read across.
    fn sidebar<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let here = &win.tab().loc;
        let chooser = win.chooser.is_some();
        let mut rows: Vec<E<'a>> = Vec::new();
        let place = |name: String, glyph: &'static str, loc: Loc, note: Option<String>, bookmark: bool| -> E<'a> {
            let on = *here == loc;
            let dropping = matches!(&loc, Loc::Dir(d) if win.drop_on.as_ref() == Some(d));
            // Windows' mark for the place that's open: a short accent bar.
            let mark: E<'a> = if on {
                widget::container(widget::space::horizontal())
                    .width(Length::Fixed(3.0))
                    .height(Length::Fixed(16.0))
                    .class(fill(ACCENT, 1.5))
                    .into()
            } else {
                hspace(3.0)
            };
            let mut parts: Vec<E<'a>> = vec![
                mark,
                hspace(9.0),
                widget::container(icon(glyph, 18)).class(tinted(if on { TEXT } else { TEXT2 })).into(),
                hspace(12.0),
                widget::container(text::row(cut(&name, 20)).wrapping(iced::widget::text::Wrapping::None))
                    .width(Length::Fill)
                    .clip(true)
                    .into(),
            ];
            if let Some(note) = note {
                parts.push(widget::container(text::small(note)).padding([0, 10, 0, 6]).class(tinted(TEXT3)).into());
            }
            let content = widget::row::with_children(parts)
                .height(Length::Fill)
                .align_y(Alignment::Center);
            let button = widget::button::custom(content)
                .width(Length::Fill)
                .height(Length::Fixed(ROW_H - 2.0))
                .padding(0)
                .class(flat(on || dropping, CORNER))
                .on_press(Message::Go(id, loc.clone()));
            let area: E<'a> = match &loc {
                Loc::Dir(dir) => widget::mouse_area(button)
                    .on_right_press(Message::Menu(id, MenuKind::Place(dir.clone(), bookmark)))
                    .on_middle_press(Message::Do(id, Act::PlaceInTab(dir.clone())))
                    .into(),
                Loc::Trash => button.into(),
            };
            let target: E<'a> = match loc {
                Loc::Dir(dir) if !chooser => self.drop_target(id, area, dir),
                Loc::Trash if !chooser => widget::dnd_destination::dnd_destination_for_data::<FileList, Message>(area, move |data, _| {
                    Message::Dropped(id, ops::home_trash(), data, DndAction::Move)
                })
                .into(),
                _ => area,
            };
            widget::container(target).padding([1, 0]).height(Length::Fixed(ROW_H)).into()
        };
        for p in &self.places {
            rows.push(place(p.name.clone(), p.icon, Loc::Dir(p.path.clone()), None, false));
        }
        if !chooser {
            rows.push(place("Trash".into(), "trash", Loc::Trash, None, false));
        }
        // A heading takes a row too, so the rows keep in step with the list's.
        let heading = |label: &str| -> E<'a> {
            widget::container(text::small(label.to_owned()))
                .padding([0, 12])
                .height(Length::Fixed(ROW_H))
                .align_y(Alignment::End)
                .class(tinted(TEXT3))
                .into()
        };
        if !self.bookmarks.is_empty() {
            rows.push(heading("Bookmarks"));
            for b in &self.bookmarks {
                rows.push(place(b.name.clone(), b.icon, Loc::Dir(b.path.clone()), None, true));
            }
        }
        rows.push(heading("Drives"));
        for (d, room) in &self.drives {
            let free = room.map(|(free, _)| format!("{} free", fs::size(free)));
            rows.push(place(d.name.clone(), d.icon, Loc::Dir(d.path.clone()), free, false));
        }
        let top = if self.prefs.grid { PAD } else { HEADER_H };
        let list = widget::scrollable(widget::column::with_children(rows).padding([top, 8.0, 8.0, 8.0]))
            .height(Length::Fill);
        widget::container(list)
            .width(Length::Fixed(win.sidebar()))
            .height(Length::Fill)
            .into()
    }

    // ---- the folder

    fn content<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let tab = win.tab();
        let grid = self.prefs.grid;
        let mut parts: Vec<E<'a>> = Vec::new();
        if !grid {
            parts.push(self.header(id, win));
        }
        let empty = tab.shown.is_empty() && !tab.loading;
        let note: Option<String> = if let Some(err) = &tab.error {
            Some(format!("Can't open this folder: {err}"))
        } else if empty {
            Some(match (&tab.search, &tab.loc) {
                (Some(s), _) if s.running => "Searching…".into(),
                (Some(_), _) => "Nothing found".into(),
                (None, Loc::Trash) => "The Trash is empty".into(),
                (None, _) => "This folder is empty".into(),
            })
        } else {
            None
        };
        let n = tab.shown.len();
        let range = self.in_view(win);
        let hovered = self.hovered(win);
        let height = win.view_height();
        let (top, bottom, rows): (f32, f32, Vec<E<'a>>) = if grid {
            let columns = win.columns();
            let first_row = range.start / columns;
            let last_row = range.end.div_ceil(columns);
            let total_rows = n.div_ceil(columns);
            let mut rows = Vec::new();
            for r in first_row..last_row {
                let cells: Vec<E<'a>> = (r * columns..((r + 1) * columns).min(n))
                    .map(|i| self.cell(id, win, i, hovered == Some(i)))
                    .collect();
                rows.push(widget::row::with_children(cells).height(Length::Fixed(CELL_H)).into());
            }
            (
                PAD + first_row as f32 * CELL_H,
                (total_rows.saturating_sub(last_row)) as f32 * CELL_H + PAD,
                rows,
            )
        } else {
            let rows = range
                .clone()
                .map(|i| self.row(id, win, i, hovered == Some(i)))
                .collect();
            (range.start as f32 * ROW_H, (n - range.end) as f32 * ROW_H + PAD, rows)
        };
        let mut column: Vec<E<'a>> = vec![vspace(top)];
        column.extend(rows);
        column.push(vspace(bottom));
        let used = top + bottom + (range.end - range.start) as f32 * if grid { CELL_H / win.columns() as f32 } else { ROW_H };
        // The empty room under the last row is the folder's too (a right
        // click there, a band started there).
        // Short of the view by a hair, so no scroll bar for nothing.
        if used + 2.0 < height {
            column.push(vspace(height - used - 2.0));
        }
        let mut list = widget::column::with_children(column)
            .width(Length::Fill)
            .padding([0.0, LIST_PAD]);
        if let Some(note) = note {
            list = widget::column::with_children(vec![
                vspace((height / 2.0 - 30.0).max(20.0)),
                widget::container(text::body(note))
                    .center_x(Length::Fill)
                    .class(tinted(TEXT3))
                    .into(),
                vspace(height / 2.0),
            ])
            .width(Length::Fill);
        }
        let mut layers: Vec<E<'a>> = vec![list.into()];
        if let Some((start, now, _)) = &win.band {
            let (x, y) = (start.x.min(now.x).max(0.0), start.y.min(now.y).max(0.0));
            let (w, h) = ((start.x - now.x).abs(), (start.y - now.y).abs());
            layers.push(
                widget::container(
                    widget::container(widget::space::horizontal())
                        .width(Length::Fixed(w.max(1.0)))
                        .height(Length::Fixed(h.max(1.0)))
                        .class(theme::Container::custom(|_| widget::container::Style {
                            background: Some(Background::Color(alpha(ACCENT, 0.14))),
                            border: Border {
                                radius: 2.0.into(),
                                width: 1.0,
                                color: alpha(ACCENT, 0.7),
                            },
                            ..Default::default()
                        })),
                )
                .padding(Padding {
                    top: y,
                    left: x,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
            );
        }
        let background = widget::mouse_area(iced::widget::stack(layers))
            .on_press(Message::BandStart(id))
            .on_right_press(Message::RightPress(id, None));
        let background: E<'a> = match tab.loc.dir() {
            Some(dir) if win.chooser.is_none() => self.drop_target(id, background, dir.to_owned()),
            _ => background.into(),
        };
        let scroll = widget::scrollable(background)
            .id(win.scroll_id.clone())
            .on_scroll(move |viewport| Message::Scrolled(id, viewport.absolute_offset().y))
            .width(Length::Fill)
            .height(Length::Fill);
        parts.push(scroll.into());
        widget::container(widget::column::with_children(parts))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// The item under the pointer, worked out from where the rows are.
    fn hovered(&self, win: &Win) -> Option<usize> {
        if win.menu.is_some() || win.dialog.is_some() || win.band.is_some() {
            return None;
        }
        self.item_at(win, win.cursor)
    }

    /// The item at a point in the window, from where the rows are laid.
    pub(super) fn item_at(&self, win: &Win, at: Point) -> Option<usize> {
        let at = self.content_point(win, at)?;
        let index = if self.prefs.grid {
            let columns = win.columns();
            let col = ((at.x - PAD) / CELL_W).floor();
            let row = ((at.y - PAD) / CELL_H).floor();
            if col < 0.0 || row < 0.0 || col as usize >= columns {
                return None;
            }
            row as usize * columns + col as usize
        } else {
            (at.y / ROW_H).floor() as usize
        };
        (index < win.tab().shown.len()).then_some(index)
    }

    /// A point in the window as a point in the list's content, if it's
    /// over the list.
    pub(super) fn content_point(&self, win: &Win, at: Point) -> Option<Point> {
        let top = TITLE_H + TOOL_H + if self.prefs.grid { 0.0 } else { HEADER_H };
        let foot = if win.chooser.is_some() { CHOOSER_H } else { STATUS_H };
        if at.x < win.sidebar() || at.y < top || at.x > win.size.width - PAD || at.y > win.size.height - foot {
            return None;
        }
        Some(self.band_point(win, at))
    }

    /// The same wherever it is: a band dragged past the list's edge.
    pub(super) fn band_point(&self, win: &Win, at: Point) -> Point {
        let top = TITLE_H + TOOL_H + if self.prefs.grid { 0.0 } else { HEADER_H };
        Point::new(at.x - win.sidebar(), (at.y - top + win.tab().scroll).max(0.0))
    }

    fn header<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let tab = win.tab();
        let column = |label: &str, sort: Option<Sort>, width: Length, right: bool| -> E<'a> {
            let on = sort.is_some_and(|s| s == self.prefs.sort);
            // The arrow's room always kept, on the far side from the column's
            // edge, so the label never moves when the sort lands on it.
            let arrow: E<'a> = if on {
                icon(if self.prefs.descending { "chevron-down" } else { "chevron-up" }, 16).into()
            } else {
                hspace(16.0)
            };
            let label: E<'a> = text::small(label.to_owned()).into();
            let parts: Vec<E<'a>> = if right { vec![arrow, label] } else { vec![label, arrow] };
            let content = widget::container(
                widget::row::with_children(parts).spacing(4).align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(if right { Alignment::End } else { Alignment::Start })
            .align_y(Alignment::Center)
            .padding([0, 8])
            .class(tinted(if on { TEXT } else { TEXT2 }));
            widget::button::custom(content)
                .width(width)
                .height(Length::Fixed(HEADER_H - 5.0))
                .padding(0)
                .class(flat_colored(false, CORNER, if on { TEXT } else { TEXT2 }, HOVER))
                .on_press_maybe(sort.map(|s| Message::Do(id, Act::Sort(s))))
                .into()
        };
        let shown = Shown::of(win);
        let mut columns: Vec<E<'a>> = vec![hspace(30.0)];
        if tab.in_trash() || tab.search.is_some() {
            let (place, date) = if tab.in_trash() { ("Was in", "Deleted") } else { ("In", "Modified") };
            columns.push(column("Name", Some(Sort::Name), Length::FillPortion(3), false));
            if shown.place {
                columns.push(column(place, None, Length::FillPortion(2), false));
            }
            if shown.date {
                columns.push(column(date, Some(Sort::Modified), Length::Fixed(DATE_W), false));
            }
            if shown.size {
                columns.push(column("Size", Some(Sort::Size), Length::Fixed(SIZE_W), true));
            }
        } else {
            columns.push(column("Name", Some(Sort::Name), Length::Fill, false));
            if shown.size {
                columns.push(column("Size", Some(Sort::Size), Length::Fixed(SIZE_W), true));
            }
            if shown.date {
                columns.push(column("Modified", Some(Sort::Modified), Length::Fixed(DATE_W), false));
            }
            if shown.kind {
                columns.push(column("Type", Some(Sort::Kind), Length::Fixed(KIND_W), false));
            }
        }
        // Lined up with the rows: the list's margin, and a row's own on the right.
        widget::column::with_children(vec![
            widget::container(
                widget::row::with_children(columns)
                    .align_y(Alignment::Center)
                    .padding([0.0, LIST_PAD + 12.0, 0.0, LIST_PAD]),
            )
            .height(Length::Fixed(HEADER_H - 1.0))
            .center_y(Length::Fixed(HEADER_H - 1.0))
            .into(),
            widget::container(line(Length::Fill, Length::Fixed(1.0))).padding([0.0, LIST_PAD]).into(),
        ])
        .into()
    }

    fn item_style(&self, win: &Win, entry: &Entry, hovered: bool) -> theme::Container<'static> {
        let tab = win.tab();
        let selected = tab.selected.contains(&entry.path);
        let focused = tab.focus.as_ref() == Some(&entry.path) && win.focused;
        let dropping = win.drop_on.as_ref() == Some(&entry.path);
        theme::Container::custom(move |_| widget::container::Style {
            background: Some(Background::Color(match (selected || dropping, hovered) {
                (true, true) => SELECTED_HOVER,
                (true, false) => SELECTED,
                (false, true) => HOVER,
                (false, false) => Color::TRANSPARENT,
            })),
            border: Border {
                radius: CORNER.into(),
                width: if focused || dropping { 1.0 } else { 0.0 },
                color: if dropping { ACCENT } else { FOCUS_EDGE },
            },
            text_color: Some(TEXT),
            icon_color: Some(TEXT),
            ..Default::default()
        })
    }

    /// What an item's events do, and what dragging it carries.
    fn interactive<'a>(&'a self, id: Id, win: &'a Win, i: usize, entry: &'a Entry, content: impl Into<E<'a>>) -> E<'a> {
        let area = widget::mouse_area(content)
            .on_press(Message::Press(id, i))
            .on_double_click(Message::Activate(id, i))
            .on_right_press(Message::RightPress(id, Some(i)))
            .on_middle_press(Message::MiddlePress(id, i));
        let tab = win.tab();
        if win.chooser.is_some() || tab.in_trash() || tab.rename.as_ref().is_some_and(|(p, _)| *p == entry.path) {
            return area.into();
        }
        let paths: Vec<PathBuf> = if tab.selected.contains(&entry.path) {
            tab.selected_paths()
        } else {
            vec![entry.path.clone()]
        };
        let label = match paths.as_slice() {
            [one] => cut(&ops::name(one), 30),
            many => count(many.len()),
        };
        let look = mime::look(entry.mime);
        let carried = paths.clone();
        let source = widget::dnd_source::<Message, FileList>(area)
            .drag_content(move || FileList {
                paths: carried.clone(),
                cut: false,
            })
            .drag_icon(move |offset| {
                let pill = widget::container(
                    widget::row::with_children(vec![
                        widget::container(icon(look.icon, 16)).class(tinted(look.tint)).into(),
                        text::body(label.clone()).into(),
                    ])
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 12])
                .class(theme::Container::custom(|_| widget::container::Style {
                    background: Some(Background::Color(MENU)),
                    text_color: Some(TEXT),
                    border: Border {
                        radius: RADIUS.into(),
                        width: 1.0,
                        color: alpha(TEXT, 0.15),
                    },
                    ..Default::default()
                }));
                // Set beside the pointer.
                let placed: Element<'static, ()> = widget::container(pill)
                    .padding(Padding {
                        top: (offset.y + 6.0).max(0.0),
                        left: (offset.x + 10.0).max(0.0),
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into();
                (placed, tree::State::None, offset)
            })
            .on_start(Some(Message::DragStarted(id)));
        if entry.dir {
            self.drop_target(id, source, entry.path.clone())
        } else {
            source.into()
        }
    }

    fn picture<'a>(&'a self, entry: &'a Entry, width: f32, height: f32) -> Option<E<'a>> {
        let handle = self.thumbs.get(&entry.path)?;
        Some(
            widget::image(handle.clone())
                .width(Length::Fixed(width))
                .height(Length::Fixed(height))
                .content_fit(iced::ContentFit::Contain)
                .into(),
        )
    }

    fn row<'a>(&'a self, id: Id, win: &'a Win, i: usize, hovered: bool) -> E<'a> {
        let tab = win.tab();
        let Some(entry) = tab.entry(i) else {
            return vspace(ROW_H);
        };
        let art = self
            .picture(entry, 22.0, 20.0)
            .unwrap_or_else(|| glyph(entry, 20));
        let name: E<'a> = match &tab.rename {
            Some((path, value)) if *path == entry.path => widget::text_input("", value.clone())
                .id(win.rename_id.clone())
                .on_input(move |t| Message::RenameInput(id, t))
                .on_submit(move |_| Message::RenameDone(id))
                .size(13.5)
                .padding([4, 8])
                .style(input_style(6.0))
                .into(),
            _ => {
                let label = text::row(entry.name.clone()).wrapping(iced::widget::text::Wrapping::None);
                let label = if entry.hidden { widget::container(label).class(tinted(TEXT2)) } else { widget::container(label) };
                label.clip(true).into()
            }
        };
        let faint = |s: String, width: Length, right: bool| -> E<'a> {
            widget::container(text::small(s).wrapping(iced::widget::text::Wrapping::None))
                .width(width)
                .clip(true)
                .padding([0, 8])
                .align_x(if right { Alignment::End } else { Alignment::Start })
                .class(tinted(TEXT2))
                .into()
        };
        let shown = Shown::of(win);
        let size = if entry.dir { String::new() } else { fs::size(entry.size) };
        let modified = entry.modified.map(fs::when).unwrap_or_default();
        let mut cells: Vec<E<'a>> = vec![
            widget::container(art).center_x(Length::Fixed(30.0)).into(),
        ];
        // Room for a path in its column, as characters.
        let place_chars = ((win.list_width() - 30.0 - DATE_W - SIZE_W - 60.0) * 0.4 / 7.0).max(8.0) as usize;
        if tab.in_trash() {
            let from = entry
                .trashed
                .as_ref()
                .and_then(|(p, _)| p.parent().map(display))
                .map(|p| tail(&p, place_chars))
                .unwrap_or_default();
            cells.push(widget::container(name).width(Length::FillPortion(3)).padding([0, 8]).into());
            if shown.place {
                cells.push(faint(from, Length::FillPortion(2), false));
            }
            if shown.date {
                cells.push(faint(modified.clone(), Length::Fixed(DATE_W), false));
            }
            if shown.size {
                cells.push(faint(size, Length::Fixed(SIZE_W), true));
            }
        } else if tab.search.is_some() {
            let root = tab.loc.dir().unwrap_or(Path::new("/"));
            let within = entry
                .path
                .parent()
                .map(|p| match p.strip_prefix(root) {
                    Ok(rel) if rel.as_os_str().is_empty() => "here".to_owned(),
                    Ok(rel) => tail(&rel.to_string_lossy(), place_chars),
                    Err(_) => tail(&display(p), place_chars),
                })
                .unwrap_or_default();
            cells.push(widget::container(name).width(Length::FillPortion(3)).padding([0, 8]).into());
            if shown.place {
                cells.push(faint(within, Length::FillPortion(2), false));
            }
            if shown.date {
                cells.push(faint(modified, Length::Fixed(DATE_W), false));
            }
            if shown.size {
                cells.push(faint(size, Length::Fixed(SIZE_W), true));
            }
        } else {
            cells.push(widget::container(name).width(Length::Fill).padding([0, 8]).into());
            if shown.size {
                cells.push(faint(size, Length::Fixed(SIZE_W), true));
            }
            if shown.date {
                cells.push(faint(modified, Length::Fixed(DATE_W), false));
            }
            if shown.kind {
                cells.push(faint(kind_name(entry), Length::Fixed(KIND_W), false));
            }
        }
        let row = widget::container(
            widget::row::with_children(cells)
                .align_y(Alignment::Center)
                .height(Length::Fixed(ROW_H - 2.0)),
        )
        .padding([0, 12, 0, 0])
        .width(Length::Fill)
        .class(self.item_style(win, entry, hovered));
        widget::container(self.interactive(id, win, i, entry, row))
            .padding([1, 0])
            .height(Length::Fixed(ROW_H))
            .into()
    }

    fn cell<'a>(&'a self, id: Id, win: &'a Win, i: usize, hovered: bool) -> E<'a> {
        let tab = win.tab();
        let Some(entry) = tab.entry(i) else {
            return hspace(CELL_W);
        };
        let art = self
            .picture(entry, 92.0, 70.0)
            .unwrap_or_else(|| glyph(entry, 54));
        let name: E<'a> = match &tab.rename {
            Some((path, value)) if *path == entry.path => widget::text_input("", value.clone())
                .id(win.rename_id.clone())
                .on_input(move |t| Message::RenameInput(id, t))
                .on_submit(move |_| Message::RenameDone(id))
                .size(12.5)
                .padding([3, 6])
                .style(input_style(6.0))
                .into(),
            _ => {
                let label = widget::text(middle(&entry.name, 30))
                    .size(12.5)
                    .font(text::REGULAR)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .align_x(iced::alignment::Horizontal::Center)
                    .width(Length::Fill);
                let label = widget::container(label).width(Length::Fill).height(Length::Fixed(34.0)).clip(true);
                if entry.hidden { label.class(tinted(TEXT2)).into() } else { label.into() }
            }
        };
        let content = widget::column::with_children(vec![
            widget::container(art).center_x(Length::Fill).center_y(Length::Fixed(74.0)).into(),
            name,
        ])
        .spacing(4)
        .padding([6, 6]);
        let cell = widget::container(content)
            .width(Length::Fixed(CELL_W - 6.0))
            .height(Length::Fixed(CELL_H - 6.0))
            .class(self.item_style(win, entry, hovered));
        widget::container(self.interactive(id, win, i, entry, cell))
            .padding(3)
            .width(Length::Fixed(CELL_W))
            .height(Length::Fixed(CELL_H))
            .into()
    }

    // ---- the status line

    fn status<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let tab = win.tab();
        let picked = tab.selection();
        let summary = if tab.loading && tab.shown.is_empty() {
            String::new()
        } else if picked.is_empty() {
            let more = match &tab.search {
                Some(s) if s.running => " · searching…".to_owned(),
                Some(s) if s.found.len() >= fs::MAX_FOUND => format!(" · the first {}", fs::MAX_FOUND),
                _ => String::new(),
            };
            format!("{}{more}", count(tab.shown.len()))
        } else {
            let bytes: u64 = picked.iter().filter(|e| !e.dir).map(|e| e.size).sum();
            match picked.as_slice() {
                [one] if one.dir => format!("“{}” selected", cut(&one.name, 40)),
                [one] => format!("“{}” selected ({})", cut(&one.name, 40), fs::size(one.size)),
                many if bytes == 0 => format!("{} of {} selected", many.len(), tab.shown.len()),
                many => format!("{} of {} selected ({})", many.len(), tab.shown.len(), fs::size(bytes)),
            }
        };
        let mut row: Vec<E<'a>> = vec![
            hspace(16.0),
            widget::container(text::small(summary)).class(tinted(TEXT2)).into(),
            grow(),
        ];
        if let Some(job) = self.jobs.first() {
            let fraction = if job.progress.total > 0 {
                job.progress.bytes as f32 / job.progress.total as f32
            } else {
                0.0
            };
            let more = if self.jobs.len() > 1 { format!(" (+{} more)", self.jobs.len() - 1) } else { String::new() };
            row.push(text::small(format!("{}{more}", cut(&job.op.doing(), 60))).into());
            row.push(hspace(10.0));
            row.push(widget::container(bar(fraction)).width(Length::Fixed(120.0)).into());
            row.push(hspace(6.0));
            row.push(
                widget::button::custom(widget::container(icon("x", 14)).center(Length::Fixed(22.0)).class(tinted(TEXT2)))
                    .padding(0)
                    .class(flat(false, CORNER))
                    .on_press(Message::StopJob(job.id))
                    .into(),
            );
        } else if let Some((notice, _)) = &self.notice {
            row.push(text::small(notice.clone()).into());
            if let Some(undo) = &self.undo {
                row.push(hspace(8.0));
                row.push(
                    widget::button::custom(
                        widget::container(text::small(undo.label().to_owned()))
                            .padding([0, 10])
                            .center_y(Length::Fixed(22.0))
                            .class(tinted(ACCENT)),
                    )
                    .padding(0)
                    .class(flat_colored(false, CORNER, ACCENT, HOVER))
                    .on_press(Message::Do(id, Act::Undo))
                    .into(),
                );
            }
        }
        row.push(grow());
        if let Some((free, _)) = tab.room {
            row.push(widget::container(text::small(format!("{} free", fs::size(free)))).class(tinted(TEXT3)).into());
        }
        row.push(hspace(16.0));
        widget::row::with_children(row)
            .height(Length::Fixed(STATUS_H))
            .align_y(Alignment::Center)
            .into()
    }

    /// An Open or Save dialog's foot: the name, the file types, the answer.
    fn chooser_bar<'a>(&'a self, id: Id, win: &'a Win) -> E<'a> {
        let Some(chooser) = &win.chooser else {
            return vspace(CHOOSER_H);
        };
        let mut row: Vec<E<'a>> = vec![hspace(16.0)];
        let ready = match &chooser.choice.mode {
            portal::Mode::Save { .. } => {
                row.push(widget::container(text::body("Name")).class(tinted(TEXT2)).into());
                row.push(hspace(10.0));
                row.push(
                    widget::text_input("File name", chooser.name.clone())
                        .id(win.name_id.clone())
                        .on_input(move |n| Message::NameInput(id, n))
                        .on_submit(move |_| Message::Accept(id))
                        .size(14)
                        .padding([6, 12])
                        .width(Length::Fill)
                        .style(input_style(CORNER))
                        .into(),
                );
                !chooser.name.trim().is_empty() && win.tab().loc.dir().is_some()
            }
            portal::Mode::Open { directory: true, .. } | portal::Mode::SaveFiles { .. } => win.tab().loc.dir().is_some(),
            portal::Mode::Open { .. } => win.tab().selection().iter().any(|e| !e.dir) || matches!(win.tab().selection().as_slice(), [one] if one.dir),
        };
        let opening = matches!(chooser.choice.mode, portal::Mode::Open { .. });
        if let Some(filter) = chooser.filter.and_then(|i| chooser.choice.filters.get(i)).filter(|_| opening) {
            row.push(hspace(12.0));
            let label = cut(&filter.name, if win.size.width < 800.0 { 12 } else { 30 });
            row.push(
                widget::button::custom(
                    widget::row::with_children(vec![
                        icon("filter", 16).into(),
                        text::body(label).into(),
                        icon("chevron-down", 18).into(),
                    ])
                    .spacing(8)
                    .height(Length::Fill)
                    .align_y(Alignment::Center)
                    .padding([0, 12]),
                )
                .height(Length::Fixed(32.0))
                .padding(0)
                .class(solid(CONTROL, CONTROL_HOVER, TEXT))
                .on_press_maybe((chooser.choice.filters.len() > 1).then_some(Message::Menu(id, MenuKind::Filter)))
                .into(),
            );
        }
        if !matches!(chooser.choice.mode, portal::Mode::Save { .. }) {
            row.push(grow());
        }
        row.push(hspace(12.0));
        let accept = chooser.choice.accept.clone().unwrap_or_else(|| {
            match &chooser.choice.mode {
                portal::Mode::Open { directory: true, .. } => "Select",
                portal::Mode::Open { .. } => "Open",
                _ => "Save",
            }
            .to_owned()
        });
        row.push(secondary("Cancel", Message::Close(id)));
        row.push(hspace(8.0));
        row.push(primary(accept, ready.then_some(Message::Accept(id))));
        row.push(hspace(16.0));
        widget::row::with_children(row)
            .height(Length::Fixed(CHOOSER_H))
            .align_y(Alignment::Center)
            .into()
    }

    // ---- menus

    fn menu<'a>(&'a self, id: Id, win: &'a Win, kind: &MenuKind, at: Point) -> E<'a> {
        enum Item {
            Do(String, &'static str, Message, bool),
            Check(String, bool, Message),
            Sep,
        }
        let act = |label: &str, keys: &'static str, act: Act| Item::Do(label.to_owned(), keys, Message::Do(id, act), true);
        let tab = win.tab();
        let picked = tab.selection();
        let one_dir = matches!(picked.as_slice(), [one] if one.dir);
        let any_dir = picked.iter().any(|e| e.dir);
        let any_file = picked.iter().any(|e| !e.dir);
        let mut items: Vec<Item> = Vec::new();
        match kind {
            MenuKind::Items if tab.in_trash() => {
                items.push(act("Restore", "", Act::Restore));
                items.push(Item::Sep);
                items.push(act("Delete for Good…", "⇧Del", Act::Delete));
            }
            MenuKind::Items => {
                items.push(act("Open", "Enter", Act::Open));
                if any_file && win.chooser.is_none() {
                    items.push(act("Open With…", "", Act::OpenWith));
                }
                if any_dir && win.chooser.is_none() {
                    items.push(act("Open in New Tab", "", Act::OpenInTab));
                    items.push(act("Open in New Window", "", Act::OpenInWindow));
                }
                if tab.search.is_some() && picked.len() == 1 {
                    items.push(act("Open Item Location", "", Act::ShowLocation));
                }
                if win.chooser.is_none() {
                    items.push(Item::Sep);
                    items.push(act("Cut", "Ctrl+X", Act::Cut));
                    items.push(act("Copy", "Ctrl+C", Act::Copy));
                }
                items.push(act("Copy Path", "Ctrl+Shift+C", Act::CopyPath));
                if win.chooser.is_none() {
                    items.push(Item::Sep);
                    if picked.len() == 1 {
                        items.push(act("Rename…", "F2", Act::Rename));
                    }
                    items.push(act("Move to the Trash", "Del", Act::Trash));
                }
                if one_dir {
                    let path = picked[0].path.clone();
                    let marked = self.bookmarks.iter().any(|b| b.path == path);
                    items.push(Item::Sep);
                    if win.chooser.is_none() {
                        items.push(act("Open in Terminal", "", Act::Terminal));
                    }
                    items.push(act(
                        if marked { "Remove Bookmark" } else { "Add Bookmark" },
                        "",
                        Act::Bookmark(path, !marked),
                    ));
                }
            }
            MenuKind::Background => {
                if tab.in_trash() {
                    items.push(Item::Do("Empty the Trash…".into(), "", Message::Do(id, Act::EmptyTrash), self.trash_full));
                } else {
                    items.push(act("New Folder", "Ctrl+Shift+N", Act::NewFolder));
                    if win.chooser.is_none() {
                        items.push(act("Paste", "Ctrl+V", Act::Paste));
                    }
                    items.push(act("Select All", "Ctrl+A", Act::SelectAll));
                    items.push(Item::Sep);
                    if win.chooser.is_none() {
                        items.push(act("Open in Terminal", "", Act::Terminal));
                    }
                    items.push(act("Copy Path", "", Act::CopyPath));
                }
                items.push(Item::Sep);
                items.push(Item::Check("Show Hidden Files".into(), self.prefs.hidden, Message::Do(id, Act::ToggleHidden)));
            }
            MenuKind::Place(path, bookmark) => {
                items.push(act("Open in New Tab", "", Act::PlaceInTab(path.clone())));
                if *bookmark {
                    items.push(act("Remove Bookmark", "", Act::Bookmark(path.clone(), false)));
                }
            }
            MenuKind::Tab(index) => {
                items.push(Item::Do("New Tab".into(), "Ctrl+T", Message::NewTab(id, None), true));
                items.push(act("Close Tab", "Ctrl+W", Act::CloseTab(*index)));
                if win.tabs.len() > 1 {
                    items.push(act("Close Other Tabs", "", Act::CloseOthers(*index)));
                }
            }
            MenuKind::More => {
                items.push(act("New Window", "Ctrl+N", Act::NewWindow));
                if tab.loc.dir().is_some() {
                    items.push(act("New Folder", "Ctrl+Shift+N", Act::NewFolder));
                }
                if let Some(undo) = &self.undo {
                    items.push(act(undo.label(), "Ctrl+Z", Act::Undo));
                }
                items.push(Item::Sep);
                items.push(Item::Check("Show Hidden Files".into(), self.prefs.hidden, Message::Do(id, Act::ToggleHidden)));
                items.push(Item::Sep);
                for (label, sort) in [("Sort by Name", Sort::Name), ("Sort by Size", Sort::Size), ("Sort by Modified", Sort::Modified), ("Sort by Type", Sort::Kind)] {
                    items.push(Item::Check(label.into(), self.prefs.sort == sort, Message::Do(id, Act::Sort(sort))));
                }
                if self.trash_full {
                    items.push(Item::Sep);
                    items.push(act("Empty the Trash…", "", Act::EmptyTrash));
                }
            }
            MenuKind::Filter => {
                if let Some(chooser) = &win.chooser {
                    for (i, filter) in chooser.choice.filters.iter().enumerate() {
                        items.push(Item::Check(filter.name.clone(), chooser.filter == Some(i), Message::PickFilter(id, i)));
                    }
                }
            }
        }
        // No leading, trailing or doubled lines.
        let mut tidy: Vec<Item> = Vec::new();
        for item in items {
            if matches!(item, Item::Sep) && tidy.last().is_none_or(|l| matches!(l, Item::Sep)) {
                continue;
            }
            tidy.push(item);
        }
        while tidy.last().is_some_and(|l| matches!(l, Item::Sep)) {
            tidy.pop();
        }
        let mut height = 2.0 * MENU_PAD;
        let rows: Vec<E<'a>> = tidy
            .into_iter()
            .map(|item| match item {
                Item::Sep => {
                    height += MENU_SEP;
                    widget::container(
                        widget::container(widget::space::horizontal())
                            .width(Length::Fill)
                            .height(Length::Fixed(1.0))
                            .class(fill(alpha(TEXT, 0.1), 0.0)),
                    )
                    .padding([4, 8])
                    .into()
                }
                Item::Do(label, keys, message, enabled) => {
                    height += MENU_ROW;
                    menu_row(None, label, keys, enabled.then_some(message))
                }
                Item::Check(label, on, message) => {
                    height += MENU_ROW;
                    menu_row(Some(on), label, "", Some(message))
                }
            })
            .collect();
        let card = widget::container(widget::column::with_children(rows))
            .padding(MENU_PAD)
            .width(Length::Fixed(MENU_W))
            .class(theme::Container::custom(|_| widget::container::Style {
                background: Some(Background::Color(MENU)),
                text_color: Some(TEXT),
                icon_color: Some(TEXT2),
                border: Border {
                    radius: RADIUS.into(),
                    width: 1.0,
                    color: alpha(TEXT, 0.12),
                },
                shadow: Shadow {
                    color: alpha(Color::BLACK, 0.35),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: 18.0,
                },
                ..Default::default()
            }));
        // Where the pointer was, kept inside the window.
        let x = at.x.min(win.size.width - MENU_W - 6.0).max(6.0);
        let y = if at.y + height > win.size.height - 6.0 {
            (at.y - height).max(6.0)
        } else {
            at.y
        };
        let placed = widget::container(card).padding(Padding {
            top: y,
            left: x,
            right: 0.0,
            bottom: 0.0,
        });
        // A sheet that closes it, and keeps the pointer from what's under.
        widget::mouse_area(widget::container(placed).width(Length::Fill).height(Length::Fill))
            .on_press(Message::CloseMenu(id))
            .on_right_press(Message::CloseMenu(id))
            .interaction(iced::mouse::Interaction::Idle)
            .into()
    }

    // ---- questions

    fn dialog<'a>(&'a self, id: Id, _win: &'a Win, dialog: &'a Dialog) -> E<'a> {
        let names = |paths: &[PathBuf]| match paths {
            [one] => format!("“{}”", cut(&ops::name(one), 40)),
            many => count(many.len()),
        };
        let (title, body, buttons): (String, E<'a>, Vec<E<'a>>) = match dialog {
            Dialog::Delete(paths) => (
                "Delete for good?".into(),
                text::body(format!("{} will be deleted, and can't be put back.", names(paths))).into(),
                vec![secondary("Cancel", Message::DialogClose(id)), danger("Delete", Message::DialogConfirm(id))],
            ),
            Dialog::EmptyTrash => (
                "Empty the Trash?".into(),
                text::body("Everything in the Trash will be deleted, and can't be put back.").into(),
                vec![secondary("Cancel", Message::DialogClose(id)), danger("Empty the Trash", Message::DialogConfirm(id))],
            ),
            Dialog::Overwrite(paths) => (
                format!("Replace {}?", names(paths)),
                text::body("It's there already. Saving puts this in its place.").into(),
                vec![secondary("Cancel", Message::DialogClose(id)), danger("Replace", Message::DialogConfirm(id))],
            ),
            Dialog::Errors(errors) => {
                let mut lines: Vec<E<'a>> = errors.iter().take(8).map(|e| text::small(cut(e, 90)).into()).collect();
                if errors.len() > 8 {
                    lines.push(text::small(format!("and {} more", errors.len() - 8)).into());
                }
                (
                    "Some of it couldn't be done".into(),
                    widget::column::with_children(lines).spacing(4).into(),
                    vec![primary("OK", Some(Message::DialogClose(id)))],
                )
            }
            Dialog::OpenWith { files, apps, all } => {
                let rows: Vec<E<'a>> = apps
                    .iter()
                    .enumerate()
                    .map(|(i, app)| {
                        let icon: E<'a> = if app.icon.starts_with('/') {
                            widget::icon(widget::icon::from_path(app.icon.clone().into())).size(24).into()
                        } else {
                            widget::icon(widget::icon::from_name(app.icon.clone()).size(48).handle()).size(24).into()
                        };
                        let default = i == 0 && !*all;
                        let mut parts: Vec<E<'a>> = vec![icon, text::body(app.name.clone()).into()];
                        if default {
                            parts.push(grow());
                            parts.push(widget::container(text::small("Default")).class(tinted(TEXT3)).into());
                        }
                        widget::button::custom(
                            widget::row::with_children(parts)
                                .spacing(12)
                                .height(Length::Fill)
                                .align_y(Alignment::Center)
                                .padding([0, 10]),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(40.0))
                        .padding(0)
                        .class(flat(false, CORNER))
                        .on_press(Message::OpenWithApp(id, i))
                        .into()
                    })
                    .collect();
                let list = widget::container(widget::scrollable(widget::column::with_children(rows).spacing(2)))
                    .max_height(320.0);
                let mut buttons = Vec::new();
                if !*all {
                    buttons.push(button_label("Show Every App", flat(false, CORNER), ACCENT, Some(Message::OpenWithAll(id))));
                }
                buttons.push(secondary("Cancel", Message::DialogClose(id)));
                (format!("Open {} with", names(files)), list.into(), buttons)
            }
        };
        let mut footer: Vec<E<'a>> = vec![grow()];
        for button in buttons {
            footer.push(button);
            footer.push(hspace(8.0));
        }
        footer.pop();
        let card = widget::container(
            widget::column::with_children(vec![
                text::heading(title).into(),
                body,
                widget::row::with_children(footer).align_y(Alignment::Center).into(),
            ])
            .spacing(16),
        )
        .padding(22)
        .width(Length::Fixed(440.0))
        .class(theme::Container::custom(|_| widget::container::Style {
            background: Some(Background::Color(MENU)),
            text_color: Some(TEXT),
            icon_color: Some(TEXT),
            border: Border {
                radius: RADIUS.into(),
                width: 1.0,
                color: alpha(TEXT, 0.12),
            },
            shadow: Shadow {
                color: alpha(Color::BLACK, 0.4),
                offset: Vector::new(0.0, 10.0),
                blur_radius: 30.0,
            },
            ..Default::default()
        }));
        let sheet = widget::container(card)
            .center(Length::Fill)
            .class(fill(alpha(Color::BLACK, 0.35), if _win.square { 0.0 } else { RADIUS }));
        widget::mouse_area(sheet)
            .on_press(Message::Nothing)
            .interaction(iced::mouse::Interaction::Idle)
            .into()
    }
}

/// Which of the list's columns fit, the name keeping room to be read.
struct Shown {
    size: bool,
    date: bool,
    kind: bool,
    /// Where a find or a trashed item is.
    place: bool,
}

impl Shown {
    fn of(win: &Win) -> Self {
        let width = win.list_width();
        Shown {
            size: width >= 360.0,
            date: width >= 540.0,
            kind: width >= 720.0,
            place: width >= 660.0,
        }
    }
}

/// A type's name; for one the database doesn't know, its extension's
/// ("LOCK file"), as Windows says it.
fn kind_name(entry: &Entry) -> String {
    if entry.mime != mime::UNKNOWN {
        return mime::describe(entry.mime).to_owned();
    }
    match entry.name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 => {
            format!("{} file", ext.to_uppercase())
        }
        _ => "File".to_owned(),
    }
}

fn display(path: &Path) -> String {
    let home = fs::home();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A menu's row: a tick for what's on, the label, the keys that do it.
fn menu_row<'a>(check: Option<bool>, label: String, keys: &'static str, on_press: Option<Message>) -> E<'a> {
    let mut parts: Vec<E<'a>> = Vec::new();
    if let Some(on) = check {
        parts.push(
            widget::container(if on { E::from(icon("check", 14)) } else { hspace(14.0) })
                .class(tinted(ACCENT))
                .into(),
        );
    }
    let fg = if on_press.is_some() { TEXT } else { TEXT3 };
    parts.push(widget::container(text::body(label)).width(Length::Fill).class(tinted(fg)).into());
    if !keys.is_empty() {
        parts.push(widget::container(text::small(keys)).class(tinted(TEXT3)).into());
    }
    widget::button::custom(
        widget::row::with_children(parts)
            .spacing(10)
            .align_y(Alignment::Center)
            .height(Length::Fill)
            .padding([0, 10]),
    )
    .width(Length::Fill)
    .height(Length::Fixed(MENU_ROW))
    .padding(0)
    .class(flat_colored(false, CORNER, TEXT, HOVER))
    .on_press_maybe(on_press)
    .into()
}
