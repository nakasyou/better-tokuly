//! The `tokuly` binary.
//!
//! One image, several roles — pick one per container:
//!
//! - `tokuly api`       Connect RPC API (Connect, gRPC and gRPC-Web on one port)
//! - `tokuly realtime`  realtime gateway (WebTransport + WebSocket)
//! - `tokuly worker`    background work: outbox relay, event consumers, jobs
//! - `tokuly migrate`   database migrations and one-time infrastructure setup
//! - `tokuly all`       everything in one process (development)
//!
//! `tokuly healthcheck <url>` is the container health probe for these roles.
//! `tokuly promote-admin`, `tokuly dead-letters`, `tokuly rekey` and
//! `tokuly sessions` are the operator's tools.
//!
//! `tokuly demo` is not a role of the server but a client of it: the demo
//! simulator (`tokuly-demo`), which needs the API's address and nothing of
//! the infrastructure.
//!
//! Settings come from the command line, the `TOKULY_*` environment, the
//! `tokuly.toml` named by `TOKULY_CONFIG` and the staff console, in that
//! order (see `settings.rs`); `tokuly config example` prints every one.
use std::ffi::OsString;

use clap::{Parser, Subcommand};
use tokuly_core::{Core, config::Config, settings::Settings, telemetry};

mod app;
mod bridges;
mod healthcheck;
mod settings;

#[derive(Parser)]
#[command(name = "tokuly", version, about = "Tokuly backend")]
struct Cli {
    #[command(flatten)]
    core: Config,
    #[command(flatten)]
    api: settings::ApiConfig,
    #[command(flatten)]
    worker: settings::WorkerConfig,
    #[command(flatten)]
    domains: app::DomainConfigs,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the Connect RPC API.
    Api,
    /// Run the realtime gateway.
    Realtime,
    /// Run background workers.
    Worker,
    /// Apply database migrations and prepare buckets, streams and indexes.
    Migrate,
    /// Run the API, the realtime gateway and the workers in one process (development).
    All,
    /// Give an existing account the `admin` role (the operator's way back in,
    /// e.g. after the bootstrap admin lost access). Prints whether it changed.
    PromoteAdmin {
        /// Handle or e-mail address of the account.
        account: String,
    },
    /// Events and jobs their handlers gave up on (kept for 30 days): `list`
    /// shows them, `redrive` sends them round again once the cause is fixed.
    DeadLetters {
        #[command(subcommand)]
        action: DeadLettersAction,
    },
    /// Seal again under TOKULY_SECRET what is still sealed under
    /// TOKULY_SECRET_PREVIOUS (docs/configuration.md, replacing the secret).
    /// Prints what it did per column; safe to run again, and while the servers run.
    Rekey {
        /// For a secret that leaked: also make every two-step recovery code
        /// stop working (with the secret, a copy of the database opens them).
        #[arg(long)]
        forget_recovery_codes: bool,
    },
    /// Everyone's sign-ins: `revoke-all` signs every account out on every
    /// device and revokes every API and OAuth token (docs/configuration.md,
    /// a leaked secret).
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
    /// Write what readers let the news recommender train on (their consent,
    /// adults only, the clicks since they said yes) to a new directory, as
    /// `articles.json` and `interactions.json` in the IDEA dataset shape that
    /// `tools/news-recommender` reads. Prints how much went in.
    NewsTrainingExport {
        /// The directory to create; refused when it exists.
        #[arg(long)]
        out: std::path::PathBuf,
        /// How many days of clicks to take.
        #[arg(long, default_value_t = tokuly_feed::news::training::DEFAULT_EXPORT_DAYS)]
        days: u32,
    },
    /// Settings files: `example` prints every setting with its default (the
    /// source of `tokuly.example.toml`); `show` prints what the command line,
    /// the environment and `tokuly.toml` set (console values not included).
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Exit with 0 if a health endpoint of this container answers 200 (container health checks).
    Healthcheck {
        /// For example `http://127.0.0.1:8081/readyz`.
        url: String,
    },
    /// Run the demo simulator against a running API: bots that walk around
    /// a region of the map, chat and post (off until its operators are set).
    Demo(Box<tokuly_demo::DemoConfig>),
}

#[derive(Subcommand, Clone)]
enum DeadLettersAction {
    /// Print the buried messages, oldest first: where each failed and why.
    List {
        /// Only what failed in consumers whose name starts with this
        /// (`notify`, `job-media`).
        consumer: Option<String>,
    },
    /// Publish the buried messages again and remove them from the list. A
    /// redriven event reaches only the consumer it failed in.
    Redrive {
        /// Only what failed in consumers whose name starts with this.
        consumer: Option<String>,
    },
}

#[derive(Subcommand, Clone, Copy)]
enum SessionsAction {
    /// Revoke every session, API token and OAuth token there is: everyone
    /// signs in again, every running server refuses the old tokens at once.
    /// Safe while the servers run; who signs in meanwhile stays signed in.
    RevokeAll,
}

/// Signs everyone out ([`SessionsAction::RevokeAll`]).
async fn revoke_all(core: &Core, domains: &app::Domains) -> anyhow::Result<()> {
    // Without Valkey the servers would not hear of it until the access tokens expire.
    core.cache.ping().await.map_err(|e| anyhow::anyhow!("sessions revoke-all: Valkey does not answer: {e}"))?;
    let failed = |e: tokuly_core::AppError| anyhow::anyhow!("sessions revoke-all: {e}");
    // The database's clock, not this machine's: one behind would let the latest sessions through.
    let cut_off = core.sessions_cut_off().await.map_err(failed)?;
    let sessions = domains.identity.sign_everyone_out(cut_off).await.map_err(failed)?;
    println!("sessions: {sessions} revoked (their accounts sign in again)");
    let tokens = domains.dev.revoke_every_token(cut_off).await.map_err(failed)?;
    println!(
        "API tokens: {} revoked; OAuth tokens: {} revoked (applications ask again)",
        tokens.api_tokens, tokens.oauth_tokens
    );
    Ok(())
}

/// The most dead letters one command reads.
const DEAD_LETTERS_PER_RUN: usize = 10_000;

async fn dead_letters(core: &Core, action: DeadLettersAction) -> anyhow::Result<()> {
    use tokuly_core::dead_letters::{list, redrive};
    match action {
        DeadLettersAction::List { consumer } => {
            let buried =
                list(&core.bus, consumer.as_deref(), DEAD_LETTERS_PER_RUN).await.map_err(|e| anyhow::anyhow!("{e}"))?;
            for item in &buried {
                let letter = &item.letter;
                println!(
                    "{}\t{}\t{}\t{}\tafter {} deliveries: {}",
                    item.sequence,
                    letter.died_at.format("%Y-%m-%dT%H:%M:%SZ"),
                    letter.consumer,
                    letter.subject,
                    letter.deliveries,
                    letter.error.replace(['\n', '\t'], " "),
                );
            }
            eprintln!("{} dead letter(s)", buried.len());
        }
        DeadLettersAction::Redrive { consumer } => {
            let done = redrive(&core.bus, consumer.as_deref(), DEAD_LETTERS_PER_RUN)
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("{} sent round again, {} could not be sent and stay buried", done.sent, done.failed);
            anyhow::ensure!(done.failed == 0, "some dead letters could not be sent");
        }
    }
    Ok(())
}

#[derive(Subcommand, Clone, Copy)]
enum ConfigAction {
    /// Print `tokuly.example.toml`: every setting, commented out at its default.
    Example,
    /// Check `tokuly.toml` and print the settings it, the environment and the command line set.
    Show,
}

/// What the first word of the command line asks for, read before the
/// settings are (some commands need none of them).
fn early_command(argv: &[OsString]) -> Option<Command> {
    let lenient = <Cli as clap::CommandFactory>::command().mut_args(|a| a.required(false)).ignore_errors(true);
    let matches = lenient.try_get_matches_from(argv).ok()?;
    match matches.subcommand() {
        Some(("healthcheck", sub)) => sub.get_one::<String>("url").map(|url| Command::Healthcheck { url: url.clone() }),
        Some(("config", sub)) => match sub.subcommand_name() {
            Some("example") => Some(Command::Config { action: ConfigAction::Example }),
            Some("show") => Some(Command::Config { action: ConfigAction::Show }),
            _ => None,
        },
        _ => None,
    }
}

/// The simulator's own command line, when the first word is `demo`. It is
/// parsed by itself, strictly: none of the server's settings (the secret,
/// the database) exist where the simulator runs.
#[derive(Parser)]
#[command(name = "tokuly demo", about = "Tokuly demo simulator")]
struct DemoCli {
    #[command(flatten)]
    config: tokuly_demo::DemoConfig,
}

/// Runs the simulator until Ctrl-C or SIGTERM.
async fn demo(config: tokuly_demo::DemoConfig) -> anyhow::Result<()> {
    if config.operators().is_empty() {
        // Not an error: the profile may be on before the demo is configured.
        eprintln!(
            "tokuly demo: off. Set TOKULY_DEV_DEMO_OPERATORS and TOKULY_DEV_DEMO_PASSWORD (tools/demo-env.sh writes them to .env), restart the server and start the demo again."
        );
        return Ok(());
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    tokuly_demo::run(config, shutdown_signal()).await.map(drop)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let argv: Vec<OsString> = std::env::args_os().collect();
    if argv.get(1).is_some_and(|word| word == "demo") {
        return demo(DemoCli::parse_from(std::iter::once(&OsString::from("tokuly demo")).chain(&argv[2..])).config)
            .await;
    }
    match early_command(&argv) {
        // The probe talks to a server that is already running: it needs none of the infrastructure.
        Some(Command::Healthcheck { url }) => return healthcheck::run(&url).await,
        Some(Command::Config { action: ConfigAction::Example }) => {
            print!("{}", tokuly_core::settings::file::example(&settings::registry()?));
            return Ok(());
        }
        Some(Command::Config { action: ConfigAction::Show }) => {
            let resolved = settings::Resolved::read(&argv)?;
            for warning in resolved.layers.empty_env_warnings(&resolved.registry) {
                eprintln!("tokuly: {warning}");
            }
            // Every value parsed as a start would (without the console and
            // without demanding the secret): a value clap refuses stops here too.
            settings::check_values(&argv, &resolved.state());
            print!("{}", resolved.show());
            return Ok(());
        }
        _ => {}
    }
    let mut resolved = settings::Resolved::read(&argv)?;
    resolved.read_console().await?;
    let state = resolved.state();
    let cli = settings::parse(&argv, &state);
    let service = match &cli.command {
        Command::Api => "tokuly-api",
        Command::Realtime => "tokuly-realtime",
        Command::Worker => "tokuly-worker",
        Command::Migrate => "tokuly-migrate",
        Command::All => "tokuly-all",
        Command::PromoteAdmin { .. }
        | Command::DeadLetters { .. }
        | Command::Rekey { .. }
        | Command::Sessions { .. }
        | Command::NewsTrainingExport { .. } => "tokuly-admin",
        Command::Healthcheck { .. } | Command::Config { .. } | Command::Demo(_) => unreachable!("handled above"),
    };
    let _telemetry = telemetry::init(&cli.core, service);
    if let Some(file) = &resolved.file {
        tracing::info!(file = %file.display(), "settings file read");
    }
    for warning in state.layers.empty_env_warnings(&state.registry) {
        tracing::warn!("settings: {warning}");
    }
    for (section, reason) in &state.rejected_sections {
        tracing::warn!(
            section,
            reason,
            "settings: the console values of this section are set aside; fix them in サーバー設定"
        );
    }
    // A mistake saved in the console must never stop the server: when it
    // does not start with the console values (and does without them), it
    // runs without them until the next re-read applies them again.
    let mut first = Some((state, cli));
    let started = settings::start_with_fallback(!resolved.console.is_empty(), |with_console| {
        let (state, cli) = match (with_console, first.take()) {
            (true, Some(prepared)) => prepared,
            (true, None) => {
                let state = resolved.state();
                let cli = settings::parse(&argv, &state);
                (state, cli)
            }
            (false, _) => {
                let state = resolved.state_without_console("the server did not start with them");
                let cli = settings::parse(&argv, &state);
                (state, cli)
            }
        };
        async move {
            let (core, domains) = start(cli.core.clone(), cli.domains.clone(), state).await?;
            Ok((core, domains, cli))
        }
    })
    .await?;
    let (core, domains, cli) = match started {
        settings::Started::WithConsole(started) => started,
        settings::Started::WithoutConsole(started, e) => {
            tracing::error!(error = %e, "the server does not start with the console settings; running without them (fix them in サーバー設定)");
            started
        }
    };
    spawn_shutdown_listener(core.clone());

    match cli.command {
        Command::Migrate => app::migrate(&core, &domains).await?,
        Command::PromoteAdmin { account } => {
            let granted =
                domains.admin.ensure_admin(&account).await.map_err(|e| anyhow::anyhow!("promote-admin: {e}"))?;
            if granted {
                println!("{account} is an admin now (from its next sign-in or token refresh)");
            } else {
                anyhow::bail!("{account}: no such account, or it already is an admin");
            }
        }
        Command::DeadLetters { action } => dead_letters(&core, action).await?,
        Command::Rekey { forget_recovery_codes } => {
            if forget_recovery_codes {
                let accounts = domains.identity.forget_recovery_codes().await?;
                println!(
                    "recovery codes: {accounts} accounts lost theirs, each told by mail once a worker runs (turning two-step sign-in off and on gives new ones)"
                );
            }
            rekey(&core).await?
        }
        Command::Sessions { action: SessionsAction::RevokeAll } => revoke_all(&core, &domains).await?,
        Command::NewsTrainingExport { out, days } => {
            let set = domains.feed.export_news_training(&out, days).await?;
            println!(
                "{}: {} readers, {} interactions, {} articles",
                out.display(),
                set.readers,
                set.interactions.len(),
                set.articles.len()
            );
        }
        Command::Api => app::serve_api(core, domains, cli.api).await?,
        Command::Realtime => domains.gateway.run().await?,
        Command::Worker => {
            app::spawn_workers(&core, &domains);
            app::serve_worker_health(core, cli.worker).await?;
        }
        Command::All => {
            app::migrate(&core, &domains).await?;
            app::spawn_workers(&core, &domains);
            let gateway = domains.gateway.clone();
            let shutdown = core.shutdown.clone();
            tokio::spawn(async move {
                if let Err(e) = gateway.run().await {
                    tracing::error!(error = %e, "realtime gateway stopped");
                    shutdown.cancel();
                }
            });
            app::serve_api(core, domains, cli.api).await?;
        }
        Command::Healthcheck { .. } | Command::Config { .. } | Command::Demo(_) => unreachable!("handled above"),
    }
    Ok(())
}

/// Every column a domain seals with the server secret.
const SEALED: &[&[tokuly_core::rekey::Sealed]] = &[
    tokuly_core::rekey::SEALED,
    tokuly_identity::SEALED,
    tokuly_geo::SEALED,
    tokuly_chat::SEALED,
    tokuly_live::SEALED,
    tokuly_wallet::SEALED,
    tokuly_dev::SEALED,
    tokuly_federation::SEALED,
];

async fn rekey(core: &Core) -> anyhow::Result<()> {
    let (mut unopened, mut kept) = (0, 0);
    for column in SEALED.iter().copied().flatten() {
        let done = tokuly_core::rekey::rekey(&core.db, &core.keys, column).await?;
        println!(
            "{}.{}: {} sealed again, {} open with neither secret, {} kept under the previous one",
            column.table, column.column, done.resealed, done.unopened, done.kept
        );
        unopened += done.unopened;
        kept += done.kept;
    }
    if unopened > 0 {
        println!("values that open with neither secret were sealed under another one; they stay unreadable");
    }
    if kept > 0 {
        println!(
            "{kept} values still need TOKULY_SECRET_PREVIOUS (their credential could not be read, or its new keyed \
             hash is taken): do not remove it yet; run `tokuly rekey` again later, or wait until they have expired"
        );
    } else {
        println!(
            "done: TOKULY_SECRET_PREVIOUS can go once the tokens made before the change no longer matter (docs/configuration.md)"
        );
    }
    Ok(())
}

/// Connects to the infrastructure and builds every domain.
async fn start(
    cfg: Config,
    domains: app::DomainConfigs,
    state: tokuly_core::settings::State,
) -> anyhow::Result<(Core, app::Domains)> {
    let core = Core::connect_with(cfg, Settings::new(state)).await?;
    match app::Domains::new(core.clone(), domains) {
        Ok(domains) => Ok((core, domains)),
        Err(e) => {
            // Stops what connecting started (the system listeners).
            core.shutdown.cancel();
            Err(e)
        }
    }
}

/// Cancels `core.shutdown` on Ctrl-C or SIGTERM so servers and workers stop cleanly.
fn spawn_shutdown_listener(core: Core) {
    tokio::spawn(async move {
        shutdown_signal().await;
        tracing::info!("shutdown requested");
        core.shutdown.cancel();
    });
}

/// Completes on Ctrl-C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = ctrl_c => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = ctrl_c.await;
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::Cli;

    /// Domain configs are flattened into one command line; this catches two
    /// domains using the same argument name before the binary ever starts.
    #[test]
    fn command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    /// Without a file or console values, the layered parse reads exactly
    /// what clap alone read before (an environment-only deployment).
    #[test]
    fn without_file_or_console_nothing_changes() {
        let argv: Vec<std::ffi::OsString> =
            ["tokuly", "--secret", "0123456789abcdef0123456789abcdef", "--max-video-hours", "4", "api"]
                .iter()
                .map(Into::into)
                .collect();
        let plain = Cli::command().try_get_matches_from(&argv).unwrap();
        let resolved = crate::settings::Resolved {
            registry: std::sync::Arc::new(crate::settings::registry().unwrap()),
            layers: Default::default(),
            file: None,
            console: Default::default(),
        };
        let layered = tokuly_core::settings::apply(Cli::command(), &resolved.registry, &resolved.layers, false)
            .try_get_matches_from(&argv)
            .unwrap();
        for def in resolved.registry.defs() {
            let raw = |m: &clap::ArgMatches| m.get_raw(&def.id).map(|v| v.map(|s| s.to_owned()).collect::<Vec<_>>());
            assert_eq!(raw(&plain), raw(&layered), "{}", def.env);
            assert_eq!(plain.value_source(&def.id), layered.value_source(&def.id), "{}", def.env);
        }
    }
}
