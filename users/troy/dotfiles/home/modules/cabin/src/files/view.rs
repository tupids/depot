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
    Act, CELL_H, CELL_W, Dialog, Edge, Entry, FileList, Files, HEADER_H, Loc, MenuKind, Message, OpenEdit, OpenForm, PAD, archive, mount,
    ROW_H, STATUS_H, Sort, Spot, TITLE_H, TOOL_H, Win, count, fs, mime, ops, portal,
};
use crate::backend::apps::App;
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
/// A submenu: room for a format and what it's good for.
const SUB_W: f32 = 260.0;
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
/// A name already taken: the note, the field's edge, and Replace.
const WARN: Color = Color::from_rgb8(0xf3, 0xbb, 0x73);
const WARN_HOVER: Color = Color::from_rgb8(0xf7, 0xc9, 0x8a);
const ON_WARN: Color = Color::from_rgb8(0x2f, 0x1d, 0x06);
/// The list's margin either side: the path bar starts where its rows do.
const LIST_PAD: f32 = 8.0;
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
/// What a drag is over: lit, brightening toward the accent as the wait to
/// open it runs out.
fn glow(win: &Win, spot: Spot) -> Color {
    ui::spring::charge(SELECTED, alpha(ACCENT, 0.6), win.spring.progress(&spot))
}

/// A flat button lit in `color` whatever the pointer does.
fn lit(color: Color, radius: f32) -> theme::Button {
    let style = move || widget::button::Style {
        background: Some(Background::Color(color)),
        border_radius: radius.into(),
        icon_color: Some(TEXT),
        text_color: Some(TEXT),
        ..widget::button::Style::new()
    };
    theme::Button::Custom {
        active: Box::new(move |_, _| style()),
        disabled: Box::new(move |_| style()),
        hovered: Box::new(move |_, _| style()),
        pressed: Box::new(move |_, _| style()),
    }
}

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

fn warn<'a>(label: impl Into<String>, on_press: Message) -> E<'a> {
    button_label(label, solid(WARN, WARN_HOVER, ON_WARN), ON_WARN, Some(on_press))
}

/// A strip that's pressed and dragged to resize what it's the edge of: a
/// faint line `line` tall in its middle (none for the full height), and the
/// pointer's resize shape over it.
fn resize_handle<'a>(on_press: Message, line: f32) -> E<'a> {
    let mark = widget::container(widget::space::vertical())
        .width(Length::Fixed(1.0))
        .height(if line > 0.0 { Length::Fixed(line) } else { Length::Fill })
        .class(fill(if line > 0.0 { LINE } else { Color::TRANSPARENT }, 0.0));
    widget::mouse_area(widget::container(mark).center_x(Length::Fixed(6.0)).center_y(Length::Fill))
        .on_press(on_press)
        .interaction(iced::mouse::Interaction::ResizingHorizontally)
        .into()
}

/// A dropdown in a dialog, boxed like the text fields beside it.
fn field<'a>(child: impl Into<E<'a>>) -> E<'a> {
    widget::container(child)
        .padding([0, 4])
        .class(theme::Container::custom(|_| widget::container::Style {
            background: Some(Background::Color(FIELD)),
            border: Border {
                radius: CORNER.into(),
                width: 1.0,
                color: FIELD_EDGE,
            },
            ..Default::default()
        }))
        .into()
}

/// A dialog's field label.
/// An app's icon: a path, or a name in the icon theme.
fn app_icon<'a>(app: &App, size: u16) -> E<'a> {
    if app.icon.starts_with('/') {
        widget::icon(widget::icon::from_path(app.icon.clone().into())).size(size).into()
    } else {
        widget::icon(widget::icon::from_name(app.icon.clone()).size(48).handle()).size(size).into()
    }
}

/// The Open With picker, as the dialog and Properties both show it: a
/// search, the apps for the type (the default at the top) and every other,
/// the command the one picked runs (to edit, or type), and a terminal.
fn picker<'a>(
    form: &'a OpenForm,
    field: widget::Id,
    edit: impl Fn(OpenEdit) -> Message + Copy + 'static,
    now: impl Fn(String) -> Message + Copy + 'static,
    submit: Message,
    list_height: Length,
) -> Vec<E<'a>> {
    let query = form.query.trim().to_lowercase();
    let found = |a: &&App| query.is_empty() || a.name.to_lowercase().contains(&query);
    let row = |app: &App, default: bool| -> E<'a> {
        let mut parts: Vec<E<'a>> = vec![app_icon(app, 24), text::body(app.name.clone()).into()];
        if default {
            parts.push(grow());
            parts.push(widget::container(text::small("Default")).class(tinted(TEXT3)).into());
        }
        let picked = form.picked.as_ref() == Some(&app.id);
        let button = widget::button::custom(
            widget::row::with_children(parts)
                .spacing(12)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .padding([0, 10]),
        )
        .width(Length::Fill)
        .height(Length::Fixed(38.0))
        .padding(0)
        .class(if picked { lit(SELECTED, CORNER) } else { flat(false, CORNER) })
        .on_press(edit(OpenEdit::Pick(app.id.clone())));
        widget::mouse_area(button).on_double_click(now(app.id.clone())).into()
    };
    let mut rows: Vec<E<'a>> = Vec::new();
    let suggested: Vec<&App> = form.suggested.iter().filter(found).collect();
    if !suggested.is_empty() {
        rows.push(widget::container(caption("Suggested")).padding([4, 10]).into());
        for (i, app) in suggested.into_iter().enumerate() {
            rows.push(row(app, i == 0 && query.is_empty()));
        }
    }
    let others: Vec<&App> = form.others.iter().filter(found).collect();
    if !others.is_empty() {
        rows.push(widget::container(caption("Other apps")).padding([10, 10, 4, 10]).into());
        rows.extend(others.into_iter().map(|app| row(app, false)));
    }
    if rows.is_empty() {
        rows.push(
            widget::container(text::small("No app is called that; a command below opens it all the same."))
                .padding([10, 10])
                .class(tinted(TEXT2))
                .into(),
        );
    }
    let again = submit.clone();
    let search = widget::text_input("Search apps", form.query.as_str())
        .id(field)
        .on_input(move |q| edit(OpenEdit::Query(q)))
        .on_submit(move |_| again.clone())
        .size(14)
        .padding([6, 10])
        .style(input_style(CORNER));
    let list = widget::container(widget::scrollable(widget::column::with_children(rows).spacing(2))).height(list_height);
    let command = widget::text_input("A command, %f for the file", form.command.as_str())
        .on_input(move |c| edit(OpenEdit::Command(c)))
        .on_submit(move |_| submit.clone())
        .font(cosmic::font::mono())
        .size(13)
        .padding([6, 10])
        .style(input_style(CORNER));
    vec![
        search.into(),
        list.into(),
        caption("Command"),
        command.into(),
        widget::container(text::small("%f is the file, %F all of them, each a word of its own; with neither, they go at the end."))
            .class(tinted(TEXT3))
            .into(),
        widget::checkbox(form.terminal)
            .label("Run in a terminal")
            .on_toggle(move |on| edit(OpenEdit::Terminal(on)))
            .into(),
    ]
}

fn caption<'a>(label: impl Into<String>) -> E<'a> {
    widget::container(text::small(label.into())).class(tinted(TEXT2)).into()
}

/// A path as people say it: from ~ when it's in the home folder.
fn spoken(path: &Path) -> String {
    match path.strip_prefix(fs::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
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
    edged_input(radius, None)
}

/// A field, its edge in `warn` whatever its state when there is one.
fn edged_input(radius: f32, warn: Option<Color>) -> theme::TextInput {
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
        active: Box::new(move |_| appearance(warn.unwrap_or(FIELD_EDGE))),
        error: Box::new(move |_| appearance(warn.unwrap_or(FIELD_EDGE))),
        hovered: Box::new(move |_| appearance(warn.unwrap_or(alpha(TEXT, 0.16)))),
        focused: Box::new(move |_| appearance(warn.unwrap_or(ACCENT))),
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
fn glyph<'a, M: 'a>(entry: &Entry, size: u16) -> Element<'a, M> {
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

/// A time to go, as said roughly: "12 s", "3 min", "1 h 20 min".
fn roughly(secs: f64) -> String {
    let secs = secs.max(1.0).round() as u64;
    match secs {
        0..90 => format!("{secs} s"),
        90..5400 => format!("{} min", (secs + 30) / 60),
        _ => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
    }
}

/// Its listing has run long enough, with nothing shown yet, to say so.
fn still_loading(tab: &super::Tab) -> bool {
    tab.loading && tab.shown.is_empty() && tab.loading_since.elapsed() >= super::LOADING_SHOWN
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

    // ---- a Properties window

    pub(super) fn props_window<'a>(&'a self, id: Id, p: &'a super::props::Props) -> E<'a> {
        use super::props::{ACCESS, CLASSES, Checksum, PropsMsg, access_of};
        let send = move |m: PropsMsg| Message::Props(id, m);
        let line_across = || -> E<'a> { line(Length::Fill, Length::Fixed(1.0)) };
        let section = |title: &str, rows: Vec<E<'a>>| -> E<'a> {
            let mut all = vec![widget::container(text::small(title.to_owned())).class(tinted(TEXT2)).into()];
            all.extend(rows);
            widget::column::with_children(all).spacing(8).padding([14, 18]).into()
        };
        let fact = |label: &str, value: String| -> E<'a> {
            widget::row::with_children(vec![
                widget::container(text::small(label.to_owned())).width(Length::Fixed(110.0)).class(tinted(TEXT2)).into(),
                widget::container(ui::marquee::ticker(value, text::body, false)).width(Length::Fill).clip(true).into(),
            ])
            .align_y(Alignment::Center)
            .into()
        };
        let mut body: Vec<E<'a>> = Vec::new();
        // At the top: what it looks like, its name to change, what it is.
        let (art, about): (E<'a>, String) = if p.drive {
            let what = match &p.info {
                Some(Ok(info)) => info.what.to_owned(),
                Some(Err(err)) => err.clone(),
                None => "Looking…".to_owned(),
            };
            (widget::container(icon("device-usb", 32)).class(tinted(TEXT2)).into(), what)
        } else {
            let facts = p.facts.as_ref();
            let entry = Entry {
                name: ops::name(&p.path),
                path: p.path.clone(),
                dir: facts.is_some_and(|f| f.dir),
                link: false,
                hidden: false,
                size: 0,
                modified: None,
                mime: facts.map_or(mime::UNKNOWN, |f| f.mime),
                dev: 0,
                trashed: None,
            };
            let about = if entry.dir { "Folder".to_owned() } else { mime::describe(entry.mime).to_owned() };
            (glyph(&entry, 32), about)
        };
        // Its name changed only where it can be: a folder that's writable, a drive that isn't read-only.
        let editable = if p.drive {
            matches!(&p.info, Some(Ok(info)) if !info.read_only)
        } else {
            p.facts.as_ref().is_some_and(|f| f.renamable)
        };
        let name: E<'a> = if editable {
            widget::text_input(if p.drive { "No label" } else { "Name" }, p.name.as_str())
                .on_input(move |n| send(PropsMsg::Name(n)))
                .on_submit(move |_| send(PropsMsg::Rename))
                .size(14)
                .padding([6, 10])
                .style(input_style(CORNER))
                .into()
        } else {
            widget::container(text::heading(if p.name.is_empty() { "No label".to_owned() } else { p.name.clone() }))
                .padding([6, 2])
                .into()
        };
        body.push(
            widget::row::with_children(vec![
                widget::container(art).center_x(Length::Fixed(44.0)).into(),
                widget::column::with_children(vec![
                    name,
                    widget::container(text::small(about)).padding([0, 2]).class(tinted(TEXT2)).into(),
                ])
                .spacing(6)
                .into(),
            ])
            .spacing(10)
            .padding([16, 18])
            .into(),
        );
        if p.drive {
            if let Some((free, total)) = p.room {
                let used = total.saturating_sub(free);
                body.push(line_across());
                body.push(section(
                    "Space",
                    vec![
                        bar(if total > 0 { used as f32 / total as f32 } else { 0.0 }),
                        widget::row::with_children(vec![
                            text::small(format!("{} used", fs::size(used))).into(),
                            grow(),
                            widget::container(text::small(format!("{} free of {}", fs::size(free), fs::size(total))))
                                .class(tinted(TEXT2))
                                .into(),
                        ])
                        .into(),
                    ],
                ));
            }
            if let Some(Ok(info)) = &p.info {
                body.push(line_across());
                body.push(section(
                    "Details",
                    vec![
                        fact("Format", info.fs.clone()),
                        fact("Device", info.device.clone()),
                        fact("Mounted at", spoken(&info.mount)),
                        fact("Access", if info.read_only { "Read only" } else { "Read and write" }.to_owned()),
                    ],
                ));
                body.push(line_across());
                match &p.format {
                    // Format asked: what it does said plainly, then what to make.
                    Some(form) => {
                        let labels: Vec<String> = form.kinds.iter().map(|(_, name)| (*name).to_owned()).collect();
                        let ready = !form.kinds.is_empty() && !form.working;
                        let go: E<'a> = if form.working {
                            text::small("Formatting…").into()
                        } else {
                            button_label("Erase and Format", solid(DANGER, DANGER_HOVER, ON_DANGER), ON_DANGER, ready.then_some(send(PropsMsg::FormatGo)))
                        };
                        body.push(section(
                            "Format",
                            vec![
                                widget::container(text::body(format!(
                                    "Everything on “{}” will be erased, and can't be got back.",
                                    if info.label.is_empty() { spoken(&info.mount) } else { info.label.clone() }
                                )))
                                .class(tinted(DANGER))
                                .into(),
                                caption("Filesystem"),
                                if labels.is_empty() {
                                    text::small("Looking for what can be made…").into()
                                } else {
                                    field(widget::dropdown(labels, Some(form.kind), move |i| send(PropsMsg::FormatKind(i))).width(Length::Fill))
                                },
                                caption("Name"),
                                widget::text_input("No label", form.label.as_str())
                                    .on_input(move |l| send(PropsMsg::FormatLabel(l)))
                                    .size(14)
                                    .padding([6, 10])
                                    .style(input_style(CORNER))
                                    .into(),
                                widget::row::with_children(vec![grow(), secondary("Cancel", send(PropsMsg::FormatCancel)), hspace(8.0), go])
                                    .align_y(Alignment::Center)
                                    .into(),
                            ],
                        ));
                    }
                    None => {
                        let mut buttons: Vec<E<'a>> = vec![grow()];
                        if info.formattable {
                            buttons.push(button_label("Format…", solid(CONTROL, CONTROL_HOVER, DANGER), DANGER, Some(send(PropsMsg::Format))));
                            buttons.push(hspace(8.0));
                        }
                        if info.removable {
                            buttons.push(secondary("Eject", send(PropsMsg::Eject)));
                        }
                        body.push(widget::row::with_children(buttons).align_y(Alignment::Center).padding([14, 18]).into());
                    }
                }
            }
        } else if let Some(f) = &p.facts {
            // General.
            let mut general = Vec::new();
            let size = match (&p.tally, f.dir) {
                (Some(t), true) if t.done => fs::size(t.bytes),
                (Some(t), true) => format!("{} so far, still counting…", fs::size(t.bytes)),
                (None, true) => "Counting…".to_owned(),
                _ => fs::size(f.size),
            };
            general.push(fact("Size", size));
            match &p.tally {
                Some(t) if t.inside_archive => {
                    general.push(fact("Contents", format!("{} items, {} extracted", grouped(t.files), fs::size(t.bytes))))
                }
                Some(t) if f.dir => general.push(fact(
                    "Contents",
                    format!("{} files in {} folders", grouped(t.files), grouped(t.folders)),
                )),
                _ => {}
            }
            general.push(fact("Location", p.path.parent().map(spoken).unwrap_or_default()));
            if let Some(modified) = f.modified {
                general.push(fact("Modified", fs::when(modified)));
            }
            if let Some(created) = f.created {
                general.push(fact("Created", fs::when(created)));
            }
            body.push(line_across());
            body.push(section("General", general));
            // Open with, as the menu's: the apps for its kind, the default
            // marked, one pressed made the default; Other… any app or a
            // command, picked in place.
            if !f.dir {
                let mut rows: Vec<E<'a>> = p
                    .apps
                    .iter()
                    .take(6)
                    .enumerate()
                    .map(|(i, app)| {
                        let default = p.default == Some(i);
                        let mut parts: Vec<E<'a>> = vec![app_icon(app, 20), text::body(app.name.clone()).into()];
                        if default {
                            parts.push(grow());
                            parts.push(widget::container(text::small("Default")).class(tinted(TEXT3)).into());
                        }
                        widget::button::custom(
                            widget::row::with_children(parts).spacing(10).height(Length::Fill).align_y(Alignment::Center).padding([0, 8]),
                        )
                        .width(Length::Fill)
                        .height(Length::Fixed(34.0))
                        .padding(0)
                        .class(if default { lit(SELECTED, CORNER) } else { flat(false, CORNER) })
                        .on_press(send(PropsMsg::OpenWith(i)))
                        .into()
                    })
                    .collect();
                // Other…: the whole choice, taking the window (below).
                rows.push(
                    widget::button::custom(widget::container(text::body("Other…")).padding([0, 8]).center_y(Length::Fixed(34.0)))
                        .width(Length::Fill)
                        .padding(0)
                        .class(flat(false, CORNER))
                        .on_press(send(PropsMsg::ChooseOther))
                        .into(),
                );
                body.push(line_across());
                body.push(section("Open with", rows));
            }
            // Permissions: each class, changed at once (the folder's alone).
            let mut rows: Vec<E<'a>> = Vec::new();
            for (class, label) in CLASSES.iter().enumerate() {
                let who = match class {
                    0 if f.mine => "You".to_owned(),
                    0 => f.owner.clone(),
                    1 => f.group.clone(),
                    _ => String::new(),
                };
                let access = access_of(f.mode, class, f.dir);
                // Changeable by its owner, on a filesystem that can be written.
                let control: E<'a> = if f.mine && f.writable {
                    field(
                        widget::dropdown(ACCESS.map(str::to_owned).to_vec(), Some(access), move |i| send(PropsMsg::Access(class, i)))
                            .width(Length::Fixed(150.0)),
                    )
                } else {
                    widget::container(text::body(ACCESS[access])).class(tinted(TEXT2)).into()
                };
                rows.push(
                    widget::row::with_children(vec![
                        widget::container(text::small((*label).to_owned())).width(Length::Fixed(110.0)).class(tinted(TEXT2)).into(),
                        widget::container(text::body(who)).width(Length::Fill).into(),
                        control,
                    ])
                    .align_y(Alignment::Center)
                    .into(),
                );
            }
            if f.dir {
                // Inside it only on asking, and asked again with how many: hard to undo.
                rows.push(match &p.apply_inside {
                    None => widget::row::with_children(vec![
                        grow(),
                        button_label(
                            "Apply to everything inside…",
                            solid(CONTROL, CONTROL_HOVER, TEXT),
                            TEXT,
                            (f.mine && f.writable).then_some(send(PropsMsg::ApplyInside)),
                        ),
                    ])
                    .into(),
                    Some(None) => widget::container(text::small("Counting what's inside…")).class(tinted(TEXT2)).into(),
                    Some(Some(n)) => widget::column::with_children(vec![
                        text::body(format!("Give these permissions to all {} inside? It can't be undone in one go.", count(*n as usize))).into(),
                        widget::row::with_children(vec![
                            grow(),
                            secondary("Cancel", send(PropsMsg::ApplyInsideCancel)),
                            hspace(8.0),
                            warn("Apply", send(PropsMsg::ApplyInsideGo)),
                        ])
                        .into(),
                    ])
                    .spacing(8)
                    .into(),
                });
            } else {
                rows.push(
                    widget::checkbox(f.mode & 0o111 != 0)
                        .label("Allow running as a program")
                        .on_toggle_maybe((f.mine && f.writable).then_some(move |on| send(PropsMsg::Runnable(on))))
                        .into(),
                );
            }
            body.push(line_across());
            body.push(section("Permissions", rows));
            // Checksum: worked out only when asked (it reads all of it).
            if !f.dir {
                let row: E<'a> = match &p.checksum {
                    Checksum::NotYet => widget::row::with_children(vec![
                        widget::container(text::small("SHA-256, not computed yet")).class(tinted(TEXT2)).width(Length::Fill).into(),
                        secondary("Compute", send(PropsMsg::Compute)),
                    ])
                    .align_y(Alignment::Center)
                    .into(),
                    Checksum::Computing => widget::container(text::small("SHA-256, computing…")).class(tinted(TEXT2)).into(),
                    Checksum::Done(hex) => widget::row::with_children(vec![
                        widget::text_input("", hex.as_str()).size(12).padding([6, 8]).style(input_style(CORNER)).into(),
                        hspace(8.0),
                        secondary("Copy", send(PropsMsg::CopySum)),
                    ])
                    .align_y(Alignment::Center)
                    .into(),
                    Checksum::Failed(err) => widget::container(text::small(format!("Couldn't compute it: {err}"))).class(tinted(DANGER)).into(),
                };
                body.push(line_across());
                body.push(section("Checksum", vec![row]));
            }
        }
        if let Some(note) = &p.note {
            body.push(widget::container(text::small(note.clone())).padding([4, 18, 14, 18]).class(tinted(TEXT2)).into());
        }
        // Open with's Other… pressed: the window is its picker till it's
        // answered, the list as tall as there's room for.
        let (title, content): (&str, E<'a>) = match &p.choosing {
            Some(form) => {
                let kind = form.mime.map_or_else(|| "file of this kind".to_owned(), mime::spoken);
                let mut page = vec![
                    widget::container(text::small(format!("What opens every {kind}, from every app")))
                        .class(tinted(TEXT2))
                        .into(),
                ];
                page.extend(picker(
                    form,
                    p.choose_id.clone(),
                    move |e| send(PropsMsg::Chooser(e)),
                    move |app| send(PropsMsg::ChooseNow(app)),
                    send(PropsMsg::ChooseDone(true)),
                    Length::Fill,
                ));
                page.push(
                    widget::row::with_children(vec![
                        grow(),
                        secondary("Cancel", send(PropsMsg::ChooseDone(false))),
                        primary(format!("Use for every {kind}"), form.ready().then_some(send(PropsMsg::ChooseDone(true)))),
                    ])
                    .spacing(8)
                    .padding([6, 0, 0, 0])
                    .align_y(Alignment::Center)
                    .into(),
                );
                ("Open With", widget::column::with_children(page).spacing(8).padding([14, 18]).height(Length::Fill).into())
            }
            None => ("Properties", widget::scrollable(widget::column::with_children(body)).height(Length::Fill).into()),
        };
        // Its own bar: the title to drag it by, and ×.
        let bar_row = widget::row::with_children(vec![
            widget::mouse_area(
                widget::container(text::heading(title))
                    .padding([0, 18])
                    .width(Length::Fill)
                    .center_y(Length::Fixed(44.0)),
            )
            .on_drag(Message::Drag(id))
            .into(),
            widget::container(tool("x", Some(Message::Close(id)), false)).padding([0, 8]).center_y(Length::Fixed(44.0)).into(),
        ]);
        let column = widget::column::with_children(vec![
            widget::container(bar_row).class(fill(alpha(Color::BLACK, 0.12), 0.0)).into(),
            line_across(),
            content,
        ]);
        widget::container(ui::behind::Behind::new(ui::grain::view(RADIUS), column))
            .width(Length::Fill)
            .height(Length::Fill)
            .class(theme::Container::custom(move |_| widget::container::Style {
                background: Some(Background::Color(GROUND)),
                text_color: Some(TEXT),
                icon_color: Some(TEXT),
                border: Border {
                    radius: RADIUS.into(),
                    width: 1.0,
                    color: palette::PANE_BORDER,
                },
                ..Default::default()
            }))
            .into()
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
        // A drag held over it: lit, as a folder it'd go into is.
        let dragged_over = self.windows.get(&id).filter(|w| w.drag_tab == Some(index)).map(|w| glow(w, Spot::Tab(index)));
        let style = move |hovered: bool| widget::button::Style {
            background: Some(Background::Color(if let Some(glow) = dragged_over {
                glow
            } else if active {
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
        let area = widget::mouse_area(button)
            .on_middle_press(Message::Do(id, Act::CloseTab(index)))
            .on_right_press(Message::Menu(id, MenuKind::Tab(index)));
        // Things dragged here go into the tab's folder; held here a moment, the
        // tab opens. A tab on what can't take them (an archive, a read-only
        // folder) is no drop zone (as `drop_target`).
        let into = match &tab.loc {
            Loc::Dir(dir) if fs::writable(dir) => dir.clone(),
            Loc::Trash => ops::home_trash(),
            _ => return area.into(),
        };
        let trash = tab.loc == Loc::Trash;
        widget::dnd_destination::dnd_destination_for_data::<FileList, Message>(area, move |data, action| {
            Message::Dropped(id, into.clone(), data, if trash { DndAction::Move } else { action })
        })
        .on_enter(move |_, _, _| Message::DragOverTab(id, Some(index)))
        .on_leave(move || Message::DragOverTab(id, None))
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
            Loc::Trash | Loc::Archive(..) => true,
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
            // As F5 and Ctrl+R: what's here read again.
            tool("refresh", Some(Message::Do(id, Act::Reload)), false),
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
        let folders = |dir: &Path, crumbs: &mut Vec<(String, Option<Loc>)>| {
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
        };
        match &tab.loc {
            Loc::Trash => crumbs.push(("Trash".into(), Some(Loc::Trash))),
            Loc::Dir(dir) => folders(dir, &mut crumbs),
            // The archive's folder, the archive, then the folders inside.
            Loc::Archive(archive, inner) => {
                folders(archive.parent().unwrap_or(Path::new("/")), &mut crumbs);
                crumbs.push((Loc::Archive(archive.clone(), PathBuf::new()).title(), Some(Loc::Archive(archive.clone(), PathBuf::new()))));
                let mut at = PathBuf::new();
                for part in inner.components() {
                    at.push(part);
                    crumbs.push((part.as_os_str().to_string_lossy().into_owned(), Some(Loc::Archive(archive.clone(), at.clone()))));
                }
            }
        }
        // As many as fit, from the end (beside the copy button).
        let room = (win.size.width - 560.0).max(160.0);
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
            let dropping = matches!(&loc, Some(Loc::Dir(dir)) if win.drop_on.as_ref() == Some(dir));
            let mut button = widget::button::custom(widget::container(content).padding([0, 8]).center_y(Length::Fixed(26.0)))
                .padding(0)
                .class(match &loc {
                    Some(Loc::Dir(dir)) if dropping => lit(glow(win, Spot::Dir(dir.clone())), CORNER),
                    _ => flat(false, CORNER),
                })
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
        // At the far end: the path copied (not the Trash's, which isn't one).
        let mut parts: Vec<E<'a>> = vec![widget::container(crumbs).width(Length::Fill).clip(true).into()];
        if tab.loc != Loc::Trash {
            parts.push(
                widget::button::custom(widget::container(icon("copy", 15)).center(Length::Fixed(26.0)).class(tinted(TEXT2)))
                    .padding(0)
                    .class(flat(false, CORNER))
                    .on_press(Message::Do(id, Act::CopyLocation))
                    .into(),
            );
        }
        let field = widget::container(widget::row::with_children(parts).align_y(Alignment::Center))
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
        // A folder that can't take them isn't a drop zone at all: the drag
        // shows it refused, and nothing is reported as dropped (a zone that
        // took the drop and ignored it would let a mover delete its files).
        if !fs::writable(&dir) {
            return child.into();
        }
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
        let place = |name: String, glyph: &'static str, loc: Loc, note: Option<String>, bookmark: bool, eject: Option<Message>| -> E<'a> {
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
                widget::container(ui::marquee::ticker(name, text::row, false))
                    .width(Length::Fill)
                    .clip(true)
                    .into(),
            ];
            // A mounted image: ejected here, as a disc would be.
            if let Some(eject) = eject {
                parts.push(
                    widget::button::custom(widget::container(icon("player-eject", 16)).center(Length::Fixed(26.0)).class(tinted(TEXT2)))
                        .padding(0)
                        .class(flat(false, CORNER))
                        .on_press(eject)
                        .into(),
                );
                parts.push(hspace(4.0));
            } else if let Some(note) = note {
                parts.push(widget::container(text::small(note)).padding([0, 10, 0, 6]).class(tinted(TEXT3)).into());
            }
            let content = widget::row::with_children(parts)
                .height(Length::Fill)
                .align_y(Alignment::Center);
            let button = widget::button::custom(content)
                .width(Length::Fill)
                .height(Length::Fixed(ROW_H - 2.0))
                .padding(0)
                .class(match &loc {
                    Loc::Dir(dir) if dropping => lit(glow(win, Spot::Dir(dir.clone())), CORNER),
                    _ => flat(on, CORNER),
                })
                .on_press(Message::Go(id, loc.clone()));
            let area: E<'a> = match &loc {
                Loc::Dir(dir) => widget::mouse_area(button)
                    .on_right_press(Message::Menu(id, MenuKind::Place(dir.clone(), bookmark)))
                    .on_middle_press(Message::Do(id, Act::PlaceInTab(dir.clone())))
                    .into(),
                Loc::Trash => widget::mouse_area(button).on_right_press(Message::Menu(id, MenuKind::Trash)).into(),
                Loc::Archive(..) => button.into(),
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
            rows.push(place(p.name.clone(), p.icon, Loc::Dir(p.path.clone()), None, false, None));
        }
        if !chooser {
            rows.push(place("Trash".into(), "trash", Loc::Trash, None, false, None));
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
                rows.push(place(b.name.clone(), b.icon, Loc::Dir(b.path.clone()), None, true, None));
            }
        }
        rows.push(heading("Drives"));
        for (d, room) in &self.drives {
            let free = room.map(|(free, _)| format!("{} free", fs::size(free)));
            // Something mounted for the user (a stick, an image): ejected here.
            let image = self.images.values().find(|l| l.mounts().contains(&d.path)).map(|l| l.image.clone());
            let eject = match image {
                _ if chooser => None,
                Some(image) => Some(Message::Eject(id, image)),
                None if d.path.starts_with("/run/media") => Some(Message::EjectDrive(id, d.path.clone())),
                None => None,
            };
            rows.push(place(d.name.clone(), d.icon, Loc::Dir(d.path.clone()), free, false, eject));
        }
        let top = if self.prefs.grid { PAD } else { HEADER_H };
        let list = widget::scrollable(widget::column::with_children(rows).padding([top, 8.0, 8.0, 8.0]))
            .height(Length::Fill);
        // Its right edge dragged to widen it, inside its width.
        let handle = resize_handle(Message::ResizeStart(id, Edge::Sidebar), 0.0);
        widget::container(widget::row::with_children(vec![list.into(), handle]))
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
        } else if still_loading(tab) {
            Some(match &tab.loc {
                Loc::Archive(archive, _) if archive::Format::of(archive).is_some_and(archive::Format::read_through) => format!(
                    "Reading “{}”…\nA compressed tar is read from start to end to list it; going elsewhere stops it.",
                    ops::name(archive)
                ),
                Loc::Archive(archive, _) => format!("Opening “{}”…", ops::name(archive)),
                _ => "Opening…".into(),
            })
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
            let mut middle = vec![
                vspace((height / 2.0 - 30.0).max(20.0)),
                widget::container(text::body(note))
                    .center_x(Length::Fill)
                    .class(tinted(TEXT3))
                    .into(),
            ];
            // A compressed tar read through: how much of the file is read.
            if still_loading(tab)
                && let Loc::Archive(archive, _) = &tab.loc
                && archive::Format::of(archive).is_some_and(archive::Format::read_through)
                && let Ok(meta) = std::fs::metadata(archive)
            {
                let read = tab.read.load(std::sync::atomic::Ordering::Relaxed);
                let fraction = (read as f32 / meta.len().max(1) as f32).min(1.0);
                // The speed so far (its average, which holds still), and the
                // rest at that speed; once there's a second to go on.
                let elapsed = tab.loading_since.elapsed().as_secs_f64();
                let mut said = format!("{:.0}%", fraction * 100.0);
                if elapsed >= 1.0 && read > 0 {
                    let speed = read as f64 / elapsed;
                    let left = meta.len().saturating_sub(read) as f64 / speed;
                    said += &format!(" · {}/s · about {} left", fs::size(speed as u64), roughly(left));
                }
                middle.push(vspace(14.0));
                middle.push(
                    widget::container(
                        widget::row::with_children(vec![
                            widget::container(bar(fraction)).width(Length::Fixed(280.0)).into(),
                            widget::container(text::small(said)).class(tinted(TEXT2)).into(),
                        ])
                        .spacing(10)
                        .align_y(Alignment::Center),
                    )
                    .center_x(Length::Fill)
                    .into(),
                );
            }
            middle.push(vspace(height / 2.0));
            list = widget::column::with_children(middle).width(Length::Fill);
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
        let scroll = widget::scrollable(background)
            .id(win.scroll_id.clone())
            .on_scroll(move |viewport| Message::Scrolled(id, viewport.absolute_offset().y))
            .width(Length::Fill)
            .height(Length::Fill);
        // Dropped off the folders, into this one. Round the scrollable, not
        // in it: a scrollable lists its drop zones backwards, which put this
        // one ahead of the folders in it, so it took every drop.
        let scroll: E<'a> = match tab.loc.dir() {
            Some(dir) if win.chooser.is_none() => self.drop_target(id, scroll, dir.to_owned()),
            _ => scroll.into(),
        };
        parts.push(scroll);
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
        let column = |label: &str, sort: Option<Sort>, width: Length, right: bool, edge: Option<Edge>| -> E<'a> {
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
            let button = widget::button::custom(content)
                .width(Length::Fill)
                .height(Length::Fixed(HEADER_H - 5.0))
                .padding(0)
                .class(flat_colored(false, CORNER, if on { TEXT } else { TEXT2 }, HOVER))
                .on_press_maybe(sort.map(|s| Message::Do(id, Act::Sort(s))));
            // Its left edge dragged to widen it: inside its width, so the rows keep in line.
            let mut parts: Vec<E<'a>> = Vec::new();
            if let Some(edge) = edge {
                parts.push(resize_handle(Message::ResizeStart(id, edge), 14.0));
            }
            parts.push(button.into());
            widget::row::with_children(parts).width(width).align_y(Alignment::Center).into()
        };
        let shown = Shown::of(win);
        let mut columns: Vec<E<'a>> = vec![hspace(30.0)];
        if tab.in_trash() || tab.search.is_some() {
            let (place, date) = if tab.in_trash() { ("Was in", "Deleted") } else { ("In", "Modified") };
            columns.push(column("Name", Some(Sort::Name), Length::FillPortion(3), false, None));
            if shown.place {
                columns.push(column(place, None, Length::FillPortion(2), false, None));
            }
            if shown.date {
                columns.push(column(date, Some(Sort::Modified), Length::Fixed(self.prefs.date_w), false, Some(Edge::Date)));
            }
            if shown.size {
                columns.push(column("Size", Some(Sort::Size), Length::Fixed(self.prefs.size_w), true, Some(Edge::Size)));
            }
        } else {
            columns.push(column("Name", Some(Sort::Name), Length::Fill, false, None));
            if shown.size {
                columns.push(column("Size", Some(Sort::Size), Length::Fixed(self.prefs.size_w), true, Some(Edge::Size)));
            }
            if shown.date {
                columns.push(column("Modified", Some(Sort::Modified), Length::Fixed(self.prefs.date_w), false, Some(Edge::Date)));
            }
            if shown.kind {
                columns.push(column("Type", Some(Sort::Kind), Length::Fixed(self.prefs.kind_w), false, Some(Edge::Kind)));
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
        let glow = glow(win, Spot::Dir(entry.path.clone()));
        theme::Container::custom(move |_| widget::container::Style {
            background: Some(Background::Color(match (selected || dropping, hovered) {
                _ if dropping => glow,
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
        // The ghost: the grabbed item's icon and name, the count when several go.
        let ghost_of = entry.clone();
        let many = paths.len();
        let grid = self.prefs.grid;
        // The list's pill as wide as its icon, name and count (the name's
        // width guessed from its length), so its middle is known.
        let pill_w = 30.0 + 16.0 + 7.2 * cut(&entry.name, 60).chars().count() as f32 + 10.0 + if many > 1 { 34.0 } else { 0.0 };
        let carried = paths.clone();
        // Out of an archive (extracted where it's dropped) or a folder that
        // can't lose them: copied, never moved.
        let movable = !tab.in_archive() && tab.writable;
        let source = widget::dnd_source::<Message, FileList>(area)
            .action(if movable { DndAction::Copy | DndAction::Move } else { DndAction::Copy })
            .drag_content(move || FileList {
                paths: carried.clone(),
                cut: false,
            })
            // The surface is the item's size and sits where the item was, so
            // the icon and name stay under the pointer where they were grabbed.
            .drag_icon(move |_grabbed| {
                let badge = (many > 1).then(|| -> Element<'static, ()> {
                    widget::container(widget::text(many.to_string()).size(11))
                        .padding([1, 7])
                        .class(theme::Container::custom(|_| widget::container::Style {
                            background: Some(Background::Color(ACCENT)),
                            text_color: Some(ON_ACCENT),
                            border: Border { radius: 9.0.into(), ..Default::default() },
                            ..Default::default()
                        }))
                        .into()
                });
                let look = |inner: Element<'static, ()>| {
                    widget::container(inner).class(theme::Container::custom(|_| widget::container::Style {
                        background: Some(Background::Color(alpha(SELECTED, 0.92))),
                        text_color: Some(TEXT),
                        border: Border {
                            radius: CORNER.into(),
                            width: 1.0,
                            color: alpha(ACCENT, 0.7),
                        },
                        ..Default::default()
                    }))
                };
                let ghost: Element<'static, ()> = if grid {
                    let name = widget::text(middle(&ghost_of.name, 30))
                        .size(12.5)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                        .align_x(iced::alignment::Horizontal::Center)
                        .width(Length::Fill);
                    let mut parts = vec![
                        widget::container(glyph(&ghost_of, 54)).center_x(Length::Fill).center_y(Length::Fixed(74.0)).into(),
                        widget::container(name).width(Length::Fill).height(Length::Fixed(34.0)).clip(true).into(),
                    ];
                    parts.extend(badge);
                    look(widget::column::with_children(parts).spacing(4).padding([6, 6]).align_x(Alignment::Center).into())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else {
                    // As the row draws them: the icon in its 30px, the name after.
                    let mut parts = vec![
                        widget::container(glyph(&ghost_of, 20)).center_x(Length::Fixed(30.0)).into(),
                        widget::container(widget::text(cut(&ghost_of.name, 60)).size(13.5).wrapping(iced::widget::text::Wrapping::None))
                            .padding([0, 8])
                            .into(),
                    ];
                    parts.extend(badge);
                    look(widget::row::with_children(parts).align_y(Alignment::Center).height(Length::Fill).padding([0, 10, 0, 0]).into())
                        .width(Length::Fixed(pill_w))
                        .height(Length::Fill)
                        .clip(true)
                        .into()
                };
                // The compositor puts the icon's corner at the pointer plus
                // this: back by half the ghost centres it under the pointer.
                // Its surface is the item's size: a cell, a row's height.
                let middle = if grid {
                    Vector::new((CELL_W - 6.0) / 2.0, (CELL_H - 6.0) / 2.0)
                } else {
                    Vector::new(pill_w / 2.0, (ROW_H - 2.0) / 2.0)
                };
                (ghost, tree::State::None, Vector::new(-middle.x, -middle.y))
            })
            .on_start(Some(Message::DragStarted(id)))
            .on_finish(Some(Message::DragEnded(id)))
            .on_cancel(Some(Message::DragEnded(id)));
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
                // A long name: cut with an ellipsis, rolled while hovered.
                let label = ui::marquee::ticker(entry.name.clone(), text::row, false);
                let label = if entry.hidden { widget::container(label).class(tinted(TEXT2)) } else { widget::container(label) };
                label.width(Length::Fill).clip(true).into()
            }
        };
        // A left-aligned detail (its type, where it is) rolls when hovered
        // if it's too long, as the name does.
        let faint = |s: String, width: Length, right: bool| -> E<'a> {
            let line: E<'a> = if right {
                text::small(s).wrapping(iced::widget::text::Wrapping::None).into()
            } else {
                ui::marquee::ticker(s, text::small, false)
            };
            widget::container(line)
                .width(width)
                .clip(true)
                .padding([0, 8])
                .align_x(if right { Alignment::End } else { Alignment::Start })
                .class(tinted(TEXT2))
                .into()
        };
        let shown = Shown::of(win);
        // In an archive a folder's size is known: all it holds, unpacked. A
        // file there sized 0 is one whose size its format doesn't keep
        // (a single bzip2 or brotli file): blank, not "0 bytes".
        let size = match (entry.dir, win.tab().in_archive()) {
            (true, false) => String::new(),
            (false, true) if entry.size == 0 => String::new(),
            _ => fs::size(entry.size),
        };
        // A disk image mounted says so where its date would be.
        let modified = match self.images.get(&entry.path) {
            Some(lo) if lo.read_only => "Mounted read-only".to_owned(),
            Some(_) => "Mounted".to_owned(),
            None => entry.modified.map(fs::when).unwrap_or_default(),
        };
        let mut cells: Vec<E<'a>> = vec![
            widget::container(art).center_x(Length::Fixed(30.0)).into(),
        ];
        // Room for a path in its column, as characters.
        let place_chars = ((win.list_width() - 30.0 - self.prefs.date_w - self.prefs.size_w - 60.0) * 0.4 / 7.0).max(8.0) as usize;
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
                cells.push(faint(modified.clone(), Length::Fixed(self.prefs.date_w), false));
            }
            if shown.size {
                cells.push(faint(size, Length::Fixed(self.prefs.size_w), true));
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
                cells.push(faint(modified, Length::Fixed(self.prefs.date_w), false));
            }
            if shown.size {
                cells.push(faint(size, Length::Fixed(self.prefs.size_w), true));
            }
        } else {
            cells.push(widget::container(name).width(Length::Fill).padding([0, 8]).into());
            if shown.size {
                cells.push(faint(size, Length::Fixed(self.prefs.size_w), true));
            }
            if shown.date {
                cells.push(faint(modified, Length::Fixed(self.prefs.date_w), false));
            }
            if shown.kind {
                cells.push(faint(kind_name(entry), Length::Fixed(self.prefs.kind_w), false));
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
        let summary = if still_loading(tab) {
            "Opening…".to_owned()
        } else if tab.loading && tab.shown.is_empty() {
            String::new()
        } else if picked.is_empty() {
            let more = match &tab.search {
                Some(s) if s.running => " · searching…".to_owned(),
                Some(s) if s.found.len() >= fs::MAX_FOUND => format!(" · the first {}", fs::MAX_FOUND),
                _ => String::new(),
            };
            // In an archive: how much the folder holds, unpacked.
            let unpacked = if tab.in_archive() {
                let bytes: u64 = (0..tab.shown.len()).filter_map(|i| tab.entry(i)).map(|e| e.size).sum();
                format!(" · {} unpacked", fs::size(bytes))
            } else {
                String::new()
            };
            format!("{}{unpacked}{more}", count(tab.shown.len()))
        } else {
            // In an archive folders have sizes too: what they hold, unpacked.
            let bytes: u64 = picked.iter().filter(|e| !e.dir || tab.in_archive()).map(|e| e.size).sum();
            match picked.as_slice() {
                [one] if one.dir && !tab.in_archive() => format!("“{}” selected", cut(&one.name, 40)),
                // An archive: its size unpacked too, once measured.
                [one] if !tab.in_archive() && self.unpacked.get(&one.path).is_some_and(Option::is_some) => format!(
                    "“{}” selected ({}, {} unpacked)",
                    cut(&one.name, 40),
                    fs::size(one.size),
                    fs::size(self.unpacked[&one.path].map_or(0, |(_, bytes)| bytes))
                ),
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
        if !tab.writable && tab.loc.dir().is_some() {
            row.push(widget::container(text::small("Read only")).class(tinted(TEXT3)).into());
        } else if let Some((free, _)) = tab.room {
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
            Do(String, String, Message, bool),
            Check(String, bool, Message),
            /// A row that opens a submenu of these (rows and lines).
            Sub(String, Vec<Item>),
            Sep,
        }
        let act = |label: &str, keys: &str, act: Act| Item::Do(label.to_owned(), keys.to_owned(), Message::Do(id, act), true);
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
            MenuKind::Items if tab.in_archive() => {
                items.push(act("Open", "Enter", Act::Open));
                if any_dir && win.chooser.is_none() {
                    items.push(act("Open in New Tab", "", Act::OpenInTab));
                }
                if win.chooser.is_none() {
                    items.push(Item::Sep);
                    items.push(act(&format!("Extract to “{}”", cut(&beside(&tab.loc), 24)), "", Act::Extract));
                }
            }
            MenuKind::Items => {
                items.push(act("Open", "Enter", Act::Open));
                // As Compress: the apps for its kind, the default first, then
                // Other… for any app or a command.
                if any_file && win.chooser.is_none() {
                    let kind = picked.iter().find(|e| !e.dir).map_or(mime::UNKNOWN, |e| e.mime);
                    let mut with: Vec<Item> = mime::apps_for(kind)
                        .into_iter()
                        .take(6)
                        .enumerate()
                        .map(|(i, app)| {
                            let note = if i == 0 { "Default" } else { "" };
                            Item::Do(app.name, note.to_owned(), Message::Do(id, Act::OpenWithApp(app.id)), true)
                        })
                        .collect();
                    if !with.is_empty() {
                        with.push(Item::Sep);
                    }
                    with.push(act("Other…", "", Act::OpenWith));
                    items.push(Item::Sub("Open With".into(), with));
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
                    if tab.writable {
                        items.push(act("Cut", "Ctrl+X", Act::Cut));
                    }
                    items.push(act("Copy", "Ctrl+C", Act::Copy));
                }
                items.push(act("Copy Path", "Ctrl+Shift+C", Act::CopyPath));
                if win.chooser.is_none() {
                    items.push(Item::Sep);
                    // A read-only folder: nothing in it renamed or thrown away.
                    if picked.len() == 1 && tab.writable {
                        items.push(act("Rename…", "F2", Act::Rename));
                    }
                    if tab.writable {
                        items.push(act("Move to the Trash", "Del", Act::Trash));
                    }
                    items.push(Item::Sep);
                    // A disk image: mounted (its folder, or unmount), or how to mount it.
                    if let [one] = picked.as_slice()
                        && !one.dir
                        && let Some(kind) = mount::Kind::of(&one.path)
                    {
                        let row = |label: &str, note: &str, act: Act| Item::Do(label.into(), note.into(), Message::Do(id, act), true);
                        if self.images.contains_key(&one.path) {
                            items.push(act("Open Mounted Folder", "", Act::OpenMount));
                            items.push(act("Unmount", "", Act::Unmount));
                        } else if kind.writable() {
                            items.push(Item::Sub("Mount".into(), vec![
                                row("Read-only", "Safe default", Act::Mount(false)),
                                row("Writable", "Changes the image", Act::Mount(true)),
                                Item::Sep,
                                row("Other…", "", Act::MountOther),
                            ]));
                        } else {
                            // Read-only by nature: nothing to choose.
                            items.push(act("Mount", "", Act::Mount(false)));
                        }
                    }
                    // Extract's quick choice shows the folder it will make: free
                    // among what's listed here (the disk is asked again on the day).
                    let here: std::collections::HashSet<&str> = tab.entries.iter().map(|e| e.name.as_str()).collect();
                    let free = |name: String, dir: bool| {
                        ops::name(&ops::free_name_by(Path::new(&name), false, dir, |p| here.contains(ops::name(p).as_str())))
                    };
                    let item = |label: String, note: String, act: Act| Item::Do(label, note, Message::Do(id, act), true);
                    if let [one] = picked.as_slice()
                        && !one.dir
                        && archive::Format::of(&one.path).is_some()
                    {
                        let here_note = match self.unpacked.get(&one.path) {
                            Some(Some((files, _))) => format!("{} items, no folder", files),
                            _ => "No folder".to_owned(),
                        };
                        let folder = free(archive::stem(&one.path), true);
                        // Read-only here: only somewhere else, so straight to the dialog.
                        if tab.writable {
                            items.push(Item::Sub("Extract".into(), vec![
                                item(format!("{folder}/"), "New folder here".into(), Act::ExtractNew),
                                item("Here".into(), here_note, Act::ExtractHere),
                                Item::Sep,
                                item("Other…".into(), String::new(), Act::ExtractOther),
                            ]));
                        } else {
                            items.push(act("Extract…", "", Act::ExtractOther));
                        }
                    }
                    use archive::{Format, Squeeze};
                    let one_file = matches!(picked.as_slice(), [one] if !one.dir);
                    // One file alone keeps its name (report.csv.zst); anything else is a tar.
                    let zst = if one_file { Format::Single(Squeeze::Zst) } else { Format::Tar(Squeeze::Zst) };
                    let mut quick: Vec<Item> = [Format::Zip, Format::Tar(Squeeze::Gz), zst, Format::SevenZ]
                        .into_iter()
                        // By its ending alone: the names they'd make differ only
                        // there, and a long one cut short hid it.
                        .map(|format| item(format!(".{}", format.extension()), about(format).to_owned(), Act::CompressAs(format)))
                        .collect();
                    quick.push(Item::Sep);
                    quick.push(item("Other…".into(), String::new(), Act::CompressOther));
                    if tab.writable {
                        items.push(Item::Sub("Compress".into(), quick));
                    } else {
                        items.push(act("Compress…", "", Act::CompressOther));
                    }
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
                if picked.len() == 1 && win.chooser.is_none() {
                    items.push(Item::Sep);
                    items.push(act("Properties", "Alt+Enter", Act::Properties));
                }
            }
            MenuKind::Background if tab.in_archive() => {
                if win.chooser.is_none() {
                    items.push(act(&format!("Extract All to “{}”", cut(&beside(&tab.loc), 24)), "", Act::Extract));
                }
                items.push(act("Select All", "Ctrl+A", Act::SelectAll));
                items.push(Item::Sep);
                items.push(Item::Check("Show Hidden Files".into(), self.prefs.hidden, Message::Do(id, Act::ToggleHidden)));
            }
            MenuKind::Trash => {
                items.push(Item::Do("Empty the Trash…".into(), String::new(), Message::Do(id, Act::EmptyTrash), self.trash_full));
            }
            MenuKind::Background => {
                // Emptying it is on the Trash in the sidebar.
                if tab.in_trash() {
                    items.push(act("Select All", "Ctrl+A", Act::SelectAll));
                } else {
                    if tab.writable {
                        items.push(act("New Folder", "Ctrl+Shift+N", Act::NewFolder));
                        if win.chooser.is_none() {
                            items.push(act("Paste", "Ctrl+V", Act::Paste));
                        }
                    }
                    items.push(act("Select All", "Ctrl+A", Act::SelectAll));
                    items.push(Item::Sep);
                    if win.chooser.is_none() {
                        items.push(act("Open in Terminal", "", Act::Terminal));
                    }
                    items.push(act("Copy Path", "", Act::CopyPath));
                    items.push(act("Properties", "", Act::Properties));
                }
                items.push(Item::Sep);
                items.push(Item::Check("Show Hidden Files".into(), self.prefs.hidden, Message::Do(id, Act::ToggleHidden)));
            }
            MenuKind::Place(path, bookmark) => {
                items.push(act("Open in New Tab", "", Act::PlaceInTab(path.clone())));
                if *bookmark {
                    items.push(act("Remove Bookmark", "", Act::Bookmark(path.clone(), false)));
                }
                if self.drives.iter().any(|(d, _)| d.path == *path) {
                    items.push(Item::Sep);
                    items.push(act("Properties", "", Act::DriveProps(path.clone())));
                }
            }
            MenuKind::Tab(index) => {
                items.push(Item::Do("New Tab".into(), "Ctrl+T".into(), Message::NewTab(id, None), true));
                items.push(act("Close Tab", "Ctrl+W", Act::CloseTab(*index)));
                if win.tabs.len() > 1 {
                    items.push(act("Close Other Tabs", "", Act::CloseOthers(*index)));
                }
            }
            MenuKind::More => {
                items.push(act("New Window", "Ctrl+N", Act::NewWindow));
                if tab.loc.dir().is_some() && tab.writable {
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
        // Entering a row shows its submenu, or puts away the one showing.
        let open = win.menu.as_ref().and_then(|m| m.sub);
        let hover = |row: E<'a>, sub: Option<usize>| -> E<'a> { widget::mouse_area(row).on_enter(Message::MenuSub(id, sub)).into() };
        let mut height = 2.0 * MENU_PAD;
        // The submenu showing: how far down its row is, and its rows.
        let mut sub: Option<(f32, Vec<Item>)> = None;
        let mut rows: Vec<E<'a>> = Vec::new();
        for (i, item) in tidy.into_iter().enumerate() {
            rows.push(match item {
                Item::Sep => {
                    height += MENU_SEP;
                    menu_line()
                }
                Item::Do(label, keys, message, enabled) => {
                    height += MENU_ROW;
                    hover(menu_row(None, label, keys, enabled.then_some(message)), None)
                }
                Item::Check(label, on, message) => {
                    height += MENU_ROW;
                    hover(menu_row(Some(on), label, String::new(), Some(message)), None)
                }
                Item::Sub(label, children) => {
                    if open == Some(i) {
                        sub = Some((height - MENU_PAD, children));
                    }
                    height += MENU_ROW;
                    // A press opens it too, for a pointer that came in without moving.
                    hover(menu_row(None, label, "›".into(), Some(Message::MenuSub(id, Some(i)))), Some(i))
                }
            });
        }
        // Where the pointer was, kept inside the window.
        let x = at.x.min(win.size.width - MENU_W - 6.0).max(6.0);
        let y = if at.y + height > win.size.height - 6.0 {
            (at.y - height).max(6.0)
        } else {
            at.y
        };
        let mut cards: Vec<E<'a>> = vec![placed(menu_card(rows, MENU_W), x, y)];
        // The submenu beside its row: to the right, or the left if there's no room.
        if let Some((top, children)) = sub {
            let mut sub_height = 2.0 * MENU_PAD;
            let rows: Vec<E<'a>> = children
                .into_iter()
                .filter_map(|item| match item {
                    Item::Sep => {
                        sub_height += MENU_SEP;
                        Some(menu_line())
                    }
                    Item::Do(label, note, message, enabled) => {
                        sub_height += MENU_ROW;
                        Some(menu_row(None, label, note, enabled.then_some(message)))
                    }
                    Item::Check(..) | Item::Sub(..) => None,
                })
                .collect();
            let right = x + MENU_W - 4.0;
            let sx = if right + SUB_W > win.size.width - 6.0 { (x - SUB_W + 4.0).max(6.0) } else { right };
            let sy = (y + top).min(win.size.height - 6.0 - sub_height).max(6.0);
            cards.push(placed(menu_card(rows, SUB_W), sx, sy));
        }
        // A sheet that closes it, and keeps the pointer from what's under.
        widget::mouse_area(widget::container(iced::widget::stack(cards)).width(Length::Fill).height(Length::Fill))
            .on_press(Message::CloseMenu(id))
            .on_right_press(Message::CloseMenu(id))
            .interaction(iced::mouse::Interaction::Idle)
            .into()
    }

    // ---- questions

    fn dialog<'a>(&'a self, id: Id, win: &'a Win, dialog: &'a Dialog) -> E<'a> {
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
            Dialog::Compress(form) => {
                use super::{CompressEdit, archive::Format};
                let edit = move |e: CompressEdit| Message::CompressForm(id, e);
                let choices = form.choices();
                let labels: Vec<String> = choices.iter().map(|f| format!(".{}", f.extension())).collect();
                let selected = choices.iter().position(|f| *f == form.format);
                let name = widget::text_input("Name", form.name.as_str())
                    .on_input(move |n| edit(CompressEdit::Name(n)))
                    .on_submit(move |_| Message::DialogConfirm(id))
                    .size(14)
                    .padding([6, 10])
                    .style(edged_input(CORNER, form.taken.then_some(WARN)));
                let kind = field(widget::dropdown(labels, selected, move |i| edit(CompressEdit::Format(i))).width(Length::Fixed(110.0)));
                let mut body: Vec<E<'a>> = vec![
                    caption("Name"),
                    widget::row::with_children(vec![name.into(), kind]).spacing(8).align_y(Alignment::Center).into(),
                ];
                // Under the name: that it's taken, or what the format is and what's packed.
                if form.taken {
                    body.push(
                        widget::row::with_children(vec![
                            widget::container(icon("alert-triangle", 14)).class(tinted(WARN)).into(),
                            widget::container(text::small(format!("{} already exists here.", cut(&form.file_name(), 40))))
                                .class(tinted(WARN))
                                .into(),
                            grow(),
                            widget::button::custom(text::small("Keep both"))
                                .padding([2, 6])
                                .class(flat_colored(false, CORNER, ACCENT, HOVER))
                                .on_press(edit(CompressEdit::KeepBoth))
                                .into(),
                        ])
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .into(),
                    );
                } else {
                    let counted = match (&form.counted, form.one_file) {
                        (Some(Some((files, bytes))), false) => format!(" {} items, {}.", files, fs::size(*bytes)),
                        _ => String::new(),
                    };
                    body.push(widget::container(text::small(format!("{}.{counted}", about(form.format)))).class(tinted(TEXT2)).into());
                }
                if let Some((low, high, _)) = form.format.levels() {
                    body.push(caption("Level"));
                    body.push(
                        widget::slider(low..=high, form.level, move |l| edit(CompressEdit::Level(l)))
                            .step(1u32)
                            .class(ui::slider_class(ui::Tone::Normal))
                            .into(),
                    );
                    body.push(
                        widget::row::with_children(vec![
                            widget::container(text::small("Faster")).class(tinted(TEXT3)).into(),
                            grow(),
                            widget::container(text::small("Smaller")).class(tinted(TEXT3)).into(),
                        ])
                        .into(),
                    );
                }
                // One file may be compressed alone; anything else is always in a tar.
                if form.one_file && !matches!(form.format, Format::Zip | Format::SevenZ) {
                    body.push(
                        widget::column::with_children(vec![
                            widget::checkbox(form.wrap).label("Wrap in tar").on_toggle(move |on| edit(CompressEdit::Wrap(on))).into(),
                            widget::container(text::small("Keeps permissions and timestamps. Always on for folders."))
                                .padding([0, 0, 0, 26])
                                .class(tinted(TEXT3))
                                .into(),
                        ])
                        .spacing(2)
                        .into(),
                    );
                }
                body.push(caption("Password"));
                let mut password = widget::secure_input("Only for .zip and .7z", form.password.as_str(), None, true)
                    .size(14)
                    .padding([6, 10])
                    .style(input_style(CORNER));
                if form.format.encrypts() {
                    password = password.on_input(move |p| edit(CompressEdit::Password(p)));
                }
                body.push(password.into());
                body.push(caption("Save in"));
                body.push(
                    widget::row::with_children(vec![
                        widget::container(text::body(spoken(&form.save_in))).width(Length::Fill).into(),
                        secondary("Change…", Message::ChooseFolder(id)),
                    ])
                    .align_y(Alignment::Center)
                    .into(),
                );
                let go = match (form.ready(), form.taken) {
                    (false, _) => primary("Compress", None),
                    (true, true) => warn("Replace", Message::DialogConfirm(id)),
                    (true, false) => primary("Compress", Some(Message::DialogConfirm(id))),
                };
                (
                    format!("Compress {}", names(&form.items)),
                    widget::column::with_children(body).spacing(8).into(),
                    vec![secondary("Cancel", Message::DialogClose(id)), go],
                )
            }
            Dialog::Extract(form) => {
                use super::{ExtractEdit, TAKEN};
                let edit = move |e: ExtractEdit| Message::ExtractForm(id, e);
                let counted = match &form.counted {
                    None => "Counting…".to_owned(),
                    Some(Some((files, bytes))) => format!("{} items, {} when extracted.", files, fs::size(*bytes)),
                    Some(None) => String::new(),
                };
                let mut folder = widget::text_input("Folder name", form.folder.as_str())
                    .size(14)
                    .padding([6, 10])
                    .style(input_style(CORNER));
                if form.in_folder {
                    folder = folder
                        .on_input(move |n| edit(ExtractEdit::Folder(n)))
                        .on_submit(move |_| Message::DialogConfirm(id));
                }
                let labels: Vec<String> = TAKEN.iter().map(|(label, _)| (*label).to_owned()).collect();
                let selected = TAKEN.iter().position(|(_, taken)| *taken == form.taken);
                let body: Vec<E<'a>> = vec![
                    widget::container(text::small(counted)).class(tinted(TEXT2)).into(),
                    caption("Extract to"),
                    widget::row::with_children(vec![
                        widget::container(text::body(spoken(&form.to))).width(Length::Fill).into(),
                        secondary("Change…", Message::ChooseFolder(id)),
                    ])
                    .align_y(Alignment::Center)
                    .into(),
                    widget::checkbox(form.in_folder)
                        .label("Put everything in a new folder")
                        .on_toggle(move |on| edit(ExtractEdit::InFolder(on)))
                        .into(),
                    widget::container(folder).padding([0, 0, 0, 26]).into(),
                    caption("If a file already exists"),
                    field(widget::dropdown(labels, selected, move |i| edit(ExtractEdit::Taken(i))).width(Length::Fill)),
                    widget::checkbox(form.show)
                        .label("Open the folder when done")
                        .on_toggle(move |on| edit(ExtractEdit::Show(on)))
                        .into(),
                    widget::checkbox(form.trash)
                        .label("Move the archive to the Trash afterwards")
                        .on_toggle(move |on| edit(ExtractEdit::Trash(on)))
                        .into(),
                ];
                (
                    format!("Extract “{}”", cut(&ops::name(&form.archive), 40)),
                    widget::column::with_children(body).spacing(8).into(),
                    vec![
                        secondary("Cancel", Message::DialogClose(id)),
                        primary("Extract", form.ready().then_some(Message::DialogConfirm(id))),
                    ],
                )
            }
            Dialog::Clash { paths, .. } => {
                use super::archive::Taken;
                let mut lines: Vec<E<'a>> = vec![
                    widget::container(text::small("Replacing moves what's there to the Trash.")).class(tinted(TEXT2)).into(),
                ];
                lines.extend(paths.iter().take(6).map(|p| text::small(format!("“{}”", cut(&ops::name(p), 60))).into()));
                if paths.len() > 6 {
                    lines.push(text::small(format!("and {} more", paths.len() - 6)).into());
                }
                let title = match paths.as_slice() {
                    [one] => format!("“{}” is here already", cut(&ops::name(one), 30)),
                    many => format!("{} are here already", count(many.len())),
                };
                (
                    title,
                    widget::column::with_children(lines).spacing(4).into(),
                    vec![
                        secondary("Skip", Message::ClashAnswer(id, Taken::Skip)),
                        secondary("Keep Both", Message::ClashAnswer(id, Taken::KeepBoth)),
                        warn("Replace", Message::ClashAnswer(id, Taken::Replace)),
                    ],
                )
            }
            Dialog::Mount(form) => {
                use super::MountEdit;
                let edit = move |e: MountEdit| Message::MountForm(id, e);
                let volumes = match &form.probe {
                    Some(Ok(lo)) => lo.volumes.as_slice(),
                    _ => &[],
                };
                let about = match &form.probe {
                    None => format!("{}, {}. Looking in it…", form.kind.describe(), fs::size(form.size)),
                    Some(Err(err)) => format!("It can't be mounted: {err}."),
                    Some(Ok(_)) if volumes.len() > 1 => {
                        format!("{}, {}, {} partitions.", form.kind.describe(), fs::size(form.size), volumes.len())
                    }
                    Some(Ok(_)) => format!("{}, {}.", form.kind.describe(), fs::size(form.size)),
                };
                let mut body: Vec<E<'a>> = vec![widget::container(text::small(about)).class(tinted(TEXT2)).into()];
                // Several partitions: which. One: nothing to choose, so no list.
                if volumes.len() > 1 {
                    body.push(caption("Partitions"));
                    for (i, volume) in volumes.iter().enumerate() {
                        let label = match (volume.number, volume.name.as_str()) {
                            (Some(n), "") => format!("{n}"),
                            (Some(n), name) => format!("{n} · {name}"),
                            (None, _) => "The whole image".to_owned(),
                        };
                        let checked = form.checked.get(i).copied().unwrap_or(false);
                        body.push(field(
                            widget::row::with_children(vec![
                                widget::checkbox(checked).label(label).on_toggle(move |on| edit(MountEdit::Volume(i, on))).into(),
                                grow(),
                                widget::container(text::small(format!("{} · {}", volume.fs, fs::size(volume.size))))
                                    .class(tinted(TEXT3))
                                    .into(),
                            ])
                            .padding([6, 6])
                            .align_y(Alignment::Center),
                        ));
                    }
                }
                if form.kind.writable() {
                    body.push(caption("Access"));
                    body.push(widget::radio(text::body("Read-only"), false, Some(form.writable), move |w| edit(MountEdit::Writable(w))).into());
                    body.push(
                        widget::column::with_children(vec![
                            widget::radio(text::body("Writable"), true, Some(form.writable), move |w| edit(MountEdit::Writable(w))).into(),
                            widget::container(text::small("Changes are written into the image file."))
                                .padding([0, 0, 0, 26])
                                .class(tinted(TEXT3))
                                .into(),
                        ])
                        .spacing(2)
                        .into(),
                    );
                }
                // udisks picks the place, and takes no other from a user.
                body.push(caption("Mount at"));
                let user = std::env::var("USER").unwrap_or_default();
                body.push(text::body(format!("Automatic, under /run/media/{user}")).into());
                body.push(widget::checkbox(form.open).label("Open when mounted").on_toggle(move |on| edit(MountEdit::Open(on))).into());
                body.push(
                    widget::checkbox(form.keep)
                        .label("Keep mounted after the explorer closes")
                        .on_toggle(move |on| edit(MountEdit::Keep(on)))
                        .into(),
                );
                (
                    format!("Mount “{}”", cut(&ops::name(&form.image), 40)),
                    widget::column::with_children(body).spacing(8).into(),
                    vec![
                        secondary("Cancel", Message::DialogClose(id)),
                        primary("Mount", form.ready().then_some(Message::DialogConfirm(id))),
                    ],
                )
            }
            Dialog::Run(path) => {
                use super::RunHow;
                let name = cut(&ops::name(path), 40);
                (
                    format!("Run “{name}”?"),
                    text::body("It's a program. Run it, or show what's in it?").into(),
                    vec![
                        secondary("Cancel", Message::DialogClose(id)),
                        secondary("Show", Message::Run(id, RunHow::Show)),
                        secondary("Run in Terminal", Message::Run(id, RunHow::Terminal)),
                        primary("Run", Some(Message::Run(id, RunHow::Run))),
                    ],
                )
            }
            Dialog::OpenWith(form) => {
                let edit = move |e: OpenEdit| Message::OpenForm(id, e);
                let now = move |app: String| Message::OpenWithNow(id, app);
                let mut body = picker(form, win.field_id.clone(), edit, now, Message::DialogConfirm(id), Length::Fixed(250.0));
                // Only when they're all of one type: that type's default, for every app.
                if let Some(m) = form.mime {
                    body.push(
                        widget::checkbox(form.always)
                            .label(format!("Always use for every {}", mime::spoken(m)))
                            .on_toggle(move |on| edit(OpenEdit::Always(on)))
                            .into(),
                    );
                }
                (
                    format!("Open {} with", names(&form.files)),
                    widget::column::with_children(body).spacing(8).into(),
                    vec![
                        secondary("Cancel", Message::DialogClose(id)),
                        primary("Open", form.ready().then_some(Message::DialogConfirm(id))),
                    ],
                )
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
            .class(fill(alpha(Color::BLACK, 0.35), if win.square { 0.0 } else { RADIUS }));
        widget::mouse_area(sheet)
            .on_press(Message::Nothing)
            .interaction(iced::mouse::Interaction::Idle)
            .into()
    }
}

/// A thin line between groups of a menu's rows.
fn menu_line<'a>() -> E<'a> {
    widget::container(
        widget::container(widget::space::horizontal())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .class(fill(alpha(TEXT, 0.1), 0.0)),
    )
    .padding([4, 8])
    .into()
}

/// A menu's card of rows.
fn menu_card<'a>(rows: Vec<E<'a>>, width: f32) -> E<'a> {
    widget::container(widget::column::with_children(rows))
        .padding(MENU_PAD)
        .width(Length::Fixed(width))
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
        }))
        .into()
}

/// A card at a point in the window.
fn placed<'a>(card: E<'a>, x: f32, y: f32) -> E<'a> {
    widget::container(card)
        .padding(Padding {
            top: y,
            left: x,
            right: 0.0,
            bottom: 0.0,
        })
        // The whole window, so a stack of these doesn't clip one by another's size.
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// What an archive format is good for, beside it in the Compress submenu.
fn about(format: archive::Format) -> &'static str {
    use archive::{Format, Squeeze};
    match format {
        Format::Zip => "Opens anywhere",
        Format::SevenZ => "Smallest",
        Format::Tar(Squeeze::Gz) => "The usual on Linux",
        Format::Tar(Squeeze::Zst) => "Small and quick",
        Format::Tar(Squeeze::Xz) => "Smallest, slow",
        Format::Tar(Squeeze::Bz2) => "Small, slow",
        Format::Tar(Squeeze::Lz4) => "Quickest, larger",
        Format::Tar(Squeeze::Br) => "Brotli",
        Format::Tar(Squeeze::None) => "Not compressed",
        Format::Single(Squeeze::Gz) => "The usual",
        Format::Single(Squeeze::Zst) => "Small and quick",
        Format::Single(Squeeze::Xz) => "Smallest, slow",
        Format::Single(Squeeze::Bz2) => "Small, slow",
        Format::Single(Squeeze::Lz4) => "Quickest, larger",
        Format::Single(Squeeze::Br) => "Brotli",
        Format::Single(Squeeze::None) => "",
    }
}

/// A count with its thousands apart (1,204).
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The folder an archive shown sits in, by name: where Extract puts things.
fn beside(loc: &Loc) -> String {
    match loc {
        Loc::Archive(archive, _) => archive.parent().map(|p| Loc::Dir(p.to_owned()).title()).unwrap_or_default(),
        _ => String::new(),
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
fn menu_row<'a>(check: Option<bool>, label: String, keys: String, on_press: Option<Message>) -> E<'a> {
    let mut parts: Vec<E<'a>> = Vec::new();
    if let Some(on) = check {
        parts.push(
            widget::container(if on { E::from(icon("check", 14)) } else { hspace(14.0) })
                .class(tinted(ACCENT))
                .into(),
        );
    }
    let fg = if on_press.is_some() { TEXT } else { TEXT3 };
    // One line, cut short with an ellipsis and rolled while hovered (a
    // long name in Compress's choices), as the overview's labels are.
    parts.push(widget::container(ui::marquee::ticker(label, text::body, false)).width(Length::Fill).class(tinted(fg)).into());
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

#[cfg(test)]
mod tests {
    #[test]
    fn times_to_go_are_said_roughly() {
        assert_eq!(super::roughly(0.2), "1 s");
        assert_eq!(super::roughly(14.4), "14 s");
        assert_eq!(super::roughly(89.0), "89 s");
        assert_eq!(super::roughly(185.0), "3 min");
        assert_eq!(super::roughly(4800.0), "80 min");
        assert_eq!(super::roughly(5400.0), "1 h 30 min");
    }
}
