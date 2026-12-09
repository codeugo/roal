//! Stock dialogs: message boxes, the `.torrent` file picker, the About box and notifications.

use std::path::PathBuf;

use wxdragon::prelude::*;

use crate::i18n::tr;

use super::icons;
use super::tray::Tray;

/// An error message box.
pub(crate) fn error(parent: &dyn WxWidget, title: &str, message: &str) {
    MessageDialog::builder(parent, message, title)
        .with_style(MessageDialogStyle::OK | MessageDialogStyle::IconError)
        .build()
        .show_modal();
}

/// A warning message box.
pub(crate) fn warning(parent: &dyn WxWidget, title: &str, message: &str) {
    MessageDialog::builder(parent, message, title)
        .with_style(MessageDialogStyle::OK | MessageDialogStyle::IconWarning)
        .build()
        .show_modal();
}

/// Asks to confirm the removal of the torrents named `names`.
pub(crate) fn confirm_remove(parent: &dyn WxWidget, names: &[&str]) -> bool {
    let s = tr();
    let dialog = MessageDialog::builder(parent, &s.remove_question(names), s.remove_title)
        .with_style(
            MessageDialogStyle::OK | MessageDialogStyle::Cancel | MessageDialogStyle::IconQuestion,
        )
        .build();
    dialog.set_ok_cancel_labels(s.remove_button, s.cancel);
    dialog.show_modal() == ID_OK
}

/// The standard open dialog, filtered on `*.torrent`, several files at once.
pub(crate) fn pick_torrents(parent: &dyn WxWidget) -> Vec<PathBuf> {
    let s = tr();
    let dialog = FileDialog::builder(parent)
        .with_message(s.add_dialog_title)
        .with_wildcard(s.torrent_files)
        .with_style(
            FileDialogStyle::Open | FileDialogStyle::FileMustExist | FileDialogStyle::Multiple,
        )
        .build();
    if dialog.show_modal() == ID_OK {
        dialog.get_paths().into_iter().map(PathBuf::from).collect()
    } else {
        Vec::new()
    }
}

/// The About box: the standard About panel on macOS; elsewhere a plain dialog with the same
/// content (wxWidgets' generic About box would title itself "About Mirage" in English only).
pub(crate) fn about(parent: &Frame, data_dir: &str) {
    let s = tr();
    let description = format!("{}\n\n{}", s.about_description, s.data_dir_line(data_dir));
    if cfg!(target_os = "macos") {
        let mut info = AboutDialogInfo::new();
        info.set_name("Mirage");
        info.set_version(env!("CARGO_PKG_VERSION"));
        info.set_description(&description);
        info.set_copyright(env!("CARGO_PKG_LICENSE"));
        if let Some(icon) = icons::app_icon() {
            info.set_icon(&icon);
        }
        show_about_box(&info, Some(parent));
        return;
    }

    let title = s.menu_about.replace('&', "");
    let dialog = Dialog::builder(parent, &title).build();
    let gap = dialog.from_dip_int(8);
    let margin = dialog.from_dip_int(16);
    let body = BoxSizer::builder(Orientation::Horizontal).build();
    if let Some(icon) = icons::app_icon() {
        let picture = StaticBitmap::new_with_bitmap(&dialog, -1, &icon);
        body.add(&picture, 0, SizerFlag::Right, margin);
    }
    let texts = BoxSizer::builder(Orientation::Vertical).build();
    let name = StaticText::builder(&dialog)
        .with_label(concat!("Mirage ", env!("CARGO_PKG_VERSION")))
        .build();
    let mut font = name.get_font().unwrap_or_default();
    font.make_bold();
    font.set_point_size(font.get_point_size() * 3 / 2);
    name.set_font(&font);
    texts.add(&name, 0, SizerFlag::Bottom, gap);
    for line in [description.as_str(), env!("CARGO_PKG_LICENSE")] {
        let text = StaticText::builder(&dialog).with_label(line).build();
        texts.add(&text, 0, SizerFlag::Top, gap);
    }
    body.add_sizer(&texts, 1, SizerFlag::Expand, 0);

    let buttons = StdDialogButtonSizerBuilder::new().build();
    let ok = Button::builder(&dialog)
        .with_id(ID_OK)
        .with_label(s.ok)
        .build();
    ok.set_default();
    buttons.add_button(&ok);
    buttons.realize();

    let root = BoxSizer::builder(Orientation::Vertical).build();
    root.add_sizer(&body, 1, SizerFlag::Expand | SizerFlag::All, margin);
    root.add_sizer(
        &buttons,
        0,
        SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom,
        margin,
    );
    dialog.set_sizer_and_fit(root, true);
    dialog.set_escape_id(ID_OK);
    dialog.centre();
    dialog.show_modal();
    dialog.destroy();
}

/// A desktop notification, attached to the tray icon when there is one (a balloon on Windows).
/// The returned object must be kept alive while the notification shows.
pub(crate) fn notify(
    parent: &Frame,
    tray: Option<&Tray>,
    title: &str,
    message: &str,
    style: NotificationStyle,
) -> Option<NotificationMessage> {
    let notification = NotificationMessage::builder()
        .with_title(title)
        .with_message(message)
        .with_parent(parent)
        .with_style(style)
        .build()
        .inspect_err(|error| tracing::warn!(?error, "cannot create a notification"))
        .ok()?;
    if let Some(tray) = tray {
        notification.use_taskbar_icon(tray.icon());
    }
    // -1: the platform's default duration.
    notification.show(-1);
    Some(notification)
}
