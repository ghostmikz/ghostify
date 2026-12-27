//! Runs Spotify's Soloist player as a child process and restarts it when it stops. It plays
//! directly to the desktop's audio output and is controlled over a local websocket.
mod connection;
mod download;
#[cfg(all(test, unix))]
mod pretend_player_tests;
#[cfg(test)]
mod tests;

use crate::{
    model::{Playback, Repeat, Track},
    platform,
    spotify::Backoff,
    store,
};
use anyhow::{Context, Result, bail, ensure};
use connection::*;
use download::*;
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
    /// Starts the player anew, which also gives it a new connection to Spotify.
    Restart,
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
            Cmd::Restart => Step::Exit(ExitReason::Restart),
            Cmd::Volume(volume) if !connection.logged_in => {
                self.prefs.volume = volume;
                connection.volume_waits = true;
                Step::Continue
            }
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
            connection.logged_in = true;
            connection.queue_outdated = true;
            if std::mem::take(&mut connection.volume_waits) {
                let volume = Cmd::Volume(self.prefs.volume);
                return self.handle_command(connection, volume).await;
            }
            connection.refresh_at = Some(tokio::time::Instant::now());
        }
        Step::Continue
    }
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
