//! The Settings dialog: native controls in three labelled groups (Seeding, Network,
//! Application), laid out by sizers so that the longer translations never clip, with the platform's
//! OK / Cancel order.

use std::rc::Rc;

use wxdragon::prelude::*;

use crate::clients;
use crate::i18n::{Lang, tr};
use crate::settings::Theme;
use crate::settings_form::{self, Form};

/// Gap between controls (device-independent pixels).
const GAP: i32 = 6;
/// Dialog margin.
const MARGIN: i32 = 12;
/// Minimum width of the proxy field.
const PROXY_WIDTH: i32 = 280;

/// Vertically centred in its row.
const CENTRED: SizerFlag = SizerFlag::AlignCenterVertical;

/// The controls of the Seeding group.
struct Seeding {
    min_rate: SpinCtrl,
    max_rate: SpinCtrl,
    seeds: SpinCtrl,
    client: Choice,
    clients: Vec<String>,
    ratio: SpinCtrlDouble,
    unlimited: CheckBox,
    keep_zero_leechers: CheckBox,
}

/// The controls of the Application group.
struct Application {
    language: Choice,
    languages: Vec<Option<Lang>>,
    theme: Choice,
    launch_at_login: CheckBox,
    start_minimized: CheckBox,
    seed_on_launch: CheckBox,
}

/// Every control of the dialog.
struct Controls {
    seeding: Seeding,
    proxy: TextCtrl,
    application: Application,
}

impl Controls {
    /// The values currently shown.
    fn form(&self) -> Form {
        let seeding = &self.seeding;
        let client = seeding
            .client
            .get_selection()
            .and_then(|index| seeding.clients.get(usize::try_from(index).ok()?))
            .cloned()
            .unwrap_or_default();
        let application = &self.application;
        let language = application
            .language
            .get_selection()
            .and_then(|index| application.languages.get(usize::try_from(index).ok()?))
            .copied()
            .flatten();
        let theme = application
            .theme
            .get_selection()
            .and_then(|index| Theme::ALL.get(usize::try_from(index).ok()?))
            .copied()
            .unwrap_or_default();
        Form {
            min_rate: seeding.min_rate.value(),
            max_rate: seeding.max_rate.value(),
            seeds: seeding.seeds.value(),
            client,
            ratio: seeding.ratio.get_value(),
            unlimited: seeding.unlimited.is_checked(),
            keep_zero_leechers: seeding.keep_zero_leechers.is_checked(),
            proxy: self.proxy.get_value(),
            launch_at_login: application.launch_at_login.is_checked(),
            start_minimized: application.start_minimized.is_checked(),
            seed_on_launch: application.seed_on_launch.is_checked(),
            language,
            theme,
        }
    }
}

/// Shows the dialog for `form`. On OK, `apply` receives the edited form; returning an error
/// `(title, message)` shows it and keeps the dialog open. Returns whether the settings were
/// applied.
pub(crate) fn show(
    parent: &Frame,
    form: &Form,
    available_clients: &[String],
    apply: impl Fn(&Form) -> Result<(), (String, String)> + 'static,
) -> bool {
    let s = tr();
    let dialog = Dialog::builder(parent, s.settings_title).build();
    let gap = dialog.from_dip_int(GAP);
    let margin = dialog.from_dip_int(MARGIN);

    let (
        Some((seeding_sizer, seeding)),
        Some((network_sizer, proxy)),
        Some((application_sizer, application)),
    ) = (
        seeding_group(dialog, form, available_clients, gap),
        network_group(dialog, form, gap),
        application_group(dialog, form, gap),
    )
    else {
        tracing::error!("cannot create the settings dialog");
        dialog.destroy();
        return false;
    };

    // Buttons, in the platform order.
    let buttons = StdDialogButtonSizerBuilder::new().build();
    let ok = Button::builder(&dialog)
        .with_id(ID_OK)
        .with_label(s.ok)
        .build();
    let cancel = Button::builder(&dialog)
        .with_id(ID_CANCEL)
        .with_label(s.cancel)
        .build();
    ok.set_default();
    buttons.add_button(&ok);
    buttons.add_button(&cancel);
    buttons.realize();

    let root = BoxSizer::builder(Orientation::Vertical).build();
    let group_flags = SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Top;
    root.add_sizer(&seeding_sizer, 0, group_flags, margin);
    root.add_sizer(&network_sizer, 0, group_flags, margin);
    root.add_sizer(&application_sizer, 0, group_flags, margin);
    root.add_sizer(&buttons, 0, SizerFlag::Expand | SizerFlag::All, margin);
    dialog.set_sizer_and_fit(root, true);
    dialog.set_affirmative_id(ID_OK);
    dialog.set_escape_id(ID_CANCEL);
    dialog.centre();

    let controls = Rc::new(Controls {
        seeding,
        proxy,
        application,
    });
    ok.on_click(move |event| {
        // Handled here: the default handler would close the dialog whatever happens.
        event.event.skip(false);
        match apply(&controls.form()) {
            Ok(()) => dialog.end_modal(ID_OK),
            Err((title, message)) => super::dialogs::error(&dialog, &title, &message),
        }
    });

    let applied = dialog.show_modal() == ID_OK;
    dialog.destroy();
    applied
}

/// Rates, seeds, client, ratio target, zero-leecher torrents.
fn seeding_group(
    dialog: Dialog,
    form: &Form,
    available_clients: &[String],
    gap: i32,
) -> Option<(StaticBoxSizer, Seeding)> {
    let s = tr();
    let group =
        StaticBoxSizerBuilder::new_with_label(Orientation::Vertical, &dialog, s.group_seeding)
            .build();
    let parent = group.get_static_box()?;
    let grid = FlexGridSizer::builder(0, 2)
        .with_vgap(gap)
        .with_hgap(gap * 2)
        .build();
    grid.add_growable_col(1, 1);

    let min_rate = rate_row(parent, &grid, s.min_rate, form.min_rate, gap);
    let max_rate = rate_row(parent, &grid, s.max_rate, form.max_rate, gap);

    grid.add(&label(parent, s.simultaneous_seeds), 0, CENTRED, 0);
    let seeds = SpinCtrl::builder(&parent)
        .with_range(1, settings_form::MAX_SEEDS)
        .with_initial_value(form.seeds)
        .build();
    grid.add(&seeds, 0, CENTRED, 0);

    grid.add(&label(parent, s.client), 0, CENTRED, 0);
    let clients = settings_form::client_choices(available_clients, &form.client);
    let client = Choice::builder(&parent)
        .with_choices(
            clients
                .iter()
                .map(|c| clients::label(c).to_owned())
                .collect(),
        )
        .build();
    if let Some(index) = clients.iter().position(|c| *c == form.client) {
        client.set_selection(u32::try_from(index).unwrap_or_default());
    }
    grid.add(&client, 1, SizerFlag::Expand | CENTRED, 0);

    grid.add(&label(parent, s.ratio_target), 0, CENTRED, 0);
    let ratio_row = BoxSizer::builder(Orientation::Horizontal).build();
    let ratio = SpinCtrlDouble::builder(&parent)
        .with_range(settings_form::MIN_RATIO, settings_form::MAX_RATIO)
        .with_initial_value(form.ratio)
        .with_increment(0.1)
        .build();
    ratio.set_digits(2);
    ratio.enable(!form.unlimited);
    let unlimited = CheckBox::builder(&parent)
        .with_label(s.ratio_unlimited)
        .with_value(form.unlimited)
        .build();
    unlimited.on_toggled(move |event| ratio.enable(!event.is_checked()));
    ratio_row.add(&ratio, 0, CENTRED, 0);
    ratio_row.add(&unlimited, 0, CENTRED | SizerFlag::Left, gap * 2);
    grid.add_sizer(&ratio_row, 0, CENTRED, 0);

    group.add_sizer(&grid, 0, SizerFlag::Expand | SizerFlag::All, gap);
    let keep_zero_leechers = CheckBox::builder(&parent)
        .with_label(s.keep_zero_leechers)
        .with_value(form.keep_zero_leechers)
        .build();
    group.add(
        &keep_zero_leechers,
        0,
        SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom,
        gap,
    );
    Some((
        group,
        Seeding {
            min_rate,
            max_rate,
            seeds,
            client,
            clients,
            ratio,
            unlimited,
            keep_zero_leechers,
        },
    ))
}

/// The proxy URL, with a hint below.
fn network_group(dialog: Dialog, form: &Form, gap: i32) -> Option<(StaticBoxSizer, TextCtrl)> {
    let s = tr();
    let group =
        StaticBoxSizerBuilder::new_with_label(Orientation::Vertical, &dialog, s.group_network)
            .build();
    let parent = group.get_static_box()?;
    let grid = FlexGridSizer::builder(0, 2)
        .with_vgap(gap / 2)
        .with_hgap(gap * 2)
        .build();
    grid.add_growable_col(1, 1);
    grid.add(&label(parent, s.proxy), 0, CENTRED, 0);
    let proxy = TextCtrl::builder(&parent).with_value(&form.proxy).build();
    proxy.set_min_size(Size::new(dialog.from_dip_int(PROXY_WIDTH), -1));
    grid.add(&proxy, 1, SizerFlag::Expand | CENTRED, 0);
    hint_row(parent, &grid, s.proxy_hint);
    group.add_sizer(&grid, 0, SizerFlag::Expand | SizerFlag::All, gap);
    Some((group, proxy))
}

/// The UI language and the theme, with a hint below (they apply at the next start), and the
/// desktop options.
fn application_group(
    dialog: Dialog,
    form: &Form,
    gap: i32,
) -> Option<(StaticBoxSizer, Application)> {
    let s = tr();
    let group =
        StaticBoxSizerBuilder::new_with_label(Orientation::Vertical, &dialog, s.group_application)
            .build();
    let parent = group.get_static_box()?;
    let grid = FlexGridSizer::builder(0, 2)
        .with_vgap(gap / 2)
        .with_hgap(gap * 2)
        .build();
    grid.add(&label(parent, s.language), 0, CENTRED, 0);
    let languages = settings_form::language_choices();
    let language = Choice::builder(&parent)
        .with_choices(
            languages
                .iter()
                .map(|&choice| settings_form::language_label(choice, s).to_owned())
                .collect(),
        )
        .build();
    if let Some(index) = languages.iter().position(|&choice| choice == form.language) {
        language.set_selection(u32::try_from(index).unwrap_or_default());
    }
    grid.add(&language, 0, CENTRED, 0);
    // As far from the language as the rows of the Seeding group are from each other.
    let spaced = CENTRED | SizerFlag::Top;
    grid.add(&label(parent, s.theme), 0, spaced, gap / 2);
    let theme = Choice::builder(&parent)
        .with_choices(
            Theme::ALL
                .iter()
                .map(|&theme| settings_form::theme_label(theme, s).to_owned())
                .collect(),
        )
        .build();
    if let Some(index) = Theme::ALL.iter().position(|&theme| theme == form.theme) {
        theme.set_selection(u32::try_from(index).unwrap_or_default());
    }
    grid.add(&theme, 0, spaced, gap / 2);
    hint_row(parent, &grid, s.restart_hint);
    group.add_sizer(&grid, 0, SizerFlag::Expand | SizerFlag::All, gap);

    let check = |text: &str, value: bool| {
        let check = CheckBox::builder(&parent)
            .with_label(text)
            .with_value(value)
            .build();
        group.add(&check, 0, SizerFlag::All, gap);
        check
    };
    let application = Application {
        language,
        languages,
        theme,
        launch_at_login: check(s.launch_at_login, form.launch_at_login),
        start_minimized: check(s.start_minimized, form.start_minimized),
        seed_on_launch: check(s.seed_on_launch, form.seed_on_launch),
    };
    Some((group, application))
}

/// A label for a form row.
fn label(parent: StaticBox, text: &str) -> StaticText {
    StaticText::builder(&parent).with_label(text).build()
}

/// A hint in grey under the control of the row above.
fn hint_row(parent: StaticBox, grid: &FlexGridSizer, text: &str) {
    // An empty first cell (a zero-sized spacer is not added at all).
    grid.add_spacer(1);
    let hint = label(parent, text);
    hint.set_foreground_color(SystemSettings::get_colour(SystemColour::GrayText));
    grid.add(&hint, 0, CENTRED, 0);
}

/// A rate row: label, spin control and unit.
fn rate_row(parent: StaticBox, grid: &FlexGridSizer, text: &str, value: i32, gap: i32) -> SpinCtrl {
    grid.add(&label(parent, text), 0, CENTRED, 0);
    let row = BoxSizer::builder(Orientation::Horizontal).build();
    let spin = SpinCtrl::builder(&parent)
        .with_range(0, settings_form::MAX_RATE)
        .with_initial_value(value)
        .build();
    row.add(&spin, 0, CENTRED, 0);
    row.add(
        &label(parent, tr().rate_unit),
        0,
        CENTRED | SizerFlag::Left,
        gap,
    );
    grid.add_sizer(&row, 0, CENTRED, 0);
    spin
}
