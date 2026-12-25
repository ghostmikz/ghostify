//! Tests of the player that need no real one.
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
