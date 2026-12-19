//! The main window's widgets, redrawn from the [`Model`].

use std::cell::Cell;
use std::rc::Rc;

use roal_core::InfoHash;
use wxdragon::ffi;
use wxdragon::prelude::*;

use crate::clients;
use crate::format;
use crate::i18n::{lang, tr};
use crate::model::{Change, Column, Dot, Model};
use crate::settings::WindowGeometry;

use super::{icons, ids};

// Device-independent pixels.
const DEFAULT_SIZE: (i32, i32) = (880, 520);
const DOT_BOX: i32 = 16;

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
    pub(crate) start: bool,
    pub(crate) stop: bool,
    pub(crate) remove: bool,
    /// Add, Settings and the like: off while quitting.
    pub(crate) general: bool,
}

/// A list row as last written to the control.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shown {
    cells: [String; Column::ALL.len()],
    dot: Option<Dot>,
}

pub(crate) struct MainWindow {
    pub(crate) frame: Frame,
    pub(crate) list: ListCtrl,
    toolbar: Option<ToolBar>,
    status: StatusBar,
    commands: Option<Commands>,
    /// To only rewrite the cells that changed.
    shown: Vec<Shown>,
}

impl MainWindow {
    /// Hidden and empty.
    pub(crate) fn build() -> Self {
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
        let toolbar = build_toolbar(&frame);
        let list = build_list(&frame);
        let status = build_status_bar(&frame);
        // Dot bitmaps are in physical pixels: remade when the window moves to another scale.
        let dot_side = Rc::new(Cell::new(0));
        update_dot_images(&frame, list, &dot_side);
        frame.on_idle(move |_| update_dot_images(&frame, list, &dot_side));

        Self {
            frame,
            list,
            toolbar,
            status,
            commands: None,
            shown: Vec::new(),
        }
    }

    pub(crate) fn set_commands(&mut self, commands: Commands) {
        if self.commands == Some(commands) {
            return;
        }
        self.commands = Some(commands);
        let states = [
            (ids::START, commands.start),
            (ids::STOP, commands.stop),
            (ids::REMOVE, commands.remove),
            (ids::ADD, commands.general),
            (ids::SETTINGS, commands.general),
        ];
        if let Some(toolbar) = &self.toolbar {
            for (id, enabled) in states {
                toolbar.enable_tool(id, enabled);
            }
        }
        if let Some(menu_bar) = self.frame.get_menu_bar() {
            for (id, enabled) in states {
                menu_bar.enable_item(id, enabled);
            }
            menu_bar.enable_item(ids::SELECT_ALL, commands.general);
            menu_bar.enable_item(ids::OPEN_DATA_DIR, commands.general);
        }
    }

    pub(crate) fn render_status(&self, model: &Model) {
        let (s, lang) = (tr(), lang());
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
            s.restart_required(&client)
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

    /// `selection` and `focus` from before the change are restored by identity.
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

    fn render_row(&mut self, model: &Model, row: usize) {
        let Some(shown) = self.shown.get_mut(row) else {
            return;
        };
        let item = to_item(row);
        for (index, column) in Column::ALL.into_iter().enumerate() {
            let text = model.torrents.cell(row, column, lang());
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

    pub(crate) fn focused_row(&self) -> Option<usize> {
        let item = self
            .list
            .get_next_item(-1, ListNextItemFlag::All, ListItemState::Focused);
        usize::try_from(item).ok()
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.list.get_selected_item_count() > 0
    }

    pub(crate) fn select_all(&self) {
        self.list
            .set_item_state(-1, ListItemState::Selected, ListItemState::Selected);
    }

    /// `None` while minimised; when maximised, `previous` provides the restored size.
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

    pub(crate) fn present(&self) {
        self.frame.show(true);
        if self.frame.is_iconized() {
            self.frame.iconize(false);
        }
        self.frame.raise();
        self.list.set_focus();
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.frame.is_shown() && !self.frame.is_iconized()
    }
}

pub(super) fn to_item(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

pub(super) fn to_column(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// In the order of the list's image list.
const DOTS: [Dot; 2] = [Dot::Idle, Dot::Seeding];

const fn dot_image(dot: Dot) -> i32 {
    match dot {
        Dot::Idle => 0,
        Dot::Seeding => 1,
    }
}

fn update_dot_images(frame: &Frame, list: ListCtrl, current_side: &Cell<i32>) {
    let side = frame.from_dip_int(DOT_BOX);
    if side == current_side.get() {
        return;
    }
    current_side.set(side);
    let images = ImageList::new(side, side, false, 2);
    for dot in DOTS {
        if let Some(bitmap) = icons::status_dot(dot, side) {
            images.add_bitmap(&bitmap);
        }
    }
    list.set_image_list(images, image_list_type::SMALL);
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

/// Start and Stop are two tools: wxdragon can neither change a tool's image nor remove a tool.
fn build_toolbar(frame: &Frame) -> Option<ToolBar> {
    let s = tr();
    let icons_only = ToolBarStyle::Default | ToolBarStyle::Flat | ToolBarStyle::NoDivider;
    // The macOS toolbar is merged with the title bar and shows icons alone, as system apps do.
    let style = if cfg!(target_os = "macos") {
        icons_only
    } else {
        icons_only | ToolBarStyle::Text
    };
    let toolbar = frame.create_tool_bar(Some(style), -1)?;
    toolbar.add_tool_bundle(
        ids::START,
        s.tool_start,
        &icons::toolbar_glyph(icons::glyph::START),
        s.tip_start,
    );
    toolbar.add_tool_bundle(
        ids::STOP,
        s.tool_stop,
        &icons::toolbar_glyph(icons::glyph::STOP),
        s.tip_stop,
    );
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

/// Not virtual: wxdragon cannot supply a virtual item's image. No border: wx draws it badly.
fn build_list(frame: &Frame) -> ListCtrl {
    let s = tr();
    let list = ListCtrl::builder(frame)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::from_bits_retain(ffi::WXD_BORDER_NONE))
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

/// wxdragon's own `STB_DEFAULT_STYLE` is 0, not wxWidgets' default.
fn build_status_bar(frame: &Frame) -> StatusBar {
    let status = frame.create_status_bar(4, ffi::WXD_STB_DEFAULT_STYLE, -1, "status");
    status.set_status_widths(&[
        frame.from_dip_int(150),
        frame.from_dip_int(170),
        -1,
        frame.from_dip_int(110),
    ]);
    status
}
