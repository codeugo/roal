//! The engine state reduced to what the window shows; each update says what to redraw.

use std::cmp::Ordering;
use std::collections::HashMap;

use roal_core::model::{ClientInfo, Event, NoticeLevel, Snapshot, Torrent, TorrentStats};
use roal_core::{Config, InfoHash};
use serde::{Deserialize, Serialize};

use crate::format;
use crate::i18n::{Lang, strings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Column {
    Status,
    Speed,
    Uploaded,
    Peers,
    /// Also what an unknown column of a later version reads as.
    #[default]
    #[serde(other)]
    Name,
}

impl Column {
    pub(crate) const ALL: [Self; 5] = [
        Self::Name,
        Self::Status,
        Self::Speed,
        Self::Uploaded,
        Self::Peers,
    ];

    pub(crate) fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    pub(crate) const fn is_numeric(self) -> bool {
        matches!(self, Self::Speed | Self::Uploaded | Self::Peers)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Sort {
    pub(crate) column: Column,
    pub(crate) descending: bool,
}

impl Sort {
    /// A new column starts descending for numbers, ascending for text.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status<'a> {
    Seeding,
    /// The last announce's error.
    Failed(&'a str),
    /// Waiting for a free seeding slot.
    Queued,
    Paused,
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
    Seeding,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) info_hash: InfoHash,
    pub(crate) name: String,
    sort_name: String,
    /// Announcing in the current session.
    pub(crate) active: bool,
    pub(crate) paused: bool,
    /// Bytes per second.
    pub(crate) speed: u64,
    pub(crate) uploaded: u64,
    pub(crate) seeders: Option<u32>,
    pub(crate) leechers: Option<u32>,
    /// Error of the last announce when it failed.
    pub(crate) error: Option<String>,
}

impl Row {
    pub(crate) fn from_torrent(torrent: &Torrent) -> Self {
        let error = torrent
            .last_announce
            .as_ref()
            .filter(|announce| !announce.ok)
            .and_then(|announce| announce.error.clone());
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

    pub(crate) fn status(&self, seeding: bool) -> Status<'_> {
        match (self.paused, seeding, self.active, &self.error) {
            (true, ..) => Status::Paused,
            (false, false, ..) => Status::Stopped,
            (false, true, true, Some(error)) => Status::Failed(error),
            (false, true, true, None) => Status::Seeding,
            (false, true, false, _) => Status::Queued,
        }
    }

    pub(crate) fn dot(&self, seeding: bool) -> Dot {
        match self.status(seeding) {
            Status::Seeding => Dot::Seeding,
            Status::Failed(_) | Status::Queued | Status::Paused | Status::Stopped => Dot::Idle,
        }
    }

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
    None,
    /// Display indices of rows changed in place.
    Rows(Vec<usize>),
    /// Every row may have changed in place; the order and count did not.
    All,
    /// Rows were added, removed or reordered.
    Layout,
}

impl Change {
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

/// The rows in display order.
#[derive(Debug, Default)]
pub(crate) struct TorrentList {
    rows: Vec<Row>,
    index: HashMap<InfoHash, usize>,
    sort: Sort,
    seeding: bool,
}

impl TorrentList {
    pub(crate) fn new(sort: Sort) -> Self {
        Self {
            sort,
            ..Self::default()
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn get(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    pub(crate) fn position(&self, info_hash: &InfoHash) -> Option<usize> {
        self.index.get(info_hash).copied()
    }

    pub(crate) fn sort(&self) -> Sort {
        self.sort
    }

    pub(crate) fn cell(&self, index: usize, column: Column, lang: Lang) -> String {
        self.rows[index].cell(column, self.seeding, lang)
    }

    pub(crate) fn dot(&self, index: usize) -> Dot {
        self.rows[index].dot(self.seeding)
    }

    pub(crate) fn reset(&mut self, torrents: &[Torrent], seeding: bool) -> Change {
        self.seeding = seeding;
        self.rows = torrents.iter().map(Row::from_torrent).collect();
        self.sort_rows();
        Change::Layout
    }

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

    pub(crate) fn set_sort(&mut self, sort: Sort) -> Change {
        if sort == self.sort {
            return Change::None;
        }
        self.sort = sort;
        self.after_values_changed(Change::None)
    }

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

    /// Torrents absent from `stats` are inactive (speed 0).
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

/// A total order, so that equal values never swap places between refreshes. As in the web UI,
/// whatever the direction, a status lists its fastest torrents first and unknown peers come last.
fn compare(a: &Row, b: &Row, sort: Sort, seeding: bool) -> Ordering {
    let directed = |ordering: Ordering| {
        if sort.descending {
            ordering.reverse()
        } else {
            ordering
        }
    };
    let unknown_last = |a: Option<u32>, b: Option<u32>| {
        a.is_none()
            .cmp(&b.is_none())
            .then_with(|| directed(a.cmp(&b)))
    };
    let primary = match sort.column {
        Column::Name => Ordering::Equal,
        Column::Status => directed(a.status(seeding).rank().cmp(&b.status(seeding).rank()))
            .then(b.speed.cmp(&a.speed)),
        Column::Speed => directed(a.speed.cmp(&b.speed)),
        Column::Uploaded => directed(a.uploaded.cmp(&b.uploaded)),
        Column::Peers => {
            unknown_last(a.seeders, b.seeders).then_with(|| unknown_last(a.leechers, b.leechers))
        }
    };
    primary.then_with(|| {
        directed(
            a.sort_name
                .cmp(&b.sort_name)
                .then_with(|| a.info_hash.as_bytes().cmp(b.info_hash.as_bytes())),
        )
    })
}

/// Everything the window shows besides the list.
#[derive(Debug, Default)]
pub(crate) struct Summary {
    pub(crate) seeding: bool,
    pub(crate) client: Option<ClientInfo>,
    /// A configuration change waits for the next start.
    pub(crate) restart_required: bool,
    pub(crate) config: Option<Config>,
    pub(crate) available_clients: Vec<String>,
    /// Bytes per second.
    pub(crate) global_speed: u64,
    pub(crate) total_uploaded: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Effects {
    pub(crate) list: Change,
    /// The status bar, toolbar and tray need a redraw.
    pub(crate) summary: bool,
    pub(crate) notice: Option<(NoticeLevel, String)>,
}

#[derive(Debug, Default)]
pub(crate) struct Model {
    pub(crate) summary: Summary,
    pub(crate) torrents: TorrentList,
}

impl Model {
    pub(crate) fn new(sort: Sort) -> Self {
        Self {
            summary: Summary::default(),
            torrents: TorrentList::new(sort),
        }
    }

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

    fn sorted(list: &mut TorrentList, column: Column, descending: bool) -> Vec<&str> {
        list.set_sort(Sort { column, descending });
        names(list)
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
        assert_eq!(list.dot(0), Dot::Idle);
        assert_eq!(list.dot(1), Dot::Seeding);
        assert_eq!(list.dot(2), Dot::Idle);
        assert_eq!(list.dot(3), Dot::Idle);
        list.set_seeding(false);
        assert_eq!(list.dot(1), Dot::Idle);
    }

    #[test]
    fn sorting_by_status_and_peers() {
        let mut list = TorrentList::new(Sort::default());
        let mut many = active(1, "z", 20);
        many.seeders = Some(50);
        let mut few = active(2, "y", 10);
        few.seeders = Some(5);
        list.reset(&[torrent(3, "a"), many, few], true);
        assert_eq!(sorted(&mut list, Column::Status, false), ["z", "y", "a"]);
        assert_eq!(sorted(&mut list, Column::Status, true), ["a", "z", "y"]);
        assert_eq!(sorted(&mut list, Column::Peers, true), ["z", "y", "a"]);
        assert_eq!(sorted(&mut list, Column::Peers, false), ["y", "z", "a"]);
        assert_eq!(
            list.set_sort(Sort {
                column: Column::Peers,
                descending: false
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
