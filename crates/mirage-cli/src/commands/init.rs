//! `mirage init`.

use anyhow::Context as _;

use crate::context::Ctx;
use crate::output::{self, style};

pub(crate) fn run(ctx: &Ctx) -> anyhow::Result<()> {
    let data = &ctx.data_dir;
    let existed = data.config_file().is_file();
    data.ensure()
        .with_context(|| format!("cannot initialise {}", data.root().display()))?;
    let paint = |text: &str| ctx.out.paint(text, style::BOLD);
    let status = if existed {
        "Data directory already initialised"
    } else {
        "Data directory initialised"
    };
    output::println(&format!(
        "{status}: {}",
        paint(&data.root().display().to_string())
    ))?;
    output::println(&format!("  config    {}", data.config_file().display()))?;
    output::println(&format!(
        "  torrents  {}  (drop .torrent files here)",
        data.torrents_dir().display()
    ))?;
    output::println(&format!(
        "  clients   {}  (optional custom profiles)",
        data.clients_dir().display()
    ))?;
    if !existed {
        output::println("\nNext: add torrents (`mirage torrents add <FILE>`), then `mirage run`.")?;
    }
    Ok(())
}
