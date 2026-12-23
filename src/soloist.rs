//! Runs Spotify's Soloist player as a child process and restarts it when it stops. It plays
//! directly to the desktop's audio output and is controlled over a local websocket.
use crate::{
    model::{Playback, Repeat, Track},
    platform,
    spotify::Backoff,
    store,
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
};
use tokio_tungstenite::tungstenite::{self, Message};

const MAX_ARCHIVE_BYTES: usize = 80 << 20;
const MAX_FILE_BYTES: u64 = 160 << 20;
const SECONDS_PER_DAY: u64 = 86_400;
/// A starting player says it's signed out until it has restored the last sign-in.
const SIGN_IN_WAIT: Duration = Duration::from_secs(5);
/// Pausing takes a moment, and until then the player still reports that it's playing.
const PLAY_PAUSE_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    NeedsKey,
    Downloading(f32),
    Starting,
    Pairing(String),
    Ready,
    Restarting,
    Failed(String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Play,
    Pause,
    Next,
    Previous,
    Seek(u64),
    Volume(u8),
    Shuffle(bool),
    Repeat(Repeat),
    PlayUri(String),
    Enqueue(String),
    Activate,
    SetKey(String),
    Configure(Prefs),
    /// Restarts a failed player without waiting for the backoff.
    Retry,
    Quit,
}
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "at most a few events are in flight"
)]
pub enum Event {
    Status(Status),
    KeySaved,
    State(Playback),
    Queue(Vec<Track>),
    Pid(Option<u32>),
    Problem(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub name: String,
    pub volume: u8,
    pub quality: Option<u8>,
    pub normalize: bool,
    pub key_saved: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Build {
    version: String,
    built: u64,
    digest: String,
    checked: u64,
}

pub fn device_name() -> String {
    let host = platform::computer_name();
    if host.is_empty() {
        "Ghostify".into()
    } else {
        format!("Ghostify ({host})")
    }
}
fn unix_time() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

pub struct Player {
    /// Holds the builds, Soloist's data and its log.
    pub root: PathBuf,
    pub http: reqwest::Client,
    pub prefs: Prefs,
    pub commands: UnboundedReceiver<Cmd>,
    pub events: UnboundedSender<Event>,
    /// Overrides the downloaded player in tests.
    pub program: Option<PathBuf>,
}
#[derive(Debug, PartialEq)]
enum ExitReason {
    Quit,
    Restart,
    Expired,
    Crashed,
}
impl ExitReason {
    fn from_status(status: std::process::ExitStatus) -> Self {
        const BUILD_EXPIRED: i32 = 10;
        if status.code() == Some(BUILD_EXPIRED) {
            Self::Expired
        } else {
            Self::Crashed
        }
    }
}

enum Step {
    Continue,
    Reconnect,
    Exit(ExitReason),
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

impl Player {
    fn send_event(&self, event: Event) {
        let _ = self.events.send(event);
    }
    fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    pub async fn run(mut self) {
        let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));
        let mut force_download = false;
        loop {
            if !self.prefs.key_saved {
                self.send_event(Event::Status(Status::NeedsKey));
                match self.commands.recv().await {
                    None | Some(Cmd::Quit) => return,
                    Some(Cmd::Configure(prefs)) => {
                        self.prefs = Prefs {
                            key_saved: self.prefs.key_saved,
                            ..prefs
                        }
                    }
                    Some(Cmd::SetKey(key)) => {
                        if let Err(error) = self.save_key(&key).await {
                            self.send_event(Event::Status(Status::Failed(format!("{error:#}"))));
                            self.send_event(Event::Problem(format!("{error:#}")));
                        }
                    }
                    Some(_) => self.send_event(Event::Problem("Set up the player first.".into())),
                }
                continue;
            }
            let started = Instant::now();
            let end = match self.ensure_program(force_download).await {
                Ok(program) => {
                    force_download = false;
                    self.send_event(Event::Status(match backoff.failures() {
                        0 => Status::Starting,
                        1 | 2 => Status::Restarting,
                        _ => Status::Failed("Spotify's player keeps stopping.".into()),
                    }));
                    let end = self.run_once(&program).await;
                    self.send_event(Event::Pid(None));
                    end
                }
                Err(error) => Err(error),
            };
            match end {
                Ok(ExitReason::Quit) => return,
                Ok(ExitReason::Restart) => {
                    backoff.reset();
                    continue;
                }
                Ok(ExitReason::Expired) => {
                    log::info!("This Soloist build has expired");
                    force_download = true;
                }
                Ok(ExitReason::Crashed) => {}
                Err(error) => {
                    log::warn!("Player: {error:#}");
                    self.send_event(Event::Status(Status::Failed(format!("{error:#}"))));
                }
            }
            if started.elapsed() > Duration::from_secs(60) {
                backoff.reset();
            }
            let wait = backoff.next_delay();
            log::info!("Starting the player again in {} s", wait.as_secs());
            if !self.wait_before_restart(wait, &mut backoff).await {
                return;
            }
        }
    }

    /// Waits for the next attempt; most commands cut the wait short. Returns false to quit.
    async fn wait_before_restart(&mut self, wait: Duration, backoff: &mut Backoff) -> bool {
        let restart_at = tokio::time::Instant::now() + wait;
        while let Ok(cmd) = tokio::time::timeout_at(restart_at, self.commands.recv()).await {
            match cmd {
                None | Some(Cmd::Quit) => return false,
                Some(Cmd::Volume(volume)) => {
                    self.prefs.volume = volume;
                    continue;
                }
                Some(Cmd::Configure(prefs)) => self.prefs = prefs,
                Some(Cmd::SetKey(key)) => {
                    if let Err(error) = self.save_key(&key).await {
                        self.send_event(Event::Problem(format!("{error:#}")));
                        continue;
                    }
                }
                Some(Cmd::Retry) => backoff.reset(),
                Some(_) => {}
            }
            break;
        }
        true
    }

    /// Passes the key over stdin, because command lines are visible to other programs.
    async fn save_key(&mut self, key: &str) -> Result<()> {
        let key = key.trim();
        ensure!(
            !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
            "That doesn't look like a Soloist key."
        );
        let program = self.ensure_program(false).await?;
        platform::private_dir(&self.data_dir())?;
        let mut command = Command::new(program);
        platform::hide_console(&mut command);
        let mut child = command
            .arg("setup-api-key")
            .arg("--data-dir")
            .arg(self.data_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("The player couldn't start")?;
        child
            .stdin
            .take()
            .context("no stdin")?
            .write_all(format!("{key}\n").as_bytes())
            .await?;
        let output = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
            .await
            .context("The player took too long")??;
        ensure!(output.status.success(), "Soloist didn't accept the key.");
        self.prefs.key_saved = true;
        self.send_event(Event::KeySaved);
        Ok(())
    }

    async fn ensure_program(&self, force: bool) -> Result<PathBuf> {
        if let Some(program) = &self.program {
            return Ok(program.clone());
        }
        let builds = self.root.join("builds");
        platform::private_dir(&builds)?;
        let current: Build = store::load_json(&builds.join("current.json"));
        let path = builds.join(&current.digest).join(platform::PLAYER_FILE);
        let at = unix_time().as_secs();
        let usable = !current.digest.is_empty()
            && at < current.built + 90 * SECONDS_PER_DAY
            && path.is_file();
        if usable && !force {
            // Download the new build in the background and use it at the next start.
            if at > current.built + 60 * SECONDS_PER_DAY && at > current.checked + SECONDS_PER_DAY {
                store::save_json(
                    &builds.join("current.json"),
                    &Build {
                        checked: at,
                        ..current
                    },
                );
                let (http, builds) = (self.http.clone(), builds.clone());
                tokio::spawn(async move {
                    match download(&http, &builds, |_| {}).await {
                        Ok(_) => log::info!("A newer Soloist is ready for the next start"),
                        Err(error) => log::warn!("Couldn't update Soloist: {error:#}"),
                    }
                });
            }
            return Ok(path);
        }
        self.send_event(Event::Status(Status::Downloading(0.0)));
        let tx = self.events.clone();
        let build = download(&self.http, &builds, move |part| {
            let _ = tx.send(Event::Status(Status::Downloading(part)));
        })
        .await
        .context("Couldn't download the player from Spotify")?;
        Ok(builds.join(build.digest).join(platform::PLAYER_FILE))
    }

    fn spawn_player(&self, program: &Path) -> Result<Child> {
        let data = self.data_dir();
        platform::private_dir(&data)?;
        for file in ["ws.addr", "ws.port"] {
            let _ = std::fs::remove_file(data.join(file));
        }
        write_prefs(&data, &self.prefs);
        let log = std::fs::File::create(self.root.join("soloist.log"))?;
        let mut command = Command::new(program);
        command
            .args([
                "--device-name",
                &self.prefs.name,
                "--ws",
                "127.0.0.1:0",
                "--cache-size",
                "1024",
            ])
            .args(["--initial-volume", &self.prefs.volume.to_string()])
            .arg("--data-dir")
            .arg(&data)
            .arg("--cache-dir")
            .arg(data.join("cache"))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .kill_on_drop(true);
        platform::spawn_player(&mut command).context("The player couldn't start")
    }

    async fn run_once(&mut self, program: &Path) -> Result<ExitReason> {
        let mut child = self.spawn_player(program)?;
        self.send_event(Event::Pid(child.id()));
        let end = self.drive_connection(&mut child).await;
        if matches!(child.try_wait(), Ok(None)) {
            if let Some(pid) = child.id() {
                platform::ask_to_stop(pid);
            }
            if tokio::time::timeout(Duration::from_secs(3), child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        }
        end
    }

    async fn drive_connection(&mut self, child: &mut Child) -> Result<ExitReason> {
        let Some(port) = self.wait_for_port(child).await? else {
            return Ok(ExitReason::Expired);
        };
        let mut connection = Connection::open(port).await?;
        let mut dropped_at: Option<Instant> = None;
        let mut tick = tokio::time::interval(Duration::from_secs(20));
        loop {
            let refresh_at = connection.refresh_at;
            let step = tokio::select! {
                exit = child.wait() => {
                    let exit = exit?;
                    log::warn!("Soloist stopped: {exit}");
                    return Ok(ExitReason::from_status(exit));
                }
                cmd = self.commands.recv() => match cmd {
                    Some(cmd) => self.handle_command(&mut connection, cmd).await,
                    None => return Ok(ExitReason::Quit),
                },
                _ = tokio::time::sleep_until(refresh_at.unwrap_or_else(tokio::time::Instant::now)),
                    if refresh_at.is_some() => connection.refresh().await,
                _ = tick.tick() => self.poll_state(&mut connection).await?,
                message = connection.socket.next() => {
                    self.handle_socket_message(&mut connection, message).await
                }
            };
            match step {
                Step::Continue => {}
                Step::Exit(reason) => return Ok(reason),
                Step::Reconnect => {
                    if dropped_at.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
                        bail!("The player keeps dropping its connection");
                    }
                    dropped_at = Some(Instant::now());
                    connection.reconnect(port).await?;
                }
            }
        }
    }

    /// `None` means the build has expired and a new one is needed.
    async fn wait_for_port(&self, child: &mut Child) -> Result<Option<u16>> {
        let port_file = self.data_dir().join("ws.port");
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            if let Some(exit) = child.try_wait()? {
                log::warn!("Soloist stopped while starting: {exit}");
                if ExitReason::from_status(exit) == ExitReason::Expired {
                    return Ok(None);
                }
                bail!("The player stopped while starting ({exit})");
            }
            let port = std::fs::read_to_string(&port_file)
                .ok()
                .and_then(|text| text.trim().parse::<u16>().ok())
                .filter(|port| *port != 0);
            if let Some(port) = port {
                return Ok(Some(port));
            }
            ensure!(
                Instant::now() < deadline,
                "The player took too long to start"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn poll_state(&mut self, connection: &mut Connection) -> Result<Step> {
        if !connection.logged_in && key_refused(&self.root.join("soloist.log")) {
            self.prefs.key_saved = false;
            bail!("Spotify didn't accept the Soloist key. Paste it again.");
        }
        let command = if connection.logged_in {
            "get_state"
        } else {
            "get_auth_state"
        };
        Ok(connection.send_all([json!({"command": command})]).await)
    }

    async fn handle_command(&mut self, connection: &mut Connection, cmd: Cmd) -> Step {
        match cmd {
            Cmd::Quit => Step::Exit(ExitReason::Quit),
            Cmd::Configure(prefs) => {
                let needs_restart =
                    (prefs.quality, prefs.normalize) != (self.prefs.quality, self.prefs.normalize);
                self.prefs = prefs;
                if needs_restart {
                    Step::Exit(ExitReason::Restart)
                } else {
                    Step::Continue
                }
            }
            Cmd::SetKey(key) => match self.save_key(&key).await {
                Ok(()) => Step::Exit(ExitReason::Restart),
                Err(error) => {
                    self.send_event(Event::Problem(format!("{error:#}")));
                    Step::Continue
                }
            },
            Cmd::Retry => Step::Continue,
            _ if !connection.logged_in => {
                self.send_event(Event::Problem(
                    "The player isn't connected to Spotify yet.".into(),
                ));
                Step::Continue
            }
            cmd => {
                if let Cmd::Volume(volume) = cmd {
                    self.prefs.volume = volume;
                }
                connection.expect_after(&cmd);
                let step = connection.send_all(command_messages(&cmd)).await;
                connection.schedule_refresh(Duration::from_millis(120));
                step
            }
        }
    }

    async fn handle_socket_message(
        &mut self,
        connection: &mut Connection,
        message: Option<Result<Message, tungstenite::Error>>,
    ) -> Step {
        let text = match message {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(_)) | Err(_)) | None => return Step::Reconnect,
            Some(Ok(_)) => return Step::Continue,
        };
        let message: Value = serde_json::from_str(&text).unwrap_or_default();
        match message["type"].as_str().unwrap_or_default() {
            "auth_state" => {
                let logged_in = message["logged_in"].as_bool().unwrap_or(false);
                return self.handle_auth_state(connection, logged_in).await;
            }
            "playback_state" => {
                let now_ms = unix_time().as_millis() as u64;
                let state = Playback::from_soloist(&message, now_ms);
                if connection.is_outdated(&state) {
                    connection.schedule_refresh(Duration::from_millis(120));
                } else {
                    self.send_event(Event::State(state));
                }
            }
            "queue_changed" if message["upcoming"].is_array() => {
                let tracks = message["upcoming"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| Track::from_soloist(&entry["item"]))
                    .take(200)
                    .collect();
                self.send_event(Event::Queue(tracks));
            }
            "error" => {
                let reason = message["message"].as_str().unwrap_or("no reason given");
                log::warn!("Soloist refused a command: {reason}");
                connection.expected = None;
                self.send_event(Event::Problem("The player couldn't do that.".into()));
            }
            kind if kind.ends_with("_changed") || kind == "position_sync" => {
                connection.queue_outdated |= matches!(
                    kind,
                    "queue_changed" | "track_changed" | "options_changed" | "context_changed"
                );
                // Events come in bursts; one read afterwards covers them all.
                connection.schedule_refresh(Duration::from_millis(60));
            }
            _ => {}
        }
        Step::Continue
    }

    async fn handle_auth_state(&mut self, connection: &mut Connection, logged_in: bool) -> Step {
        if !logged_in {
            let since = *connection.signed_out_since.get_or_insert_with(Instant::now);
            if since.elapsed() < SIGN_IN_WAIT {
                connection.schedule_refresh(Duration::from_millis(300));
            } else {
                connection.was_pairing = true;
                self.send_event(Event::Status(Status::Pairing(self.prefs.name.clone())));
            }
            connection.logged_in = false;
            return Step::Continue;
        }
        connection.signed_out_since = None;
        if !connection.logged_in {
            // A fresh sign-in resets the sound settings, and Soloist only reads ours at start.
            if connection.was_pairing && (self.prefs.quality.is_some() || !self.prefs.normalize) {
                tokio::time::sleep(Duration::from_secs(2)).await;
                return Step::Exit(ExitReason::Restart);
            }
            self.send_event(Event::Status(Status::Ready));
            connection.queue_outdated = true;
            connection.refresh_at = Some(tokio::time::Instant::now());
        }
        connection.logged_in = true;
        Step::Continue
    }
}

struct Connection {
    socket: Socket,
    logged_in: bool,
    signed_out_since: Option<Instant>,
    was_pairing: bool,
    /// Whether music should be playing after the last click, and when that was.
    expected: Option<(bool, Instant)>,
    refresh_at: Option<tokio::time::Instant>,
    queue_outdated: bool,
}
impl Connection {
    async fn open(port: u16) -> Result<Self> {
        let mut socket = connect(port).await?;
        send_message(&mut socket, json!({"command": "get_auth_state"})).await?;
        Ok(Self {
            socket,
            logged_in: false,
            signed_out_since: None,
            was_pairing: false,
            expected: None,
            refresh_at: None,
            queue_outdated: true,
        })
    }

    async fn reconnect(&mut self, port: u16) -> Result<()> {
        self.socket = connect(port).await?;
        self.queue_outdated = true;
        self.refresh_at = Some(tokio::time::Instant::now());
        send_message(&mut self.socket, json!({"command": "get_auth_state"})).await
    }

    async fn send_all(&mut self, messages: impl IntoIterator<Item = Value>) -> Step {
        let mut failed = false;
        for message in messages {
            failed |= send_message(&mut self.socket, message).await.is_err();
        }
        if failed {
            Step::Reconnect
        } else {
            Step::Continue
        }
    }

    fn expect_after(&mut self, cmd: &Cmd) {
        self.expected = match cmd {
            Cmd::Play => Some((true, Instant::now())),
            Cmd::Pause => Some((false, Instant::now())),
            Cmd::Volume(_) | Cmd::Seek(_) => self.expected,
            _ => None,
        };
    }
    fn is_outdated(&self, state: &Playback) -> bool {
        self.expected
            .is_some_and(|(playing, at)| playing != state.playing && at.elapsed() < PLAY_PAUSE_WAIT)
    }

    fn schedule_refresh(&mut self, delay: Duration) {
        self.refresh_at
            .get_or_insert(tokio::time::Instant::now() + delay);
    }

    async fn refresh(&mut self) -> Step {
        self.refresh_at = None;
        if !self.logged_in {
            return self.send_all([json!({"command": "get_auth_state"})]).await;
        }
        let mut messages = vec![json!({"command": "get_state"})];
        if std::mem::take(&mut self.queue_outdated) {
            messages.push(json!({"command": "get_queue", "limit": 0}));
        }
        self.send_all(messages).await
    }
}

async fn connect(port: u16) -> Result<Socket> {
    let connect = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}"));
    Ok(tokio::time::timeout(Duration::from_secs(5), connect)
        .await
        .context("The player didn't answer")??
        .0)
}
async fn send_message(socket: &mut Socket, mut body: Value) -> Result<()> {
    body["type"] = json!("command");
    tokio::time::timeout(
        Duration::from_secs(5),
        socket.send(Message::Text(body.to_string().into())),
    )
    .await??;
    Ok(())
}
fn command_messages(cmd: &Cmd) -> Vec<Value> {
    let one = |body| vec![body];
    match cmd {
        Cmd::Play => one(json!({"command":"play"})),
        Cmd::Pause => one(json!({"command":"pause"})),
        Cmd::Next => one(json!({"command":"skip_next"})),
        Cmd::Previous => one(json!({"command":"skip_prev"})),
        Cmd::Seek(ms) => one(json!({"command":"seek","position_ms":ms})),
        Cmd::Volume(v) => one(json!({"command":"set_volume","volume":v.min(&100)})),
        Cmd::Shuffle(on) => one(json!({"command":"set_shuffle","enabled":on})),
        Cmd::Repeat(mode) => vec![
            json!({"command":"set_repeat_track","enabled":*mode == Repeat::Track}),
            json!({"command":"set_repeat_context","enabled":*mode == Repeat::Context}),
        ],
        Cmd::PlayUri(uri) => one(json!({"command":"play","uri":uri})),
        Cmd::Enqueue(uri) => one(json!({"command":"add_to_queue","uri":uri})),
        Cmd::Activate => one(json!({"command":"activate"})),
        Cmd::SetKey(_) | Cmd::Configure(_) | Cmd::Retry | Cmd::Quit => vec![],
    }
}
fn key_refused(log: &Path) -> bool {
    std::fs::read_to_string(log).is_ok_and(|text| text.contains("make sure the API key is valid"))
}

/// Soloist reads Spotify's usual preference keys from its data folder.
fn write_prefs(data: &Path, prefs: &Prefs) {
    let settings = data.join("settings");
    let _ = std::fs::create_dir_all(&settings);
    let users = std::fs::read_dir(settings.join("Users"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|u| u.path().join("prefs"))
        .filter(|p| p.is_file());
    for path in std::iter::once(settings.join("prefs")).chain(users) {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = merge_prefs(&old, prefs);
        if new != old
            && let Err(error) = store::write_atomic(&path, new.as_bytes())
        {
            log::warn!("Couldn't set the sound quality: {error}");
        }
    }
}
fn merge_prefs(old: &str, prefs: &Prefs) -> String {
    let quality = prefs
        .quality
        .filter(|q| (2..=5).contains(q))
        .map(|q| q.to_string());
    let ours = [
        ("audio.play_bitrate_enumeration", quality.clone()),
        ("audio.play_bitrate_non_metered_enumeration", quality),
        ("audio.normalize_v2", Some(prefs.normalize.to_string())),
    ];
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| !ours.iter().any(|(k, _)| l.split('=').next() == Some(k)))
        .map(str::to_owned)
        .collect();
    lines.extend(
        ours.into_iter()
            .filter_map(|(k, v)| Some(format!("{k}={}", v?))),
    );
    lines.join("\n") + "\n"
}

async fn download(http: &reqwest::Client, builds: &Path, progress: impl Fn(f32)) -> Result<Build> {
    let mut response = http
        .get(platform::PLAYER_URL)
        .timeout(Duration::from_secs(300))
        .send()
        .await?
        .error_for_status()?;
    let total = response.content_length().unwrap_or(0);
    let mut bytes = Vec::new();
    let mut told = Instant::now();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= MAX_ARCHIVE_BYTES,
            "The download is far too big"
        );
        bytes.extend_from_slice(&chunk);
        if told.elapsed() > Duration::from_millis(100) {
            told = Instant::now();
            progress(bytes.len() as f32 / total.max(1) as f32);
        }
    }
    let stage = builds.join(format!("staging-{:016x}", rand::random::<u64>()));
    let result = install(bytes, &stage, builds).await;
    let _ = std::fs::remove_dir_all(&stage);
    result
}
async fn install(bytes: Vec<u8>, stage: &Path, builds: &Path) -> Result<Build> {
    platform::private_dir(stage)?;
    let program = stage.join(platform::PLAYER_FILE);
    let to = program.clone();
    let digest = tokio::task::spawn_blocking(move || unpack(&bytes, &to)).await??;
    let mut command = Command::new(&program);
    platform::hide_console(&mut command);
    let version = command.arg("--version").kill_on_drop(true).output();
    let output = tokio::time::timeout(Duration::from_secs(10), version).await??;
    ensure!(
        output.status.success(),
        "The downloaded player doesn't run on this computer"
    );
    let (version, built) = read_version(&String::from_utf8_lossy(&output.stdout))?;
    let at = unix_time().as_secs();
    ensure!(
        at < built + 90 * SECONDS_PER_DAY,
        "Spotify's current build has expired. Is the computer's date right?"
    );
    let build = Build {
        version,
        built,
        digest,
        checked: at,
    };
    let home = builds.join(&build.digest);
    if !home.join(platform::PLAYER_FILE).is_file() {
        let _ = std::fs::remove_dir_all(&home);
        std::fs::rename(stage, &home)?;
    }
    store::save_json(&builds.join("current.json"), &build);
    log::info!("Installed Soloist {}", build.version);
    Ok(build)
}
fn unpack(archive: &[u8], to: &Path) -> Result<String> {
    let program = platform::unpack_player(archive, MAX_FILE_BYTES)?;
    std::fs::write(to, &program)?;
    platform::make_runnable(to)?;
    Ok(Sha256::digest(&program)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
fn read_version(text: &str) -> Result<(String, u64)> {
    let words: Vec<_> = text.split_whitespace().collect();
    ensure!(
        words.first() == Some(&"soloist"),
        "Unexpected answer from the player"
    );
    let build = words
        .iter()
        .position(|w| *w == "build")
        .and_then(|i| words.get(i + 1))
        .context("No build date")?;
    Ok((
        words.get(1).context("No version")?.to_string(),
        build.parse()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    pub fn prefs() -> Prefs {
        Prefs {
            name: "Ghostify (test)".into(),
            volume: 33,
            quality: Some(5),
            normalize: true,
            key_saved: true,
        }
    }
    #[test]
    fn preferences_keep_lines_that_are_not_ours() {
        let new = merge_prefs("autologin=1\naudio.normalize_v2=false\n", &prefs());
        assert_eq!(
            new,
            "autologin=1\naudio.play_bitrate_enumeration=5\n\
             audio.play_bitrate_non_metered_enumeration=5\naudio.normalize_v2=true\n"
        );
        assert_eq!(merge_prefs(&new, &prefs()), new);
        let data = std::env::temp_dir().join(format!("ghostify-prefs-{}", std::process::id()));
        std::fs::create_dir_all(data.join("settings/Users/someone")).unwrap();
        std::fs::write(data.join("settings/Users/someone/prefs"), "kept=1\n").unwrap();
        write_prefs(&data, &prefs());
        assert!(
            std::fs::read_to_string(data.join("settings/Users/someone/prefs"))
                .unwrap()
                .starts_with("kept=1\naudio.play_bitrate_enumeration=5\n")
        );
        std::fs::remove_dir_all(&data).unwrap();
        assert!(
            !merge_prefs(
                &new,
                &Prefs {
                    quality: None,
                    ..prefs()
                }
            )
            .contains("bitrate")
        );
    }
    #[test]
    fn version_line_is_understood() {
        assert_eq!(
            read_version("soloist 2.0.0 build 1790000000\n").unwrap(),
            ("2.0.0".into(), 1_790_000_000)
        );
        assert!(read_version("something else").is_err());
    }

    #[cfg(unix)]
    fn is_running(pid: u32) -> bool {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }
    #[cfg(windows)]
    fn is_running(pid: u32) -> bool {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains(&pid.to_string())
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "downloads Soloist from Spotify"]
    async fn real_player_downloads_starts_and_answers() {
        let root = std::env::temp_dir().join(format!("ghostify-real-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (cmd, rx) = mpsc::unbounded_channel();
        let (tx, mut events) = mpsc::unbounded_channel();
        let player = Player {
            root: root.clone(),
            http: reqwest::Client::new(),
            prefs: Prefs {
                key_saved: false,
                ..prefs()
            },
            commands: rx,
            events: tx,
            program: None,
        };
        let task = tokio::spawn(player.run());
        cmd.send(Cmd::SetKey("not-a-real-key".into())).unwrap();
        let mut pid = None;
        tokio::time::timeout(Duration::from_secs(50), async {
            while let Some(event) = events.recv().await {
                if let Event::Pid(p) = event {
                    pid = p;
                }
                if !matches!(event, Event::Status(Status::Downloading(_))) {
                    eprintln!("{event:?}");
                }
                if matches!(event, Event::Status(Status::Pairing(_))) {
                    return;
                }
            }
        })
        .await
        .expect("the player answers over its websocket");
        #[cfg(target_os = "linux")]
        {
            let line = std::fs::read(format!("/proc/{}/cmdline", pid.unwrap())).unwrap();
            assert!(!String::from_utf8_lossy(&line).contains("not-a-real-key"));
        }
        assert!(is_running(pid.unwrap()));
        cmd.send(Cmd::Quit).unwrap();
        tokio::time::timeout(Duration::from_secs(8), task)
            .await
            .unwrap()
            .unwrap();
        assert!(!is_running(pid.unwrap()), "gone after quitting");
        let log = std::fs::read_to_string(root.join("soloist.log")).unwrap();
        assert!(log.contains("shutting down"), "it was killed: {log}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// The pretend player is a shell script.
#[cfg(all(test, unix))]
mod pretend_player_tests {
    use super::{tests::prefs, *};
    use tokio::{net::TcpListener, sync::mpsc};

    struct Rig {
        root: PathBuf,
        cmd: mpsc::UnboundedSender<Cmd>,
        events: mpsc::UnboundedReceiver<Event>,
        server: TcpListener,
        task: tokio::task::JoinHandle<()>,
    }
    /// Runs the supervisor with a script that reports our server's port, then runs `rest`.
    async fn rig(name: &str, key_saved: bool, rest: &str) -> Rig {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ghostify-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let program = root.join("fake");
        let script = format!(
            "#!/bin/sh\nD='{}'\necho \"$@\" >> $D/args\n\
             if [ \"$1\" = setup-api-key ]; then cat > $D/key; exit 0; fi\n\
             echo {port} > $D/data/ws.port\n{rest}\n",
            root.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (cmd, rx) = mpsc::unbounded_channel();
        let (tx, events) = mpsc::unbounded_channel();
        let player = Player {
            root: root.clone(),
            http: reqwest::Client::new(),
            prefs: Prefs {
                key_saved,
                ..prefs()
            },
            commands: rx,
            events: tx,
            program: Some(program),
        };
        Rig {
            root,
            cmd,
            events,
            server,
            task: tokio::spawn(player.run()),
        }
    }
    impl Rig {
        async fn accept(&self) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
            let stream = tokio::time::timeout(Duration::from_secs(10), self.server.accept())
                .await
                .expect("player connected")
                .unwrap()
                .0;
            tokio_tungstenite::accept_async(stream).await.unwrap()
        }
        async fn until(&mut self, want: impl Fn(&Event) -> bool) -> Event {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let event = self.events.recv().await.expect("still running");
                    if want(&event) {
                        return event;
                    }
                }
            })
            .await
            .expect("event in time")
        }
        async fn finish(self) {
            self.cmd.send(Cmd::Quit).unwrap();
            tokio::time::timeout(Duration::from_secs(8), self.task)
                .await
                .expect("quits promptly")
                .unwrap();
            std::fs::remove_dir_all(self.root).unwrap();
        }
    }
    async fn heard(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        command: &str,
    ) -> Value {
        tokio::time::timeout(Duration::from_secs(5), wait_to_hear(socket, command))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("never heard {command}"))
    }
    /// `None` means the connection ended first.
    async fn wait_to_hear(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        command: &str,
    ) -> Option<Value> {
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["command"] == command {
                    return Some(value);
                }
            }
        }
        None
    }
    async fn say(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        value: Value,
    ) {
        socket
            .send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn commands_and_state_flow_both_ways() {
        let mut rig = rig("flow", true, "exec sleep 60").await;
        let mut ws = rig.accept().await;
        heard(&mut ws, "get_auth_state").await;
        rig.cmd.send(Cmd::Next).unwrap();
        rig.until(|e| matches!(e, Event::Problem(_))).await;
        say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
        rig.until(|e| *e == Event::Status(Status::Ready)).await;
        heard(&mut ws, "get_queue").await;
        rig.cmd.send(Cmd::Seek(4200)).unwrap();
        assert_eq!(heard(&mut ws, "seek").await["position_ms"], 4200);
        say(&mut ws, json!({"type":"track_changed"})).await;
        heard(&mut ws, "get_state").await;
        say(
            &mut ws,
            json!({"type":"playback_state","is_active":true,"status":"playing","volume":33}),
        )
        .await;
        let Event::State(state) = rig.until(|e| matches!(e, Event::State(_))).await else {
            panic!()
        };
        assert!(state.playing);
        assert!(
            std::fs::read_to_string(rig.root.join("args"))
                .unwrap()
                .contains("--initial-volume 33")
        );
        rig.finish().await;
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_player_still_restoring_its_sign_in_isnt_asked_to_connect() {
        let mut rig = rig("restore", true, "exec sleep 60").await;
        let mut ws = rig.accept().await;
        for signed_in in [false, false, true] {
            heard(&mut ws, "get_auth_state").await;
            say(&mut ws, json!({"type":"auth_state","logged_in":signed_in})).await;
        }
        rig.until(|e| {
            assert!(!matches!(e, Event::Status(Status::Pairing(_))));
            *e == Event::Status(Status::Ready)
        })
        .await;
        heard(&mut ws, "get_state").await;
        rig.finish().await;
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_player_that_stays_signed_out_is_asked_to_connect() {
        let mut rig = rig("signedout", true, "exec sleep 60").await;
        let mut ws = rig.accept().await;
        tokio::spawn(async move {
            while wait_to_hear(&mut ws, "get_auth_state").await.is_some() {
                say(&mut ws, json!({"type":"auth_state","logged_in":false})).await;
            }
        });
        rig.until(|e| matches!(e, Event::Status(Status::Pairing(_))))
            .await;
        rig.finish().await;
    }
    /// Presses pause while the player goes on reporting `reports`, then the last of them forever.
    async fn state_after_pausing(name: &str, reports: &'static [&'static str]) -> bool {
        let mut rig = rig(name, true, "exec sleep 60").await;
        let mut ws = rig.accept().await;
        say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
        rig.until(|e| *e == Event::Status(Status::Ready)).await;
        rig.cmd.send(Cmd::Pause).unwrap();
        heard(&mut ws, "pause").await;
        tokio::spawn(async move {
            let last = reports.last().unwrap();
            for status in reports.iter().chain(std::iter::repeat(last)) {
                let report = json!({"type":"playback_state","is_active":true,"status":status});
                say(&mut ws, report).await;
                if wait_to_hear(&mut ws, "get_state").await.is_none() {
                    return;
                }
            }
        });
        let Event::State(state) = rig.until(|e| matches!(e, Event::State(_))).await else {
            panic!()
        };
        rig.finish().await;
        state.playing
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_player_still_busy_pausing_doesnt_flip_the_button_back() {
        assert!(!state_after_pausing("pausing", &["playing", "playing", "paused"]).await);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_player_that_wont_pause_is_shown_playing() {
        assert!(state_after_pausing("wontpause", &["playing"]).await);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_connection_is_picked_up_again() {
        let mut rig = rig("drop", true, "exec sleep 60").await;
        let mut ws = rig.accept().await;
        say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
        rig.until(|e| *e == Event::Status(Status::Ready)).await;
        drop(ws);
        let mut ws = rig.accept().await;
        heard(&mut ws, "get_state").await;
        rig.finish().await;
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_crashed_player_comes_back() {
        let mut rig = rig(
            "crash",
            true,
            "if [ ! -e $D/once ]; then touch $D/once; sleep 0.5; exit 1; fi\nexec sleep 60",
        )
        .await;
        drop(rig.accept().await);
        rig.until(|e| *e == Event::Status(Status::Restarting)).await;
        // The first run may have reconnected once before it ended.
        let mut ready = false;
        for _ in 0..3 {
            let mut ws = rig.accept().await;
            if ws
                .send(Message::Text(
                    json!({"type":"auth_state","logged_in":true})
                        .to_string()
                        .into(),
                ))
                .await
                .is_ok()
                && let Ok(Some(_)) =
                    tokio::time::timeout(Duration::from_secs(2), wait_to_hear(&mut ws, "get_state"))
                        .await
            {
                ready = true;
                break;
            }
        }
        assert!(ready);
        rig.finish().await;
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_key_goes_in_by_stdin_and_never_on_the_command_line() {
        let mut rig = rig("key", false, "exec sleep 60").await;
        rig.until(|e| *e == Event::Status(Status::NeedsKey)).await;
        rig.cmd.send(Cmd::SetKey("not a key".into())).unwrap();
        rig.until(|e| matches!(e, Event::Problem(_))).await;
        rig.cmd.send(Cmd::SetKey(" secret-key-1 ".into())).unwrap();
        rig.until(|e| *e == Event::KeySaved).await;
        let _ws = rig.accept().await;
        assert_eq!(
            std::fs::read_to_string(rig.root.join("key")).unwrap(),
            "secret-key-1\n"
        );
        assert!(
            !std::fs::read_to_string(rig.root.join("args"))
                .unwrap()
                .contains("secret-key-1")
        );
        rig.finish().await;
    }
}
