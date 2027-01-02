//! The server of ADE. `docs/speed-test.md`, `docs/real-agent.md`, `docs/phone.md`,
//! `docs/sessions.md`, `docs/chat.md`, `docs/variables.md` and `docs/first-run.md` are the contracts.

mod about;
mod acp;
mod after_limit;
mod agents;
mod back;
mod backup;
mod branch;
mod changes;
mod checks;
mod clean;
mod codehosts;
mod comments;
mod connected;
mod content;
mod conversation;
mod copies;
mod describe;
mod environment;
mod exposed;
mod far;
mod files;
mod filter;
mod find;
mod git;
mod helpers;
mod http;
mod image_header;
mod images;
mod install;
mod last_use;
mod lines;
mod links;
mod load;
mod market;
mod mcp;
mod memory;
mod mentions;
mod methods;
mod model;
mod named;
mod news;
mod options;
mod outgoing;
mod outside;
mod own_program;
mod phone_files;
mod phone_http;
mod phones;
mod ports;
mod problems;
mod process;
mod processes;
mod project;
mod project_commands;
mod projects;
mod push;
mod questions;
mod restart;
mod rules;
mod run;
mod schedules;
mod search;
mod secret;
mod seed;
mod setups;
mod several;
mod shared;
mod shell;
mod shown_page;
mod side;
mod signin;
mod snooze;
mod spread;
mod store;
mod term;
mod terminal;
mod transcript;
mod turns;
mod usage;
mod variables;
mod worktrees;
mod written;
mod ws;

use std::fs::File;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use axum::serve::ListenerExt;
use clap::{Args, Parser, Subcommand};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::about::Meter;
use crate::agents::{Agents, Parts};
use crate::backup::Backup;
use crate::codehosts::CodeHosts;
use crate::connected::Connected;
use crate::far::Far;
use crate::images::Images;
use crate::install::Installs;
use crate::links::Links;
use crate::load::Load;
use crate::market::Market;
use crate::mcp::Tools;
use crate::phone_http::Door;
use crate::phones::Phones;
use crate::ports::Ports;
use crate::problems::Problems;
use crate::push::Push;
use crate::schedules::Schedules;
use crate::shared::{Shared, over_ssh};
use crate::store::Store;
use crate::terminal::Terminals;
use crate::variables::Variables;

/// How long open requests and terminals get to end when the server stops.
const STOP_TIME: Duration = Duration::from_secs(3);
/// After that, for the answers that are on their way.
const LAST_ANSWERS: Duration = Duration::from_secs(1);
/// How long to wait for a previous server to let go of the folder.
const LOCK_TIME: Duration = Duration::from_secs(2);

#[derive(Parser)]
#[command(about = "ADE server", version, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    serve: Option<ServeArgs>,
}

#[derive(Args)]
struct ServeArgs {
    /// Port on 127.0.0.1. 0 picks a free one
    #[arg(long)]
    port: u16,
    /// Folder of the database
    #[arg(long)]
    data: PathBuf,
    /// Add /bench/* and the flood terminal
    #[arg(long)]
    bench: bool,
    /// File that says how to start each agent. Without it, no agent can start
    #[arg(long, conflicts_with = "bench")]
    agents: Option<PathBuf>,
    /// Folder for separate copies of projects. Without it, `worktrees` in the data folder
    #[arg(long)]
    worktrees: Option<PathBuf>,
    /// How long a sign-in may go on without success. Only for tests
    #[arg(long, hide = true, default_value_t = 600)]
    sign_in_seconds: u64,
    /// How long to wait between two backups that come by themselves. Only for tests
    #[arg(long, hide = true, default_value_t = 86_400)]
    backup_seconds: u64,
    /// A file with the time for schedules, in milliseconds. Only for tests
    #[arg(long, hide = true)]
    schedule_clock: Option<PathBuf>,
    /// A file with made-up disks. Only for tests
    #[arg(long, hide = true)]
    disk_test: Option<PathBuf>,
    /// How long a minute is for the limits of schedules. Only for tests
    #[arg(long, hide = true, default_value_t = 60_000, value_parser = clap::value_parser!(u64).range(1..))]
    schedule_minute_ms: u64,
    /// How long a call of ADE's tools waits for the user. Only for tests
    #[arg(long, hide = true, default_value_t = 45, value_parser = clap::value_parser!(u64).range(1..=45))]
    tool_seconds: u64,
    /// Port on 127.0.0.1 for phones. 0 picks a free one
    #[arg(long, requires_all = ["phone_origin", "phone_files"])]
    phone_port: Option<u16>,
    /// The one address that phones use: https, or http://localhost:<port> for tests
    #[arg(long, requires = "phone_port")]
    phone_origin: Option<String>,
    /// Folder of the built phone app
    #[arg(long, requires = "phone_port")]
    phone_files: Option<PathBuf>,
    /// How long a code for a new phone lasts. Only for tests
    #[arg(long, hide = true, default_value_t = 300)]
    phone_code_seconds: u32,
    /// One more address that notifications may go to, as http://localhost:<port>. Only for tests
    #[arg(long, hide = true, requires = "phone_port")]
    push_test: Option<String>,
    /// How long a session must need the user before a phone hears of it. Only for tests
    #[arg(long, hide = true, default_value_t = 5_000)]
    push_wait_ms: u64,
    /// The time between two sessions that go on after a restart. Only for tests
    #[arg(long, hide = true, default_value_t = 1_000)]
    go_on_apart_ms: u64,
    /// The time between two looks at a request that is watched. Only for tests
    #[arg(long, hide = true, default_value_t = 120_000)]
    watch_ms: u64,
    /// The address of a pretend GitHub, as http://localhost:<port>. A GitLab can then be on this
    /// computer too. Only for tests
    #[arg(long, hide = true)]
    code_test: Option<String>,
    /// The address of pretend registries, as http://localhost:<port>. Only for tests
    #[arg(long, hide = true)]
    market_test: Option<String>,
    /// Port on 127.0.0.1 for other machines with ADE. 0 picks a free one
    #[arg(long)]
    machine_port: Option<u16>,
    /// Folder with server programs for other systems, such as ade-daemon-linux-arm64
    #[arg(long, env = "ADE_SERVERS")]
    servers: Option<PathBuf>,
    /// For a service without an app on this computer: nobody gets the token, and the agents are in
    /// agents.json in the data folder, if it is there
    #[arg(long, requires = "machine_port", conflicts_with = "bench")]
    service: bool,
    /// This computer only controls others: no agents, no sessions and no terminals
    #[arg(long, conflicts_with_all = ["agents", "bench", "service", "machine_port", "phone_port"])]
    client: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Replace the database with made-up sessions
    Seed {
        #[arg(long)]
        data: PathBuf,
        #[arg(long, default_value_t = 20)]
        sessions: usize,
        /// Events of session s1
        #[arg(long, default_value_t = 50_000)]
        events: i64,
    },
    /// Print the id of the machine with this folder, signed. A server may run
    Prove {
        #[arg(long)]
        data: PathBuf,
        /// Any text. The answer is signed for it
        #[arg(long)]
        question: String,
    },
    /// Print "runs" when a server still uses this folder after a few seconds
    Ended {
        #[arg(long)]
        data: PathBuf,
    },
    /// Wait until the server with this folder answers on its port for other machines
    Door {
        #[arg(long)]
        data: PathBuf,
        #[arg(long)]
        machine_port: u16,
        /// It can have a large database to read
        #[arg(long, default_value_t = 20)]
        seconds: u64,
    },
    /// Print what another machine has to know to add this one. No server may run
    JoinCard {
        #[arg(long)]
        data: PathBuf,
        /// Any text. The answer is signed for it
        #[arg(long)]
        question: String,
        /// Leave the group first
        #[arg(long)]
        leave: bool,
    },
    /// Join the group that is on the input. No server may run
    JoinGroup {
        #[arg(long)]
        data: PathBuf,
    },
}

/// What every request can use.
pub struct App {
    store: Arc<Store>,
    agents: Arc<Agents>,
    /// What the user's own terminals ask for.
    terminals: Terminals,
    /// The folder of the database.
    data: PathBuf,
    phones: Arc<Phones>,
    /// The way of phones to other servers.
    far: Far,
    push: Push,
    shared: Arc<Shared>,
    links: Arc<Links>,
    installs: Arc<Installs>,
    backup: Backup,
    schedules: Schedules,
    code_hosts: CodeHosts,
    market: Arc<Market>,
    meter: Meter,
    problems: Problems,
    copies_space: copies::Counted,
    ports: Ports,
    /// None without a port for phones.
    phone_door: Option<Door>,
    token: String,
    bench: bool,
    /// This computer only controls others. `docs/first-run.md` is the contract.
    client: bool,
    load: tokio::sync::Mutex<Option<Load>>,
    /// Sockets, terminals and agents that must end before the server does.
    tasks: TaskTracker,
    stop: CancellationToken,
    /// Cuts the sockets that are open now. Replaced after each use.
    cut: Mutex<CancellationToken>,
}

impl App {
    fn token_matches(&self, token: &[u8]) -> bool {
        self.token.as_bytes().ct_eq(token).into()
    }

    fn cut_signal(&self) -> CancellationToken {
        let cut = self.cut.lock().unwrap_or_else(PoisonError::into_inner);
        cut.clone()
    }

    fn cut_sockets(&self) {
        let mut cut = self.cut.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *cut, self.stop.child_token()).cancel();
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|first| first == shell::COMMAND) {
        return shell::main(args);
    }
    match server() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log(format_args!("Error: {error:?}"));
            ExitCode::FAILURE
        }
    }
}

fn server() -> Result<()> {
    let cli = Cli::parse();
    match (cli.command, cli.serve) {
        (
            Some(Command::Seed {
                data,
                sessions,
                events,
            }),
            _,
        ) => {
            let _lock = lock_folder(&data)?;
            for s in seed::seed(&data, sessions, events)? {
                log(format_args!(
                    "{}: {} events, {} rows",
                    s.id, s.last_seq, s.row_count
                ));
            }
            Ok(())
        }
        (Some(Command::Prove { data, question }), _) => {
            if let Some(proof) = over_ssh::prove(&data, question)? {
                writeln!(std::io::stdout(), "{}", serde_json::to_string(&proof)?)?;
            }
            Ok(())
        }
        (Some(Command::Ended { data }), _) => {
            if data.is_dir() && lock_folder(&data).is_err() {
                writeln!(std::io::stdout(), "runs")?;
            }
            Ok(())
        }
        (
            Some(Command::Door {
                data,
                machine_port,
                seconds,
            }),
            _,
        ) => small_runtime()?.block_on(over_ssh::wait_for_door(
            &data,
            machine_port,
            Duration::from_secs(seconds),
        )),
        (
            Some(Command::JoinCard {
                data,
                question,
                leave,
            }),
            _,
        ) => {
            let _lock = lock_folder(&data)?;
            let card = async { Shared::offline(&data)?.joining_card(leave, question).await };
            let card = small_runtime()?.block_on(card)?;
            writeln!(std::io::stdout(), "{}", serde_json::to_string(&card)?)?;
            Ok(())
        }
        (Some(Command::JoinGroup { data }), _) => {
            let _lock = lock_folder(&data)?;
            let welcome = serde_json::from_reader(std::io::stdin().lock())
                .context("this is not what another machine gives")?;
            small_runtime()?.block_on(async { Shared::offline(&data)?.enter(welcome).await })
        }
        (None, Some(args)) => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .max_blocking_threads(8)
                .enable_all()
                .build()?;
            let done = runtime.block_on(serve(args));
            // Work on files that hangs doesn't keep the folder from the next server.
            runtime.shutdown_timeout(Duration::from_secs(5));
            done
        }
        (None, None) => bail!("--port and --data are needed. See --help"),
    }
}

fn small_runtime() -> Result<tokio::runtime::Runtime> {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    Ok(builder.enable_all().build()?)
}

async fn serve(mut args: ServeArgs) -> Result<()> {
    if args.service {
        let agents = args.data.join("agents.json");
        args.agents = args.agents.or_else(|| agents.is_file().then_some(agents));
    }
    if args.agents.is_some() && std::env::var_os("ADE_TOKEN").is_some() {
        bail!(
            "ADE_TOKEN cannot be used with --agents, because an agent could read it from this \
             process. Unset it. The server then makes a token and prints it in its ready line"
        );
    }
    let _lock = lock_folder(&args.data)?;
    let given = std::env::var("ADE_TOKEN").ok().filter(|t| !t.is_empty());
    let made = match given {
        Some(_) => None,
        None => Some(random_hex::<32>()?),
    };
    let token = given
        .or_else(|| made.clone())
        .context("no token was made")?;

    let phone_door = match (args.phone_port, &args.phone_origin, &args.phone_files) {
        (Some(port), Some(origin), Some(files)) => Some(Door::open(port, origin, files).await?),
        _ => None,
    };
    let (phone_door, phone_listener) = phone_door.unzip();

    let stop = CancellationToken::new();
    let tasks = TaskTracker::new();
    let store = Store::open(&args.data)?;
    let images = Images::open(&args.data, Arc::clone(&store)).await?;
    // Before the agents, which must know where the tools are.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, args.port)).await?;
    let port = listener.local_addr()?.port();
    let agents = Agents::new(Parts {
        file: args.agents.as_deref(),
        worktrees: args
            .worktrees
            .unwrap_or_else(|| args.data.join("worktrees")),
        store: Arc::clone(&store),
        images,
        tasks: tasks.clone(),
        stop: stop.clone(),
        sign_in_time: Duration::from_secs(args.sign_in_seconds),
        variables: Variables::new(&args.data, Arc::clone(&store)),
        tools: Tools::new(port, Duration::from_secs(args.tool_seconds)),
        connected: Connected::new(&args.data, Arc::clone(&store), tasks.clone(), stop.clone()),
    })?;
    copies::add_older(&agents).await?;
    let agents = Arc::new(agents);
    {
        let agents = Arc::clone(&agents);
        let removing = tasks.spawn(async move {
            if let Err(error) = worktrees::remove_halves(&agents).await {
                log(format_args!("cannot remove half a copy: {error:#}"));
            }
        });
        // A large one should not keep the user from the sessions.
        let _ = tokio::time::timeout(Duration::from_secs(3), removing).await;
    }
    let market = Market::open(market::Parts {
        data: &args.data,
        agents: Arc::clone(&agents),
        test: args.market_test,
        // Somebody who gave the token could not keep it from an agent.
        installs: !args.client && made.is_some(),
    })
    .await?;
    let phones = Phones::open(Arc::clone(&store), args.phone_code_seconds).await?;
    let terminals = Terminals::open(&args.data, (!args.client).then_some(port))?;
    let machine_listener = match args.machine_port {
        Some(port) => match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => Some(listener),
            // The user can work without it, and the page of this server says that it is missing.
            Err(error) => {
                log(format_args!("other machines cannot connect: {error}"));
                None
            }
        },
        None => None,
    };
    let machine_port = machine_listener.as_ref().map(TcpListener::local_addr);
    let machine_port = machine_port.transpose()?.map(|address| address.port());
    let shared = Shared::new(
        &args.data,
        Arc::clone(&store),
        machine_port,
        args.client,
        tasks.clone(),
        stop.clone(),
    )?;
    rules::load(&agents, &shared).await?;
    let links = Links::new(&args.data, Arc::clone(&shared), Arc::clone(&store))?;
    links.know_copies().await?;
    let links = Arc::new(links);
    let _ = agents.links.set(Arc::clone(&links));
    links::away::stop_lost(&links, &agents, store.take_lost());
    let installs = Installs::new(&shared, args.servers, tasks.clone(), stop.clone());
    let every = Duration::from_secs(args.backup_seconds);
    let app = Arc::new(App {
        backup: Backup::new(&args.data, Arc::clone(&store), every),
        schedules: Schedules::new(schedules::Config {
            // A test can't wait for half a minute.
            look: match args.schedule_clock {
                Some(_) => Duration::from_millis(50),
                None => schedules::LOOK,
            },
            clock: args.schedule_clock,
            minute: Duration::from_millis(args.schedule_minute_ms),
        }),
        code_hosts: CodeHosts::new(&args.data, Arc::clone(&store), args.code_test)?,
        market,
        installs,
        far: Far::default(),
        push: Push::open(
            &args.data,
            args.push_test,
            Duration::from_millis(args.push_wait_ms),
        )?,
        phones,
        terminals,
        shared,
        links,
        meter: Meter::default(),
        problems: Problems::new(&args.data, &agents.worktrees, args.disk_test),
        copies_space: copies::Counted::default(),
        ports: Ports::new(
            [
                Some(port),
                machine_port,
                phone_door.as_ref().map(|door| door.port),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        phone_door,
        data: args.data,
        store,
        agents,
        token,
        bench: args.bench,
        client: args.client,
        load: tokio::sync::Mutex::default(),
        tasks,
        cut: Mutex::new(stop.child_token()),
        stop: stop.clone(),
    });

    // Before anybody gets an answer here.
    processes::end_left(app.store.take_left()).await;
    let apart = Duration::from_millis(args.go_on_apart_ms);
    side::forget_old(&app.agents).await;
    restart::go_on(&app.agents, app.client, app.store.take_cut(), apart).await;
    if !app.client {
        let agents = Arc::clone(&app.agents);
        app.tasks.spawn(project_commands::clean_up_rest(agents));
    }
    app.tasks.spawn(after_limit::run(Arc::clone(&app), apart));
    app.tasks.spawn(snooze::run(Arc::clone(&app)));
    let every = Duration::from_millis(args.watch_ms);
    app.tasks.spawn(codehosts::watch(Arc::clone(&app), every));

    let mut ready = serde_json::json!({ "ready": true, "port": port });
    if let Some(made) = made.filter(|_| !args.service) {
        ready["token"] = made.into();
    }
    if let (Some(door), Some(listener)) = (&app.phone_door, phone_listener) {
        ready["phonePort"] = door.port.into();
        app.tasks
            .spawn(phone_http::serve(listener, Arc::clone(&app)));
        app.tasks.spawn(push::run(Arc::clone(&app)));
    }
    if let Some(listener) = machine_listener {
        ready["machinePort"] = machine_port.into();
        let router = shared::door::router(&app.shared)
            .merge(links::router(&app))
            .merge(http::for_machines(&app));
        app.tasks.spawn(lines::serve(
            listener,
            router,
            app.tasks.clone(),
            stop.clone(),
        ));
    }
    app.tasks.spawn(Arc::clone(&app.shared).run());
    app.tasks.spawn(spread::run(Arc::clone(&app)));
    app.tasks.spawn(rules::run(Arc::clone(&app)));
    branch::clear(&app.data);
    app.tasks.spawn(backup::run(Arc::clone(&app)));
    // Without agents, every run would fail. They wait until this computer runs agents again.
    if !app.client {
        app.tasks.spawn(schedules::run(Arc::clone(&app)));
        app.tasks.spawn(schedules::door(Arc::clone(&app)));
    }
    app.tasks.spawn(problems::run(Arc::clone(&app)));
    // Small messages must not wait for the previous one to be confirmed.
    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            log(format_args!("cannot turn off send delay: {error}"));
        }
    });
    let server = axum::serve(listener, http::router(&app))
        .with_graceful_shutdown(stop.clone().cancelled_owned());
    let server = tokio::spawn(server.into_future());
    let ended = wait_for_signal()?;
    writeln!(std::io::stdout(), "{ready}")?;

    ended.await;
    stop.cancel();
    // Without it, the next server takes the last event for the end.
    if let Ok(noted) = app.store.write(store::note_end) {
        let _ = noted.await;
    }
    app.tasks.close();
    // The store needs no closing: everything that an app has seen is on disk.
    let tasks = tokio::time::timeout(STOP_TIME, app.tasks.wait()).await;
    tasks.map_err(|_| anyhow!("some terminals or agents did not end in time"))?;
    // A connection ends with its last answer. Someone who has stopped reading never gets that far,
    // and that is no fault of this server.
    match tokio::time::timeout(LAST_ANSWERS, server).await {
        Ok(result) => Ok(result??),
        Err(_) => Ok(()),
    }
}

/// Listens from the moment of the call, and ends at the first request to stop.
fn wait_for_signal() -> Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
            _ = hangup.recv() => {}
        }
    })
}

/// Makes sure that one process at a time uses the folder: event numbers have a single author.
fn lock_folder(folder: &Path) -> Result<File> {
    std::fs::create_dir_all(folder)?;
    let lock = File::create(folder.join("lock"))?;
    // A server that was just killed keeps its lock until its last write to disk ends.
    let deadline = Instant::now() + LOCK_TIME;
    while lock.try_lock().is_err() {
        if Instant::now() > deadline {
            bail!("another ade-daemon uses {}", folder.display());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(lock)
}

/// `N` random bytes from the system, as hexadecimal text.
fn random_hex<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("no random numbers: {error}"))?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Only small letters, so that there is one way to write the same bytes.
fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let text = text.as_bytes();
    if text.len() != N * 2 {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, [high, low]) in bytes.iter_mut().zip(text.as_chunks().0) {
        *byte = digit(*high)? * 16 + digit(*low)?;
    }
    Some(bytes)
}

/// Short, but unlikely to repeat. It needs no secrecy.
fn random_id() -> String {
    // The system gives random numbers on every platform that this server runs on.
    random_hex::<8>().expect("random numbers from the system")
}

/// Writes to standard error. Unlike `eprintln!`, it does not panic when nobody reads it.
fn log(message: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr(), "{message}");
}
