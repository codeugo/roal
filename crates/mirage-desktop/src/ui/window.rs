//! The main window: menu bar, toolbar, the virtual report list and the status bar. This module
//! builds the widgets and redraws them from the [`Model`]; the reactions to user input live in
//! [`super::app`].

use std::cell::RefCell;
use std::rc::Rc;

use mirage_core::InfoHash;
use wxdragon::prelude::*;

use crate::clients;
use crate::format;
use crate::i18n::{Lang, tr};
use crate::model::{Change, Column, Model};
use crate::settings::WindowGeometry;

use super::{icons, ids};

/// Default client size of a first start (device-independent pixels).
const DEFAULT_SIZE: (i32, i32) = (880, 520);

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
    /// Start seeding.
    pub(crate) start: bool,
    /// Stop seeding.
    pub(crate) stop: bool,
    /// Remove the selection.
    pub(crate) remove: bool,
    /// Add, Settings (everything but Quit is disabled while quitting).
    pub(crate) general: bool,
}

/// The widgets of the main window.
pub(crate) struct MainWindow {
    /// The frame.
    pub(crate) frame: Frame,
    /// The torrent list.
    pub(crate) list: ListCtrl,
    toolbar: Option<ToolBar>,
    status: StatusBar,
    commands: Option<Commands>,
}

impl MainWindow {
    /// Builds the (hidden) window; the list draws its cells from `model`.
    pub(crate) fn build(model: &Rc<RefCell<Model>>, lang: Lang) -> Self {
        let frame = Frame::builder().with_title("Mirage").build();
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
        let list = build_list(&frame, model, lang);

        let status = frame.create_status_bar(4, 0, -1, "status");
        status.set_status_widths(&[
            frame.from_dip_int(150),
            frame.from_dip_int(170),
            -1,
            frame.from_dip_int(110),
        ]);

        Self {
            frame,
            list,
            toolbar,
            status,
            commands: None,
        }
    }

    /// Enables and disables the commands of the toolbar and the menu bar.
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
        &self,
        change: &Change,
        model: &Model,
        selection: &[InfoHash],
        focus: Option<InfoHash>,
    ) {
        let list = &self.list;
        let count = model.torrents.len();
        let last_item = to_item(count.saturating_sub(1));
        match change {
            Change::Rows(rows) => match rows.as_slice() {
                [] => {}
                [row] => list.refresh_item(to_item(*row)),
                [first, .., end] => list.refresh_items(to_item(*first), to_item(*end)),
            },
            Change::All if count > 0 => list.refresh_items(0, last_item),
            Change::None | Change::All => {}
            Change::Layout => {
                list.freeze();
                list.set_item_count(to_item(count));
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
                if count > 0 {
                    list.refresh_items(0, last_item);
                }
                list.thaw();
            }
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

fn build_toolbar(frame: &Frame) -> Option<ToolBar> {
    let s = tr();
    let style = ToolBarStyle::Default | ToolBarStyle::Text | ToolBarStyle::Flat;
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

fn build_list(frame: &Frame, model: &Rc<RefCell<Model>>, lang: Lang) -> ListCtrl {
    let s = tr();
    let list = ListCtrl::builder(frame)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::Virtual)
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
    let model = Rc::clone(model);
    list.set_virtual_text_callback(move |row, column| {
        // Painting can happen while the model is being updated (never in practice: updates do
        // not paint), in which case the cell stays blank until the redraw that follows.
        let (Ok(model), Ok(row), Some(column)) = (
            model.try_borrow(),
            usize::try_from(row),
            Column::from_index(column),
        ) else {
            return String::new();
        };
        model.torrents.cell(row, column, lang)
    });
    list
}
