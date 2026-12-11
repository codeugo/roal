//! The main window: menu bar, toolbar, the report list and the status bar. This module builds
//! the widgets and redraws them from the [`Model`]; the reactions to user input live in
//! [`super::app`].
//!
//! Everything is a stock control with its native look; the only styling is what keeps the
//! chrome as flat as the system's own windows (see [`build_toolbar`], [`build_list`] and
//! [`build_status_bar`]).

use std::cell::Cell;
use std::rc::Rc;

use roal_core::InfoHash;
use wxdragon::prelude::*;

use crate::clients;
use crate::format;
use crate::i18n::{Lang, tr};
use crate::model::{Change, Column, Dot, Model};
use crate::settings::WindowGeometry;

use super::{icons, ids};

/// Default client size of a first start (device-independent pixels).
const DEFAULT_SIZE: (i32, i32) = (880, 520);

/// Side of the square image holding a row's status dot (device-independent pixels).
const DOT_BOX: i32 = 16;

/// `wxBORDER_NONE`, which `ListCtrlStyle` does not name.
const BORDER_NONE: i64 = 0x0020_0000;

/// Width of each column (device-independent pixels).
const fn column_width(column: Column) -> i32 {
    match column {
        Column::Name => 340,
        Column::Status => 170,
        Column::Speed | Column::Uploaded => 90,
        Column::Peers => 80,
    }
}

/// Which commands are enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per independent command"
)]
pub(crate) struct Commands {
    /// Seeding is on: the Start/Stop tool shows Stop.
    pub(crate) seeding: bool,
    /// Start seeding.
    pub(crate) start: bool,
    /// Stop seeding.
    pub(crate) stop: bool,
    /// Remove the selection.
    pub(crate) remove: bool,
    /// Add, Settings (everything but Quit is disabled while quitting).
    pub(crate) general: bool,
}

/// What the frame's idle handler rebuilds: the toolbar and the list's dot images.
///
/// The toolbar's first tool is Start or Stop. wxdragon can neither change a tool's image and
/// label nor delete a tool, so switching the face rebuilds the toolbar; and since it destroys
/// windows lazily (at idle time) while a frame accepts a new toolbar only once the old one is
/// gone, the new toolbar is created by the idle handler once wxWidgets has deleted the old
/// one. The frame is frozen meanwhile: the deletion happens before idle time, and the window
/// would otherwise be painted once without a toolbar, the list filling its place.
///
/// The dot images are bitmaps of a fixed size in physical pixels: they are made again when the
/// window moves to a screen with another scale.
#[derive(Default)]
struct Chrome {
    /// The toolbar on screen (none while being rebuilt, or if the platform has none).
    toolbar: Cell<Option<ToolBar>>,
    /// The toolbar being destroyed, until wxWidgets has deleted it.
    retiring: Cell<Option<ToolBar>>,
    /// A toolbar rebuild is due.
    rebuild: Cell<bool>,
    /// The frame is frozen until the toolbar is rebuilt.
    frozen: Cell<bool>,
    /// The Start/Stop tool shows Stop.
    stop_face: Cell<bool>,
    /// The command states, applied to a rebuilt toolbar.
    commands: Cell<Commands>,
    /// Side of the dot images in the list (physical pixels).
    dot_side: Cell<i32>,
}

/// What a list row shows, as last written to the control.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shown {
    cells: [String; Column::ALL.len()],
    dot: Option<Dot>,
}

/// The widgets of the main window.
pub(crate) struct MainWindow {
    /// The frame.
    pub(crate) frame: Frame,
    /// The torrent list.
    pub(crate) list: ListCtrl,
    chrome: Rc<Chrome>,
    status: StatusBar,
    commands: Option<Commands>,
    /// The rows in the list control, to only rewrite the cells that changed.
    shown: Vec<Shown>,
    lang: Lang,
}

impl MainWindow {
    /// Builds the (hidden, empty) window.
    pub(crate) fn build(lang: Lang) -> Self {
        let frame = Frame::builder().with_title("ROAL").build();
        frame.set_client_size(Size::new(
            frame.from_dip_int(DEFAULT_SIZE.0),
            frame.from_dip_int(DEFAULT_SIZE.1),
        ));
        frame.set_min_size(Size::new(
            frame.from_dip_int(WindowGeometry::MIN_WIDTH),
            frame.from_dip_int(WindowGeometry::MIN_HEIGHT),
        ));
        if let Some(icon) = icons::app_icon() {
            frame.set_icon(&icon);
        }
        frame.set_menu_bar(menu_bar());
        let chrome = Rc::new(Chrome::default());
        chrome.toolbar.set(build_toolbar(&frame, false));
        let list = build_list(&frame);
        update_dot_images(&frame, list, &chrome.dot_side);
        let status = build_status_bar(&frame);
        let shared = Rc::clone(&chrome);
        frame.on_idle(move |data| {
            if let WindowEventData::Idle(event) = &data {
                rebuild_toolbar(&frame, &shared, event);
                update_dot_images(&frame, list, &shared.dot_side);
            }
        });

        Self {
            frame,
            list,
            chrome,
            status,
            commands: None,
            shown: Vec::new(),
            lang,
        }
    }

    /// Enables and disables the commands of the toolbar and the menu bar, and shows Start or
    /// Stop in the toolbar.
    pub(crate) fn set_commands(&mut self, commands: Commands) {
        if self.commands == Some(commands) {
            return;
        }
        self.commands = Some(commands);
        let chrome = &self.chrome;
        chrome.commands.set(commands);
        if chrome.stop_face.get() == commands.seeding {
            if let Some(toolbar) = chrome.toolbar.get() {
                enable_tools(toolbar, commands);
            }
        } else {
            chrome.stop_face.set(commands.seeding);
            if let Some(toolbar) = chrome.toolbar.take() {
                self.frame.freeze();
                chrome.frozen.set(true);
                toolbar.destroy();
                chrome.retiring.set(Some(toolbar));
                chrome.rebuild.set(true);
            }
        }
        if let Some(menu_bar) = self.frame.get_menu_bar() {
            for (id, enabled) in command_states(commands) {
                menu_bar.enable_item(id, enabled);
            }
            menu_bar.enable_item(ids::SELECT_ALL, commands.general);
            menu_bar.enable_item(ids::OPEN_DATA_DIR, commands.general);
        }
    }

    /// Rewrites the status bar: speed (or "Not seeding") · uploaded this session · emulated
    /// client · torrent count.
    pub(crate) fn render_status(&self, model: &Model, lang: Lang) {
        let s = tr();
        let summary = &model.summary;
        let speed = if summary.seeding {
            crate::i18n::Strings::upload_speed(&format::speed(summary.global_speed, lang))
        } else {
            s.not_seeding.to_owned()
        };
        let client = match (&summary.client, &summary.config) {
            (Some(client), _) => client.user_agent.clone(),
            (None, Some(config)) => clients::label(&config.client).to_owned(),
            (None, None) => String::new(),
        };
        let client = if summary.restart_required {
            format!("{client} ({})", s.restart_required)
        } else {
            client
        };
        self.status.set_status_text(&speed, 0);
        self.status.set_status_text(
            &s.session_uploaded(&format::size(summary.total_uploaded, lang)),
            1,
        );
        self.status.set_status_text(&client, 2);
        self.status
            .set_status_text(&s.torrent_count(model.torrents.len()), 3);
    }

    /// Redraws the list after a model change. `selection` and `focus` are the selected and
    /// focused torrents from before the change, restored by identity when rows moved.
    pub(crate) fn render_list(
        &mut self,
        change: &Change,
        model: &Model,
        selection: &[InfoHash],
        focus: Option<InfoHash>,
    ) {
        let list = self.list;
        let count = model.torrents.len();
        match change {
            Change::Rows(rows) => {
                for &row in rows {
                    self.render_row(model, row);
                }
            }
            Change::All => {
                for row in 0..count {
                    self.render_row(model, row);
                }
            }
            Change::None => {}
            Change::Layout => {
                list.freeze();
                while self.shown.len() < count {
                    list.insert_item(to_item(self.shown.len()), "", None);
                    self.shown.push(Shown::default());
                }
                while self.shown.len() > count {
                    self.shown.pop();
                    list.delete_item(to_item(self.shown.len()));
                }
                for row in 0..count {
                    self.render_row(model, row);
                }
                // Item -1 addresses every item.
                list.set_item_state(-1, ListItemState::default(), ListItemState::Selected);
                for info_hash in selection {
                    if let Some(row) = model.torrents.position(info_hash) {
                        list.set_item_state(
                            to_item(row),
                            ListItemState::Selected,
                            ListItemState::Selected,
                        );
                    }
                }
                if let Some(row) = focus.and_then(|hash| model.torrents.position(&hash)) {
                    list.set_item_state(
                        to_item(row),
                        ListItemState::Focused,
                        ListItemState::Focused,
                    );
                }
                list.thaw();
            }
        }
    }

    /// Writes the cells and the dot of a row that differ from what the control shows.
    fn render_row(&mut self, model: &Model, row: usize) {
        let Some(shown) = self.shown.get_mut(row) else {
            return;
        };
        let item = to_item(row);
        for (index, column) in Column::ALL.into_iter().enumerate() {
            let text = model.torrents.cell(row, column, self.lang);
            if shown.cells[index] != text {
                self.list
                    .set_item_text_by_column(item, to_column(index), &text);
                shown.cells[index] = text;
            }
        }
        let dot = model.torrents.dot(row);
        if shown.dot != Some(dot) {
            self.list.set_item_image(item, dot_image(dot));
            shown.dot = Some(dot);
        }
    }

    /// Display indices of the selected rows.
    pub(crate) fn selected_rows(&self) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut item = -1_i64;
        loop {
            let next =
                self.list
                    .get_next_item(item, ListNextItemFlag::All, ListItemState::Selected);
            let Ok(row) = usize::try_from(next) else {
                break;
            };
            rows.push(row);
            item = i64::from(next);
        }
        rows
    }

    /// Display index of the focused row.
    pub(crate) fn focused_row(&self) -> Option<usize> {
        let item = self
            .list
            .get_next_item(-1, ListNextItemFlag::All, ListItemState::Focused);
        usize::try_from(item).ok()
    }

    /// Whether at least one row is selected.
    pub(crate) fn has_selection(&self) -> bool {
        self.list.get_selected_item_count() > 0
    }

    /// Selects every row.
    pub(crate) fn select_all(&self) {
        self.list
            .set_item_state(-1, ListItemState::Selected, ListItemState::Selected);
    }

    /// Saves-worthy geometry of the window: `None` while minimised (the position is
    /// meaningless then). When maximised, `previous` provides the restored size.
    pub(crate) fn geometry(&self, previous: Option<WindowGeometry>) -> Option<WindowGeometry> {
        if self.frame.is_iconized() {
            return None;
        }
        if self.frame.is_maximized() {
            return previous.map(|geometry| WindowGeometry {
                maximized: true,
                ..geometry
            });
        }
        let position = self.frame.get_position();
        let size = self.frame.get_size();
        Some(WindowGeometry {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: false,
        })
    }

    /// Places the window as saved, if that is still on a screen; centred otherwise.
    pub(crate) fn restore_geometry(&self, geometry: Option<WindowGeometry>) {
        let screens: Vec<(i32, i32, i32, i32)> = Display::all()
            .map(|display| {
                let area = display.client_area();
                (area.x, area.y, area.width, area.height)
            })
            .collect();
        match geometry.filter(|g| g.is_usable(&screens)) {
            Some(g) => {
                self.frame.set_size_with_pos(g.x, g.y, g.width, g.height);
                if g.maximized {
                    self.frame.maximize(true);
                }
            }
            None => self.frame.centre(),
        }
    }

    /// Shows, restores and raises the window.
    pub(crate) fn present(&self) {
        self.frame.show(true);
        if self.frame.is_iconized() {
            self.frame.iconize(false);
        }
        self.frame.raise();
        self.list.set_focus();
    }

    /// Whether the window is on screen (shown and not minimised).
    pub(crate) fn is_visible(&self) -> bool {
        self.frame.is_shown() && !self.frame.is_iconized()
    }
}

/// A list index for wxWidgets.
fn to_item(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

/// A column index for wxWidgets.
fn to_column(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// The dots, in the order of the list's image list.
const DOTS: [Dot; 2] = [Dot::Idle, Dot::Seeding];

/// The index of a dot in the list's image list.
const fn dot_image(dot: Dot) -> i32 {
    match dot {
        Dot::Idle => 0,
        Dot::Seeding => 1,
    }
}

/// Gives the list dot images made for the window's current scale, unless it has them already.
fn update_dot_images(frame: &Frame, list: ListCtrl, current_side: &Cell<i32>) {
    let side = frame.from_dip_int(DOT_BOX);
    if side == current_side.get() {
        return;
    }
    current_side.set(side);
    let images = ImageList::new(side, side, false, 2);
    for dot in DOTS {
        let bitmap = u32::try_from(side)
            .ok()
            .and_then(|side| icons::status_dot(dot, side));
        if let Some(bitmap) = bitmap {
            images.add_bitmap(&bitmap);
        }
    }
    list.set_image_list(images, image_list_type::SMALL);
}

/// Whether each command shared by the toolbar and the menu bar is enabled.
fn command_states(commands: Commands) -> [(Id, bool); 5] {
    [
        (ids::START, commands.start),
        (ids::STOP, commands.stop),
        (ids::REMOVE, commands.remove),
        (ids::ADD, commands.general),
        (ids::SETTINGS, commands.general),
    ]
}

/// Enables and disables the tools (enabling the absent one of Start/Stop does nothing).
fn enable_tools(toolbar: ToolBar, commands: Commands) {
    for (id, enabled) in command_states(commands) {
        toolbar.enable_tool(id, enabled);
    }
}

/// Builds the toolbar again once the one it replaces is deleted (idle handler).
fn rebuild_toolbar(frame: &Frame, chrome: &Chrome, event: &IdleEventData) {
    if !chrome.rebuild.get() {
        return;
    }
    if chrome.retiring.get().is_some_and(|old| old.is_valid()) {
        // Destroyed during this idle pass: deleted at the start of the next one.
        event.request_more(true);
        return;
    }
    chrome.retiring.set(None);
    chrome.rebuild.set(false);
    let toolbar = build_toolbar(frame, chrome.stop_face.get());
    if let Some(toolbar) = toolbar {
        enable_tools(toolbar, chrome.commands.get());
    }
    chrome.toolbar.set(toolbar);
    if chrome.frozen.replace(false) {
        frame.thaw();
    }
}

fn menu_bar() -> MenuBar {
    let s = tr();
    let file = Menu::builder()
        .append_item(ids::ADD, s.menu_add, s.tip_add)
        .append_separator()
        .append_item(ids::START, s.menu_start, s.tip_start)
        .append_item(ids::STOP, s.menu_stop, s.tip_stop)
        .append_separator()
        .append_item(ids::OPEN_DATA_DIR, s.menu_open_data_dir, "")
        .append_separator()
        .append_item(ids::CLOSE_WINDOW, s.menu_close_window, "")
        .append_item(ids::QUIT, s.menu_quit, "")
        .build();
    let edit = Menu::builder()
        .append_item(ids::REMOVE, s.menu_remove, s.tip_remove)
        .append_item(ids::SELECT_ALL, s.menu_select_all, "")
        .append_separator()
        .append_item(ids::SETTINGS, s.menu_settings, s.tip_settings)
        .build();
    let help = Menu::builder()
        .append_item(ids::ABOUT, s.menu_about, "")
        .build();
    MenuBar::builder()
        .append(file, s.menu_file)
        .append(edit, s.menu_edit)
        .append(help, s.menu_help)
        .build()
}

/// The toolbar, its first tool showing Start, or Stop when `stop_face`.
///
/// `NoDivider`: without it the Windows toolbar draws a 2 px etched line along its top edge,
/// which wxWidgets paints in the window colour in dark mode: a black bar under the menu bar.
/// In dark mode the toolbar also takes the menu bar's colour (wxWidgets gives it the slightly
/// lighter button face colour), so that the two share one flat surface as in the system's own
/// windows; in light mode both already use the system colours.
fn build_toolbar(frame: &Frame, stop_face: bool) -> Option<ToolBar> {
    let s = tr();
    let style =
        ToolBarStyle::Default | ToolBarStyle::Text | ToolBarStyle::Flat | ToolBarStyle::NoDivider;
    let toolbar = frame.create_tool_bar(Some(style), -1)?;
    if cfg!(windows) && is_dark() {
        toolbar.set_background_color(SystemSettings::get_colour(SystemColour::Menu));
    }
    if stop_face {
        toolbar.add_tool_bundle(
            ids::STOP,
            s.tool_stop,
            &icons::toolbar_glyph(icons::glyph::STOP),
            s.tip_stop,
        );
    } else {
        toolbar.add_tool_bundle(
            ids::START,
            s.tool_start,
            &icons::toolbar_glyph(icons::glyph::START),
            s.tip_start,
        );
    }
    toolbar.add_separator();
    toolbar.add_tool_bundle(
        ids::ADD,
        s.tool_add,
        &icons::toolbar_glyph(icons::glyph::ADD),
        s.tip_add,
    );
    toolbar.add_tool_bundle(
        ids::REMOVE,
        s.tool_remove,
        &icons::toolbar_glyph(icons::glyph::REMOVE),
        s.tip_remove,
    );
    toolbar.add_separator();
    toolbar.add_tool_bundle(
        ids::SETTINGS,
        s.tool_settings,
        &icons::toolbar_glyph(icons::glyph::SETTINGS),
        s.tip_settings,
    );
    toolbar.realize();
    Some(toolbar)
}

/// The torrent list: a plain report list, the status dots being item images.
///
/// It is not a virtual list because wxdragon cannot supply the image of a virtual item. It has
/// no border: it fills the window between the toolbar and the status bar like the content of
/// the system's own windows (the default themed border is drawn as a bright grey frame by
/// wxWidgets in dark mode, and doubles the status bar's top line in light mode).
fn build_list(frame: &Frame) -> ListCtrl {
    let s = tr();
    let list = ListCtrl::builder(frame)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::from_bits_retain(BORDER_NONE))
        .build();
    for (index, column) in Column::ALL.into_iter().enumerate() {
        let title = match column {
            Column::Name => s.col_name,
            Column::Status => s.col_status,
            Column::Speed => s.col_speed,
            Column::Uploaded => s.col_uploaded,
            Column::Peers => s.col_peers,
        };
        let format = if column.is_numeric() {
            ListColumnFormat::Right
        } else {
            ListColumnFormat::Left
        };
        list.insert_column(
            to_item(index),
            title,
            format,
            frame.from_dip_int(column_width(column)),
        );
    }
    list
}

/// The status bar: speed · uploaded this session · emulated client · torrent count.
///
/// On Windows it has wxWidgets' default style (`wxSTB_DEFAULT_STYLE`: size grip, ellipsized
/// fields with their full text as tooltip). Without the size grip the native control is placed
/// with `CCS_TOP`, which draws a divider along its top edge, and in dark mode both that divider
/// and the field borders come out black; with the grip, wxWidgets paints the dark status bar
/// itself, with the subtle 1 px separators of the light one.
fn build_status_bar(frame: &Frame) -> StatusBar {
    /// `wxSTB_SIZEGRIP | wxSTB_SHOW_TIPS | wxSTB_ELLIPSIZE_END | wxFULL_REPAINT_ON_RESIZE`.
    const STB_DEFAULT_STYLE: i64 = 0x0010 | 0x0020 | 0x0100 | 0x0001_0000;
    let style = if cfg!(windows) { STB_DEFAULT_STYLE } else { 0 };
    let status = frame.create_status_bar(4, style, -1, "status");
    status.set_status_widths(&[
        frame.from_dip_int(150),
        frame.from_dip_int(170),
        -1,
        frame.from_dip_int(110),
    ]);
    status
}

/// Whether the window uses dark colours.
fn is_dark() -> bool {
    let window = SystemSettings::get_colour(SystemColour::Window);
    u32::from(window.r) + u32::from(window.g) + u32::from(window.b) < 3 * 128
}
