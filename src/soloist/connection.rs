//! The connection to the running player.
use super::*;

pub enum Step {
    Continue,
    Reconnect,
    Exit(ExitReason),
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct Connection {
    pub socket: Socket,
    pub logged_in: bool,
    pub signed_out_since: Option<Instant>,
    pub was_pairing: bool,
    /// Whether music should be playing after the last click, and when that was.
    pub expected: Option<(bool, Instant)>,
    pub refresh_at: Option<tokio::time::Instant>,
    pub queue_outdated: bool,
    /// The volume changed before the player was signed in, when it doesn't take commands.
    pub volume_waits: bool,
}

impl Connection {
    pub async fn open(port: u16) -> Result<Self> {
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
            volume_waits: false,
        })
    }

    pub async fn reconnect(&mut self, port: u16) -> Result<()> {
        self.socket = connect(port).await?;
        self.queue_outdated = true;
        self.refresh_at = Some(tokio::time::Instant::now());
        send_message(&mut self.socket, json!({"command": "get_auth_state"})).await
    }

    pub async fn send_all(&mut self, messages: impl IntoIterator<Item = Value>) -> Step {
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

    pub fn expect_after(&mut self, cmd: &Cmd) {
        self.expected = match cmd {
            Cmd::Play => Some((true, Instant::now())),
            Cmd::Pause => Some((false, Instant::now())),
            Cmd::Volume(_) | Cmd::Seek(_) => self.expected,
            _ => None,
        };
    }

    pub fn is_outdated(&self, state: &Playback) -> bool {
        self.expected
            .is_some_and(|(playing, at)| playing != state.playing && at.elapsed() < PLAY_PAUSE_WAIT)
    }

    pub fn schedule_refresh(&mut self, delay: Duration) {
        self.refresh_at
            .get_or_insert(tokio::time::Instant::now() + delay);
    }

    pub async fn refresh(&mut self) -> Step {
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

pub async fn connect(port: u16) -> Result<Socket> {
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

pub fn command_messages(cmd: &Cmd) -> Vec<Value> {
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
        Cmd::SetKey(_) | Cmd::Configure(_) | Cmd::Retry | Cmd::Restart | Cmd::Quit => vec![],
    }
}
