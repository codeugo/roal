//! Terminal output: colors, aligned tables, human-readable units.

use std::fmt::Write as _;
use std::io::{self, IsTerminal as _, Write as _};

use anstyle::{AnsiColor, Style};
use roal_core::Timestamp;
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use crate::cli::ColorMode;

/// Styles used across commands.
pub(crate) mod style {
    use super::{AnsiColor, Style};

    pub(crate) const BOLD: Style = Style::new().bold();
    pub(crate) const DIM: Style = Style::new().dimmed();
    pub(crate) const HEADER: Style = Style::new().bold().underline();
    pub(crate) const GOOD: Style = AnsiColor::Green.on_default();
    pub(crate) const WARN: Style = AnsiColor::Yellow.on_default();
    pub(crate) const BAD: Style = AnsiColor::Red.on_default();
    /// Emphasis in the terminal's own text colour (no brand colour).
    pub(crate) const ACCENT: Style = Style::new();
    pub(crate) const ERROR: Style = AnsiColor::Red.on_default().bold();
    pub(crate) const HINT: Style = AnsiColor::Cyan.on_default();
}

/// Whether to emit ANSI sequences on a stream.
pub(crate) fn use_color(mode: ColorMode, is_terminal: bool) -> bool {
    match mode {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => is_terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()),
    }
}

/// Colors for one stream.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Painter {
    enabled: bool,
}

impl Painter {
    pub(crate) fn stdout(mode: ColorMode) -> Self {
        Self {
            enabled: use_color(mode, io::stdout().is_terminal()),
        }
    }

    pub(crate) fn stderr(mode: ColorMode) -> Self {
        Self {
            enabled: use_color(mode, io::stderr().is_terminal()),
        }
    }

    pub(crate) fn enabled(self) -> bool {
        self.enabled
    }

    /// `text` wrapped in `style` (unchanged when colors are off).
    pub(crate) fn paint(self, text: &str, style: Style) -> String {
        if self.enabled && style != Style::new() {
            format!("{}{text}{}", style.render(), style.render_reset())
        } else {
            text.to_owned()
        }
    }
}

/// Writes `text` to stdout. A closed pipe (`roal ... | head`) is not an error.
pub(crate) fn print(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// Writes `text` and a newline to stdout.
pub(crate) fn println(text: &str) -> io::Result<()> {
    let mut line = String::with_capacity(text.len() + 1);
    line.push_str(text);
    line.push('\n');
    print(&line)
}

/// Writes `text` and a newline to stderr (errors writing to stderr are ignored).
pub(crate) fn eprintln(text: &str) {
    let mut err = io::stderr().lock();
    let _ = writeln!(err, "{text}");
}

/// Pretty JSON on stdout.
pub(crate) fn print_json(value: &impl serde::Serialize) -> anyhow::Result<()> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    Ok(print(&json)?)
}

/// Width of the terminal on stdout, if it is one.
pub(crate) fn terminal_width() -> Option<usize> {
    terminal_size::terminal_size_of(io::stdout()).map(|(width, _)| usize::from(width.0))
}

// ---------------------------------------------------------------------------------------------
// Units
// ---------------------------------------------------------------------------------------------

/// `1536` → `1.5 KiB`: sizes and counters in binary units, like BitTorrent clients.
pub(crate) fn bytes(value: u64) -> String {
    scaled(value, 1024, &["B", "KiB", "MiB", "GiB", "TiB", "PiB"])
}

/// `51200` → `51.2 kB/s`: speeds in decimal kB/s, the unit of the configured upload rates
/// (1 kB/s = 1000 bytes/s, as in JOAL), like the web UI.
pub(crate) fn speed(bytes_per_second: u64) -> String {
    scaled(
        bytes_per_second,
        1000,
        &["B/s", "kB/s", "MB/s", "GB/s", "TB/s"],
    )
}

fn scaled(value: u64, base: u64, units: &[&str]) -> String {
    if value < base {
        return format!("{value} {}", units[0]);
    }
    // Precision loss is irrelevant for display.
    #[allow(clippy::cast_precision_loss)]
    let (mut scaled, base) = (value as f64, base as f64);
    let mut unit = 0;
    while scaled >= base && unit < units.len() - 1 {
        scaled /= base;
        unit += 1;
    }
    if scaled >= 100.0 {
        format!("{scaled:.0} {}", units[unit])
    } else {
        format!("{scaled:.1} {}", units[unit])
    }
}

/// `3725` → `1h 2m`, `125` → `2m 5s`, `9` → `9s`.
pub(crate) fn duration(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (h, m) {
        (0, 0) => format!("{s}s"),
        (0, _) => format!("{m}m {s}s"),
        _ => format!("{h}h {m}m"),
    }
}

/// `in 2m 5s` / `2m 5s ago` relative to `now`.
pub(crate) fn relative(at: Timestamp, now: Timestamp) -> String {
    let delta = at.unix_seconds() - now.unix_seconds();
    if delta >= 0 {
        format!("in {}", duration(delta.unsigned_abs()))
    } else {
        format!("{} ago", duration(delta.unsigned_abs()))
    }
}

// ---------------------------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------------------------

/// Column alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Right,
}

/// A table cell: text and style.
#[derive(Debug, Clone)]
pub(crate) struct Cell {
    text: String,
    style: Style,
}

impl Cell {
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: Style::new(),
        }
    }

    pub(crate) fn styled(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

/// A plain aligned table. One column may be designated as flexible: it is truncated (with `…`)
/// to fit the terminal width.
#[derive(Debug)]
pub(crate) struct Table {
    columns: Vec<(&'static str, Align)>,
    rows: Vec<Vec<Cell>>,
    flexible: Option<usize>,
}

const GAP: usize = 2;

impl Table {
    pub(crate) fn new(columns: &[(&'static str, Align)]) -> Self {
        Self {
            columns: columns.to_vec(),
            rows: Vec::new(),
            flexible: None,
        }
    }

    pub(crate) fn flexible(mut self, column: usize) -> Self {
        self.flexible = Some(column);
        self
    }

    pub(crate) fn push(&mut self, row: Vec<Cell>) {
        debug_assert_eq!(row.len(), self.columns.len());
        self.rows.push(row);
    }

    /// Renders the table (ending with a newline).
    pub(crate) fn render(&self, painter: Painter, max_width: Option<usize>) -> String {
        let mut widths: Vec<usize> = self.columns.iter().map(|(name, _)| name.width()).collect();
        for row in &self.rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.text.width());
            }
        }
        if let (Some(flex), Some(max)) = (self.flexible, max_width) {
            let total: usize = widths.iter().sum::<usize>() + GAP * (widths.len() - 1);
            if total > max {
                let floor = self.columns[flex].0.width().max(12);
                widths[flex] = widths[flex].saturating_sub(total - max).max(floor);
            }
        }

        let mut out = String::new();
        let header: Vec<Cell> = self
            .columns
            .iter()
            .map(|(name, _)| Cell::styled(*name, style::HEADER))
            .collect();
        for row in std::iter::once(&header).chain(&self.rows) {
            let mut line = String::new();
            for (index, (cell, width)) in row.iter().zip(&widths).enumerate() {
                let last = index + 1 == widths.len();
                let text = truncate(&cell.text, *width);
                let pad = width.saturating_sub(text.width());
                let styled = painter.paint(&text, cell.style);
                match self.columns[index].1 {
                    Align::Left if last => line.push_str(&styled),
                    Align::Left => {
                        line.push_str(&styled);
                        line.extend(std::iter::repeat_n(' ', pad));
                    }
                    Align::Right => {
                        line.extend(std::iter::repeat_n(' ', pad));
                        line.push_str(&styled);
                    }
                }
                if !last {
                    line.extend(std::iter::repeat_n(' ', GAP));
                }
            }
            let _ = writeln!(out, "{}", line.trim_end());
        }
        out
    }
}

/// `text` cut to `width` display columns, ending with `…` when cut.
pub(crate) fn truncate(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KiB");
        assert_eq!(bytes(6_114_656_256), "5.7 GiB");
        assert_eq!(bytes(200 * 1024 * 1024), "200 MiB");
        assert_eq!(speed(51_200), "51.2 kB/s");
        assert_eq!(speed(160_000), "160 kB/s");
        assert_eq!(speed(999), "999 B/s");
        assert_eq!(speed(2_500_000), "2.5 MB/s");
        assert_eq!(duration(9), "9s");
        assert_eq!(duration(125), "2m 5s");
        assert_eq!(duration(3725), "1h 2m");
        let now = Timestamp::from_unix_seconds(1000);
        assert_eq!(
            relative(Timestamp::from_unix_seconds(1060), now),
            "in 1m 0s"
        );
        assert_eq!(relative(Timestamp::from_unix_seconds(990), now), "10s ago");
    }

    #[test]
    fn renders_aligned_tables() {
        let mut table = Table::new(&[("NAME", Align::Left), ("SIZE", Align::Right)]).flexible(0);
        table.push(vec!["ubuntu.iso".into(), bytes(6_114_656_256).into()]);
        table.push(vec!["日本語の名前".into(), bytes(10).into()]);
        let plain = Painter { enabled: false };
        assert_eq!(
            table.render(plain, None),
            "NAME             SIZE\nubuntu.iso    5.7 GiB\n日本語の名前     10 B\n"
        );
        let narrow = table.render(plain, Some(16));
        assert!(narrow.lines().all(|l| l.width() <= 21), "{narrow}");
        assert!(narrow.contains("ubuntu.iso"), "{narrow}");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("日本語", 4), "日…");
    }
}
