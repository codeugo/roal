//! The announce log of a torrent: a report list of its last announces, newest first, and a
//! Close button. While the dialog is open, the log is read again every second and the list
//! rewritten when it changed.

use std::cell::RefCell;
use std::rc::Rc;

use roal_core::Timestamp;
use roal_core::model::AnnounceRecord;
use wxdragon::prelude::*;

use crate::announce_log::{self, Column};
use crate::i18n::{lang, tr};

use super::window::{to_column, to_item};

/// Dialog margin (device-independent pixels).
const MARGIN: i32 = 12;
/// Height of the list (device-independent pixels); its width is the sum of the columns'.
const LIST_HEIGHT: i32 = 360;
/// How often the log is read again while the dialog is open.
const REFRESH_MS: i32 = 1000;

/// Width of each column (device-independent pixels).
const fn column_width(column: Column) -> i32 {
    match column {
        Column::Time => 150,
        Column::Event => 90,
        Column::Tracker => 210,
        Column::Result => 340,
        Column::Uploaded => 80,
    }
}

/// Shows the announce log of the torrent `name`. `fetch` reads it from the engine; when it
/// cannot (`None`: the torrent is gone, the engine does not answer), the list is left as is.
pub(crate) fn show(
    parent: &Frame,
    name: &str,
    fetch: impl Fn() -> Option<Vec<AnnounceRecord>> + 'static,
) {
    let s = tr();
    let dialog = Dialog::builder(parent, &s.log_title(name))
        .with_style(DialogStyle::DefaultDialogStyle | DialogStyle::ResizeBorder)
        .build();
    let margin = dialog.from_dip_int(MARGIN);
    let list = build_list(dialog);

    let buttons = StdDialogButtonSizerBuilder::new().build();
    let close = Button::builder(&dialog)
        .with_id(ID_CANCEL)
        .with_label(s.close)
        .build();
    close.set_default();
    buttons.add_button(&close);
    buttons.realize();

    let root = BoxSizer::builder(Orientation::Vertical).build();
    root.add(&list, 1, SizerFlag::Expand | SizerFlag::All, margin);
    root.add_sizer(
        &buttons,
        0,
        SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom,
        margin,
    );
    dialog.set_sizer_and_fit(root, true);
    dialog.set_escape_id(ID_CANCEL);
    dialog.centre();

    let shown: RefCell<Option<Vec<AnnounceRecord>>> = RefCell::new(None);
    let refresh = Rc::new(move || {
        let Some(log) = fetch() else {
            return;
        };
        if shown.borrow().as_ref() != Some(&log) {
            fill(list, &log);
            *shown.borrow_mut() = Some(log);
        }
    });
    refresh();
    let timer = Timer::new(&dialog);
    let tick = Rc::clone(&refresh);
    timer.on_tick(move |_| tick());
    timer.start(REFRESH_MS, false);

    dialog.show_modal();
    timer.stop();
    drop(timer);
    dialog.destroy();
}

/// The report list, with its columns.
fn build_list(dialog: Dialog) -> ListCtrl {
    let s = tr();
    let list = ListCtrl::builder(&dialog)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel)
        .build();
    let mut width = 0;
    for (index, column) in Column::ALL.into_iter().enumerate() {
        let format = match column {
            Column::Uploaded => ListColumnFormat::Right,
            Column::Time | Column::Event | Column::Tracker | Column::Result => {
                ListColumnFormat::Left
            }
        };
        let column_width = dialog.from_dip_int(column_width(column));
        list.insert_column(to_item(index), column.title(s), format, column_width);
        width += column_width;
    }
    list.set_min_size(Size::new(width, dialog.from_dip_int(LIST_HEIGHT)));
    list
}

/// Rewrites the list with `log`.
fn fill(list: ListCtrl, log: &[AnnounceRecord]) {
    let (lang, offset) = (lang(), local_utc_offset());
    list.delete_all_items();
    for (row, record) in log.iter().enumerate() {
        let [first, rest @ ..] = announce_log::cells(record, lang, offset);
        let item = i64::from(list.insert_item(to_item(row), &first, None));
        for (index, text) in rest.iter().enumerate() {
            list.set_item_text_by_column(item, to_column(index + 1), text);
        }
    }
}

/// The local time's offset from UTC, now.
fn local_utc_offset() -> i64 {
    let local = DateTime::now();
    let utc = Timestamp::now();
    let date = format!(
        "{:04}-{:02}-{:02}",
        local.year(),
        local.month(),
        local.day()
    );
    let seconds =
        i64::from(local.hour()) * 3600 + i64::from(local.minute()) * 60 + i64::from(local.second());
    announce_log::utc_offset(&date, seconds, utc)
}
