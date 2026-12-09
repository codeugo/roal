//! One module per command.

mod clients;
mod config;
mod init;
mod run;
mod status;
mod torrents;

use clap::CommandFactory as _;

use crate::cli::{Cli, Command, ConnectArgs, RunArgs};
use crate::context::Ctx;
use crate::output;

/// Runs a parsed command.
pub(crate) async fn dispatch(command: Command, ctx: &Ctx) -> anyhow::Result<()> {
    match command {
        Command::Init => init::run(ctx),
        Command::Run(args) => run::run(ctx, args).await,
        Command::Serve(serve) => {
            let args = RunArgs {
                web: true,
                no_control: false,
                serve,
            };
            run::run(ctx, args).await
        }
        Command::Status(args) => status::run(ctx, args).await,
        Command::Start(connect) => seeding(ctx, &connect, true).await,
        Command::Stop(connect) => seeding(ctx, &connect, false).await,
        Command::Torrents(command) => torrents::run(ctx, command).await,
        Command::Config(command) => config::run(ctx, command).await,
        Command::Clients(command) => clients::run(ctx, command),
        Command::Completions { shell } => {
            let mut buffer = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "mirage", &mut buffer);
            output::print(&String::from_utf8_lossy(&buffer))?;
            Ok(())
        }
    }
}

async fn seeding(ctx: &Ctx, connect: &ConnectArgs, start: bool) -> anyhow::Result<()> {
    let client = ctx.require_instance(connect).await?;
    if start {
        client.post("/seeding/start").await?;
        output::println("Seeding started.")?;
    } else {
        client.post("/seeding/stop").await?;
        output::println("Seeding stopped.")?;
    }
    Ok(())
}
