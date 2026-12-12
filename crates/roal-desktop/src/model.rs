//! The UI-side model: the engine state reduced to what the window shows, kept up to date from a
//! [`Snapshot`] and the engine [`Event`]s.
//!
//! [`TorrentList`] holds the rows of the list in display order (sorted), as the list control
//! shows them. Every update reports a [`Change`]
//! telling the window the least it has to redraw: a few rows (a statistics tick), every row in
//! place (seeding started or stopped), or the layout (rows added, removed or reordered). Nothing
//! here touches wxWidgets, so it is unit-tested.

use std::cmp::Ordering;
use std::collections::HashMap;

use roal_core::model::{ClientInfo, Event, NoticeLevel, Snapshot, Torrent, TorrentStats};
use roal_core::{Config, InfoHash};

use crate::format;
use crate::i18n::{Lang, strings};

/// The columns of the list, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Column {
    /// Torrent name.
    #[default]
    Name,
    /// Seeding / Queued / Stopped / last announce error.
    Status,
    /// Current upload speed.
    Speed,
    /// Uploaded this session.
    Uploaded,
    /// Seeders / leechers.
    Peers,
}

impl Column {
    /// Every column, in display order.
    pub(crate) const ALL: [Self; 5] = [
        Self::Name,
        Self::Status,
        Self::Speed,
        Self::Uploaded,
        Self::Peers,
    ];

    /// The column at a list position.
    pub(crate) fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    /// Stable identifier, stored in `desktop.json`.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Status => "status",
            Self::Speed => "speed",
            Self::Uploaded => "uploaded",
            Self::Peers => "peers",
        }
    }

    /// The column with identifier `key`.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.key() == key)
    }

    /// Numbers are right-aligned.
    pub(crate) const fn is_numeric(self) -> bool {
        matches!(self, Self::Speed | Self::Uploaded | Self::Peers)
    }
}

/// Sort order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sort {
    /// Sorted column.
    pub(crate) column: Column,
    /// Largest / last first.
    pub(crate) descending: bool,
}

impl Sort {
    /// The order after a click on the header of `column`: the same column flips its direction;
    /// another column starts ascending for text and descending for numbers (biggest first).
    pub(crate) fn clicked(self, column: Column) -> Self {
        if column == self.column {
            Self {
                column,
                descending: !self.descending,
            }
        } else {
            Self {
                column,
                descending: column.is_numeric(),
            }
        }
    }
}

/// What a torrent row shows in its status column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status<'a> {
    /// Announcing, last announce fine (or none yet).
    Seeding,
    /// The last announce failed: its error.
    Failed(&'a str),
    /// Waiting for a free seeding slot.
    Queued,
    /// Paused by the user (whether seeding runs or not).
    Paused,
    /// Seeding is stopped.
    Stopped,
}

impl Status<'_> {
    const fn rank(self) -> u8 {
        match self {
            Self::Seeding => 0,
            Self::Failed(_) => 1,
            Self::Queued => 2,
            Self::Paused => 3,
            Self::Stopped => 4,
        }
    }

    /// The cell text in `lang`.
    pub(crate) fn text(self, lang: Lang) -> String {
        let s = strings(lang);
        match self {
            Self::Seeding => s.status_seeding.to_owned(),
            Self::Failed(error) => error.to_owned(),
            Self::Queued => s.status_queued.to_owned(),
            Self::Paused => s.status_paused.to_owned(),
            Self::Stopped => s.status_stopped.to_owned(),
        }
    }
}

/// The status dot at the left of a torrent name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dot {
    /// Announcing fine: green.
    Seeding,
    /// Anything else (stopped, queued, paused, last announce failed): grey.
    Idle,
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// Identity.
    pub(crate) info_hash: InfoHash,
    /// Display name.
    pub(crate) name: String,
    /// `name` lower-cased, for sorting.
    sort_name: String,
    /// Announcing in the current session.
    pub(crate) active: bool,
    /// Paused by the user.
    pub(crate) paused: bool,
    /// Bytes per second.
    pub(crate) speed: u64,
    /// Bytes this session.
    pub(crate) uploaded: u64,
    /// From the last successful announce.
    pub(crate) seeders: Option<u32>,
    /// From the last successful announce.
    pub(crate) leechers: Option<u32>,
    /// Error of the last announce when it failed.
    pub(crate) error: Option<String>,
}

impl Row {
    /// The row of a torrent.
    pub(crate) fn from_torrent(torrent: &Torrent) -> Self {
        let error = torrent
            .last_announce
            .as_ref()
            .filter(|announce| !announce.ok)
            .map(|announce| {
                announce
                    .error
                    .clone()
                    .unwrap_or_else(|| "announce failed".to_owned())
            });
        Self {
            info_hash: torrent.info_hash,
            sort_name: torrent.name.to_lowercase(),
            name: torrent.name.clone(),
            active: torrent.active,
            paused: torrent.paused,
            speed: torrent.speed.get(),
            uploaded: torrent.uploaded,
            seeders: torrent.seeders,
            leechers: torrent.leechers,
            error,
        }
    }

    /// The status shown for this row when the engine is (or is not) `seeding`.
    pub(crate) fn status(&self, seeding: bool) -> Status<'_> {
        match (self.paused, seeding, self.active, &self.error) {
            (true, ..) => Status::Paused,
            (false, false, ..) => Status::Stopped,
            (false, true, true, Some(error)) => Status::Failed(error),
            (false, true, true, None) => Status::Seeding,
            (false, true, false, _) => Status::Queued,
        }
    }

    /// The status dot shown for this row when the engine is (or is not) `seeding`.
    pub(crate) fn dot(&self, seeding: bool) -> Dot {
        match self.status(seeding) {
            Status::Seeding => Dot::Seeding,
            Status::Failed(_) | Status::Queued | Status::Paused | Status::Stopped => Dot::Idle,
        }
    }

    /// The text of a cell.
    pub(crate) fn cell(&self, column: Column, seeding: bool, lang: Lang) -> String {
        match column {
            Column::Name => self.name.clone(),
            Column::Status => self.status(seeding).text(lang),
            Column::Speed if self.active => format::speed(self.speed, lang),
            Column::Speed => String::new(),
            Column::Uploaded => format::size(self.uploaded, lang),
            Column::Peers => format::peers(self.seeders, self.leechers),
        }
    }
}

/// What the list control must redraw after an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// Nothing visible changed.
    None,
    /// These rows changed in place (indices in display order).
    Rows(Vec<usize>),
    /// Every row may have changed in place; the order and count did not.
    All,
    /// Rows were added, removed or reordered: reset the item count, keep the selection by
    /// identity, redraw.
    Layout,
}

impl Change {
    /// The combination of two successive changes.
    #[must_use]
    pub(crate) fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Layout, _) | (_, Self::Layout) => Self::Layout,
            (Self::All, _) | (_, Self::All) => Self::All,
            (Self::None, other) | (other, Self::None) => other,
            (Self::Rows(mut a), Self::Rows(b)) => {
                a.extend(b);
                a.sort_unstable();
                a.dedup();
                Self::Rows(a)
            }
        }
    }
}

/// The rows of the list, sorted.
#[derive(Debug, Default)]
pub(crate) struct TorrentList {
    rows: Vec<Row>,
    index: HashMap<InfoHash, usize>,
    sort: Sort,
    seeding: bool,
}

impl TorrentList {
    /// An empty list sorted by `sort`.
    pub(crate) fn new(sort: Sort) -> Self {
        Self {
            sort,
            ..Self::default()
        }
    }

    /// Number of rows.
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    /// The row at a display index.
    pub(crate) fn get(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    /// The display index of a torrent.
    pub(crate) fn position(&self, info_hash: &InfoHash) -> Option<usize> {
        self.index.get(info_hash).copied()
    }

    /// The current sort order.
    pub(crate) fn sort(&self) -> Sort {
        self.sort
    }

    /// The text of a cell (empty for an index out of range).
    pub(crate) fn cell(&self, index: usize, column: Column, lang: Lang) -> String {
        self.rows
            .get(index)
            .map(|row| row.cell(column, self.seeding, lang))
            .unwrap_or_default()
    }

    /// The status dot of a row (idle for an index out of range).
    pub(crate) fn dot(&self, index: usize) -> Dot {
        self.rows
            .get(index)
            .map_or(Dot::Idle, |row| row.dot(self.seeding))
    }

    /// Replaces every row.
    pub(crate) fn reset(&mut self, torrents: &[Torrent], seeding: bool) -> Change {
        self.seeding = seeding;
        self.rows = torrents.iter().map(Row::from_torrent).collect();
        self.sort_rows();
        Change::Layout
    }

    /// Seeding started or stopped.
    pub(crate) fn set_seeding(&mut self, seeding: bool) -> Change {
        if self.seeding == seeding {
            return Change::None;
        }
        self.seeding = seeding;
        if !seeding {
            for row in &mut self.rows {
                row.active = false;
                row.speed = 0;
            }
        }
        self.after_values_changed(Change::All)
    }

    /// Changes the sort order.
    pub(crate) fn set_sort(&mut self, sort: Sort) -> Change {
        if sort == self.sort {
            return Change::None;
        }
        self.sort = sort;
        if self.is_sorted() {
            Change::None
        } else {
            self.sort_rows();
            Change::Layout
        }
    }

    /// A torrent was added or updated.
    pub(crate) fn upsert(&mut self, torrent: &Torrent) -> Change {
        let row = Row::from_torrent(torrent);
        match self.position(&torrent.info_hash) {
            Some(index) if self.rows[index] == row => Change::None,
            Some(index) => {
                self.rows[index] = row;
                self.after_values_changed(Change::Rows(vec![index]))
            }
            None => {
                self.rows.push(row);
                self.sort_rows();
                Change::Layout
            }
        }
    }

    /// A torrent left the list.
    pub(crate) fn remove(&mut self, info_hash: &InfoHash) -> Change {
        match self.position(info_hash) {
            Some(index) => {
                self.rows.remove(index);
                self.rebuild_index();
                Change::Layout
            }
            None => Change::None,
        }
    }

    /// A statistics tick: speeds and upload counters of the active torrents. Torrents absent
    /// from `stats` are inactive (speed 0).
    pub(crate) fn apply_stats(&mut self, stats: &[TorrentStats]) -> Change {
        let by_hash: HashMap<&InfoHash, &TorrentStats> =
            stats.iter().map(|s| (&s.info_hash, s)).collect();
        let mut changed = Vec::new();
        for (index, row) in self.rows.iter_mut().enumerate() {
            let (speed, uploaded) = match by_hash.get(&row.info_hash) {
                Some(stat) => (stat.speed.get(), stat.uploaded),
                None => (0, row.uploaded),
            };
            if row.speed != speed || row.uploaded != uploaded {
                row.speed = speed;
                row.uploaded = uploaded;
                changed.push(index);
            }
        }
        if changed.is_empty() {
            Change::None
        } else {
            self.after_values_changed(Change::Rows(changed))
        }
    }

    /// Values changed in place: re-sort if they broke the order (then the layout changed).
    fn after_values_changed(&mut self, change: Change) -> Change {
        if self.is_sorted() {
            change
        } else {
            self.sort_rows();
            Change::Layout
        }
    }

    fn is_sorted(&self) -> bool {
        let (sort, seeding) = (self.sort, self.seeding);
        self.rows
            .is_sorted_by(|a, b| compare(a, b, sort, seeding) != Ordering::Greater)
    }

    fn sort_rows(&mut self) {
        let (sort, seeding) = (self.sort, self.seeding);
        self.rows.sort_by(|a, b| compare(a, b, sort, seeding));
        self.rebuild_index();
    }

    fn rebuild_index(&mut self) {
        self.index = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| (row.info_hash, i))
            .collect();
    }
}

/// Total order of two rows: the sorted column, then the name, then the info hash (so equal
/// values never swap places between refreshes).
fn compare(a: &Row, b: &Row, sort: Sort, seeding: bool) -> Ordering {
    let primary = match sort.column {
        Column::Name => Ordering::Equal,
        Column::Status => a
            .status(seeding)
            .rank()
            .cmp(&b.status(seeding).rank())
            .then_with(|| a.error.cmp(&b.error)),
        Column::Speed => a.speed.cmp(&b.speed),
        Column::Uploaded => a.uploaded.cmp(&b.uploaded),
        Column::Peers => a.seeders.cmp(&b.seeders).then(a.leechers.cmp(&b.leechers)),
    };
    let ordering = primary
        .then_with(|| a.sort_name.cmp(&b.sort_name))
        .then_with(|| a.info_hash.as_bytes().cmp(b.info_hash.as_bytes()));
    if sort.descending {
        ordering.reverse()
    } else {
        ordering
    }
}

/// Everything the window shows besides the list: status bar, toolbar state, tray, settings.
#[derive(Debug, Default)]
pub(crate) struct Summary {
    /// Seeding session running.
    pub(crate) seeding: bool,
    /// The emulated client while seeding.
    pub(crate) client: Option<ClientInfo>,
    /// A configuration change waits for the next start.
    pub(crate) restart_required: bool,
    /// The configuration in force.
    pub(crate) config: Option<Config>,
    /// Client profiles that can be chosen.
    pub(crate) available_clients: Vec<String>,
    /// Global upload speed, bytes per second.
    pub(crate) global_speed: u64,
    /// Uploaded this session, bytes.
    pub(crate) total_uploaded: u64,
}

/// What an update changed, for the window to redraw.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Effects {
    /// The list.
    pub(crate) list: Change,
    /// The status bar, toolbar and tray.
    pub(crate) summary: bool,
    /// A user-facing message from the engine.
    pub(crate) notice: Option<(NoticeLevel, String)>,
}

/// The whole UI model.
#[derive(Debug, Default)]
pub(crate) struct Model {
    /// Status bar & co.
    pub(crate) summary: Summary,
    /// The list.
    pub(crate) torrents: TorrentList,
}

impl Model {
    /// An empty model whose list is sorted by `sort`.
    pub(crate) fn new(sort: Sort) -> Self {
        Self {
            summary: Summary::default(),
            torrents: TorrentList::new(sort),
        }
    }

    /// Replaces everything with a snapshot.
    pub(crate) fn reset(&mut self, snapshot: &Snapshot) -> Effects {
        self.summary = Summary {
            seeding: snapshot.seeding,
            client: snapshot.client.clone(),
            restart_required: snapshot.restart_required,
            config: Some(snapshot.config.clone()),
            available_clients: snapshot.available_clients.clone(),
            global_speed: snapshot.global_speed.get(),
            total_uploaded: snapshot.total_uploaded,
        };
        Effects {
            list: self.torrents.reset(&snapshot.torrents, snapshot.seeding),
            summary: true,
            notice: None,
        }
    }

    /// Applies an engine event.
    pub(crate) fn apply(&mut self, event: &Event) -> Effects {
        let mut effects = Effects {
            list: Change::None,
            summary: false,
            notice: None,
        };
        match event {
            Event::SeedingStarted { client } => {
                self.summary.seeding = true;
                self.summary.client = Some(client.clone());
                self.summary.restart_required = false;
                effects.list = self.torrents.set_seeding(true);
                effects.summary = true;
            }
            Event::SeedingStopped => {
                self.summary.seeding = false;
                self.summary.client = None;
                self.summary.global_speed = 0;
                self.summary.restart_required = false;
                effects.list = self.torrents.set_seeding(false);
                effects.summary = true;
            }
            Event::ConfigChanged {
                config,
                restart_required,
            } => {
                self.summary.config = Some(config.clone());
                self.summary.restart_required = *restart_required;
                effects.summary = true;
            }
            Event::ClientsChanged { available_clients } => {
                self.summary.available_clients.clone_from(available_clients);
            }
            Event::TorrentAdded { torrent } | Event::TorrentUpdated { torrent } => {
                effects.list = self.torrents.upsert(torrent);
                effects.summary = matches!(event, Event::TorrentAdded { .. });
            }
            Event::TorrentRemoved { info_hash, .. } => {
                effects.list = self.torrents.remove(info_hash);
                effects.summary = true;
            }
            Event::Stats {
                global_speed,
                total_uploaded,
                torrents,
            } => {
                effects.summary = self.summary.global_speed != global_speed.get()
                    || self.summary.total_uploaded != *total_uploaded;
                self.summary.global_speed = global_speed.get();
                self.summary.total_uploaded = *total_uploaded;
                effects.list = self.torrents.apply_stats(torrents);
            }
            Event::Notice { level, message } => {
                effects.notice = Some((*level, message.clone()));
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roal_core::model::{AnnounceEvent, LastAnnounce, RemovalReason};
    use roal_core::{BytesPerSecond, Timestamp};

    fn hash(n: u8) -> InfoHash {
        InfoHash::new([n; 20])
    }

    fn torrent(n: u8, name: &str) -> Torrent {
        Torrent {
            info_hash: hash(n),
            name: name.to_owned(),
            size: 1000,
            active: false,
            paused: false,
            speed: BytesPerSecond::ZERO,
            uploaded: 0,
            seeders: None,
            leechers: None,
            tracker: None,
            interval: None,
            last_announce: None,
            next_announce_at: None,
            consecutive_failures: 0,
        }
    }

    fn active(n: u8, name: &str, speed: u64) -> Torrent {
        Torrent {
            active: true,
            speed: BytesPerSecond(speed),
            ..torrent(n, name)
        }
    }

    fn stat(n: u8, speed: u64, uploaded: u64) -> TorrentStats {
        TorrentStats {
            info_hash: hash(n),
            speed: BytesPerSecond(speed),
            uploaded,
        }
    }

    fn names(list: &TorrentList) -> Vec<&str> {
        (0..list.len())
            .map(|i| list.get(i).map_or("", |r| r.name.as_str()))
            .collect()
    }

    fn snapshot(torrents: Vec<Torrent>, seeding: bool) -> Snapshot {
        Snapshot {
            version: "0.1.0".into(),
            seeding,
            restart_required: false,
            client: None,
            config: Config::default_with_client("qbittorrent-5.0.0.client"),
            available_clients: vec!["qbittorrent-5.0.0.client".into()],
            global_speed: BytesPerSecond::ZERO,
            total_uploaded: 0,
            torrents,
        }
    }

    #[test]
    fn reset_sorts_by_name_case_insensitively() {
        let mut list = TorrentList::new(Sort::default());
        let change = list.reset(
            &[torrent(1, "beta"), torrent(2, "Alpha"), torrent(3, "gamma")],
            false,
        );
        assert_eq!(change, Change::Layout);
        assert_eq!(names(&list), ["Alpha", "beta", "gamma"]);
        assert_eq!(list.position(&hash(3)), Some(2));
    }

    #[test]
    fn stats_update_only_changed_rows_while_the_order_holds() {
        let mut list = TorrentList::new(Sort::default());
        list.reset(
            &[active(1, "a", 10), active(2, "b", 20), active(3, "c", 0)],
            true,
        );
        let change = list.apply_stats(&[stat(1, 10, 0), stat(2, 25, 100), stat(3, 0, 0)]);
        assert_eq!(change, Change::Rows(vec![1]));
        assert_eq!(list.cell(1, Column::Uploaded, Lang::En), "100 B");
        assert_eq!(list.cell(1, Column::Speed, Lang::En), "25 B/s");
        assert_eq!(
            list.apply_stats(&[stat(1, 10, 0), stat(2, 25, 100)]),
            Change::None
        );
    }

    #[test]
    fn stats_reorder_a_list_sorted_by_speed() {
        let mut list = TorrentList::new(Sort {
            column: Column::Speed,
            descending: true,
        });
        list.reset(&[active(1, "a", 10), active(2, "b", 20)], true);
        assert_eq!(names(&list), ["b", "a"]);
        assert_eq!(
            list.apply_stats(&[stat(1, 30, 0), stat(2, 20, 0)]),
            Change::Layout
        );
        assert_eq!(names(&list), ["a", "b"]);
        assert_eq!(list.position(&hash(1)), Some(0));
    }

    #[test]
    fn upsert_and_remove() {
        let mut list = TorrentList::new(Sort::default());
        list.reset(&[torrent(1, "b")], true);
        assert_eq!(list.upsert(&torrent(2, "a")), Change::Layout);
        assert_eq!(names(&list), ["a", "b"]);
        assert_eq!(list.upsert(&torrent(2, "a")), Change::None);
        let mut seeded = active(1, "b", 5);
        seeded.seeders = Some(3);
        seeded.leechers = Some(1);
        assert_eq!(list.upsert(&seeded), Change::Rows(vec![1]));
        assert_eq!(list.cell(1, Column::Peers, Lang::En), "3 / 1");
        assert_eq!(list.remove(&hash(2)), Change::Layout);
        assert_eq!(list.position(&hash(1)), Some(0));
        assert_eq!(list.remove(&hash(9)), Change::None);
        assert_eq!(list.cell(5, Column::Name, Lang::En), "");
    }

    #[test]
    fn statuses() {
        let mut failing = active(1, "a", 0);
        failing.last_announce = Some(LastAnnounce {
            at: Timestamp::from_unix_seconds(0),
            event: AnnounceEvent::Started,
            ok: false,
            error: Some("tracker unreachable".into()),
        });
        let mut list = TorrentList::new(Sort::default());
        list.reset(&[failing, active(2, "b", 1), torrent(3, "c")], true);
        assert_eq!(
            list.cell(0, Column::Status, Lang::En),
            "tracker unreachable"
        );
        assert_eq!(list.cell(1, Column::Status, Lang::En), "Seeding");
        assert_eq!(list.cell(2, Column::Status, Lang::Fr), "En attente");
        assert_eq!(list.cell(2, Column::Speed, Lang::En), "");
        let mut paused = torrent(3, "c");
        paused.paused = true;
        assert_eq!(list.upsert(&paused), Change::Rows(vec![2]));
        assert_eq!(list.cell(2, Column::Status, Lang::En), "Paused");
        assert_eq!(list.set_seeding(false), Change::All);
        assert_eq!(list.cell(0, Column::Status, Lang::En), "Stopped");
        assert_eq!(list.cell(1, Column::Speed, Lang::En), "");
        assert_eq!(list.cell(2, Column::Status, Lang::Fr), "En pause");
        assert_eq!(list.set_seeding(false), Change::None);
    }

    #[test]
    fn only_rows_announcing_fine_get_the_green_dot() {
        let mut failing = active(1, "a", 0);
        failing.last_announce = Some(LastAnnounce {
            at: Timestamp::from_unix_seconds(0),
            event: AnnounceEvent::Started,
            ok: false,
            error: Some("tracker unreachable".into()),
        });
        let mut paused = torrent(4, "d");
        paused.paused = true;
        let mut list = TorrentList::new(Sort::default());
        list.reset(&[failing, active(2, "b", 0), torrent(3, "c"), paused], true);
        // Failed, seeding (even at 0 B/s), queued, paused.
        assert_eq!(list.dot(0), Dot::Idle);
        assert_eq!(list.dot(1), Dot::Seeding);
        assert_eq!(list.dot(2), Dot::Idle);
        assert_eq!(list.dot(3), Dot::Idle);
        assert_eq!(list.dot(9), Dot::Idle);
        list.set_seeding(false);
        assert_eq!(list.dot(1), Dot::Idle);
    }

    #[test]
    fn sorting_by_status_and_peers() {
        let mut list = TorrentList::new(Sort::default());
        let mut many = active(1, "z", 0);
        many.seeders = Some(50);
        let mut few = active(2, "y", 0);
        few.seeders = Some(5);
        list.reset(&[torrent(3, "a"), many, few], true);
        assert_eq!(
            list.set_sort(Sort {
                column: Column::Status,
                descending: false
            }),
            Change::Layout
        );
        assert_eq!(names(&list), ["y", "z", "a"]);
        list.set_sort(Sort {
            column: Column::Peers,
            descending: true,
        });
        assert_eq!(names(&list), ["z", "y", "a"]);
        assert_eq!(
            list.set_sort(Sort {
                column: Column::Peers,
                descending: true
            }),
            Change::None
        );
    }

    #[test]
    fn header_clicks() {
        let by_name = Sort::default();
        assert_eq!(
            by_name.clicked(Column::Name),
            Sort {
                column: Column::Name,
                descending: true
            }
        );
        assert_eq!(
            by_name.clicked(Column::Speed),
            Sort {
                column: Column::Speed,
                descending: true
            }
        );
        assert_eq!(
            by_name.clicked(Column::Status),
            Sort {
                column: Column::Status,
                descending: false
            }
        );
        assert_eq!(Column::from_index(4), Some(Column::Peers));
        assert_eq!(Column::from_index(5), None);
        assert_eq!(Column::from_index(-1), None);
        for column in Column::ALL {
            assert_eq!(Column::from_key(column.key()), Some(column));
        }
    }

    #[test]
    fn changes_merge() {
        assert_eq!(
            Change::None.merge(Change::Rows(vec![2])),
            Change::Rows(vec![2])
        );
        assert_eq!(
            Change::Rows(vec![3, 1]).merge(Change::Rows(vec![1, 2])),
            Change::Rows(vec![1, 2, 3])
        );
        assert_eq!(Change::Rows(vec![1]).merge(Change::All), Change::All);
        assert_eq!(Change::All.merge(Change::Layout), Change::Layout);
    }

    #[test]
    fn events_reduce_into_the_model() {
        let mut model = Model::new(Sort::default());
        let effects = model.reset(&snapshot(vec![torrent(1, "a")], false));
        assert_eq!(effects.list, Change::Layout);
        assert!(effects.summary);

        let started = model.apply(&Event::SeedingStarted {
            client: ClientInfo {
                file: "qbittorrent-5.0.0.client".into(),
                user_agent: "qBittorrent/5.0.0".into(),
            },
        });
        assert_eq!(started.list, Change::All);
        assert!(model.summary.seeding);
        assert_eq!(
            model.summary.client.as_ref().map(|c| c.user_agent.as_str()),
            Some("qBittorrent/5.0.0")
        );

        let stats = model.apply(&Event::Stats {
            global_speed: BytesPerSecond(1000),
            total_uploaded: 5000,
            torrents: vec![stat(1, 1000, 5000)],
        });
        assert_eq!(stats.list, Change::Rows(vec![0]));
        assert!(stats.summary);
        assert_eq!(model.summary.total_uploaded, 5000);

        let added = model.apply(&Event::TorrentAdded {
            torrent: torrent(2, "b"),
        });
        assert_eq!(added.list, Change::Layout);
        assert_eq!(model.torrents.len(), 2);

        let removed = model.apply(&Event::TorrentRemoved {
            info_hash: hash(2),
            name: "b".into(),
            reason: RemovalReason::Deleted,
        });
        assert_eq!(removed.list, Change::Layout);

        let config = model.apply(&Event::ConfigChanged {
            config: Config::default_with_client("transmission-3.00.client"),
            restart_required: true,
        });
        assert!(config.summary);
        assert!(model.summary.restart_required);

        let notice = model.apply(&Event::Notice {
            level: NoticeLevel::Warning,
            message: "careful".into(),
        });
        assert_eq!(
            notice.notice,
            Some((NoticeLevel::Warning, "careful".into()))
        );

        let stopped = model.apply(&Event::SeedingStopped);
        assert_eq!(stopped.list, Change::All);
        assert!(!model.summary.seeding);
        assert!(!model.summary.restart_required);
        assert_eq!(model.summary.global_speed, 0);
    }
}
