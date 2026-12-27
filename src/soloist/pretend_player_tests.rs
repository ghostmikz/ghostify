//! Tests with a pretend player, which is a shell script.
use super::{tests::prefs, *};
use tokio::{net::TcpListener, sync::mpsc};

struct Rig {
    root: PathBuf,
    cmd: mpsc::UnboundedSender<Cmd>,
    events: mpsc::UnboundedReceiver<Event>,
    server: TcpListener,
    task: tokio::task::JoinHandle<()>,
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

async fn say(socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>, value: Value) {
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

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_replaces_a_player_that_still_runs() {
    let mut rig = rig("restart", true, "exec sleep 60").await;
    let mut ws = rig.accept().await;
    say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
    rig.until(|e| *e == Event::Status(Status::Ready)).await;
    rig.cmd.send(Cmd::Restart).unwrap();
    rig.until(|e| *e == Event::Pid(None)).await;
    let mut ws = rig.accept().await;
    say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
    rig.until(|e| *e == Event::Status(Status::Ready)).await;
    let starts = std::fs::read_to_string(rig.root.join("args")).unwrap();
    assert_eq!(starts.lines().count(), 2);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_volume_set_before_the_player_is_signed_in_arrives_afterwards() {
    let mut rig = rig("volume", true, "exec sleep 60").await;
    let mut ws = rig.accept().await;
    heard(&mut ws, "get_auth_state").await;
    for volume in [60, 70] {
        rig.cmd.send(Cmd::Volume(volume)).unwrap();
    }
    // This one is refused, which shows that the player got the volume before it.
    rig.cmd.send(Cmd::Next).unwrap();
    rig.until(|e| matches!(e, Event::Problem(_))).await;
    say(&mut ws, json!({"type":"auth_state","logged_in":true})).await;
    rig.until(|e| *e == Event::Status(Status::Ready)).await;
    assert_eq!(heard(&mut ws, "set_volume").await["volume"], 70);
    heard(&mut ws, "get_state").await;
    rig.finish().await;
}
