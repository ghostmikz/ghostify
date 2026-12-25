//! Records the player's own PipeWire stream.
use crate::spectrum::AudioTap;
use serde_json::Value;
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

/// `Internal` keeps the desktop from showing its microphone icon.
const RECORDER_PROPERTIES: &str = "{ media.class=Stream/Input/Audio/Internal \
    node.name=ghostify-visualizer node.passive=true node.dont-reconnect=true \
    node.dont-fallback=true }";

async fn find_stream(pid: u32) -> Option<u64> {
    let output = tokio::time::timeout(
        Duration::from_secs(4),
        Command::new("pw-dump").kill_on_drop(true).output(),
    )
    .await
    .ok()?
    .ok()?;
    stream_serial(&serde_json::from_slice(&output.stdout).ok()?, pid)
}

fn stream_serial(dump: &Value, pid: u32) -> Option<u64> {
    let same = |v: &Value| {
        v.as_u64() == Some(pid.into()) || v.as_str().and_then(|s| s.parse().ok()) == Some(pid)
    };
    let objects = dump.as_array()?;
    let props = |o: &'_ Value| o["info"]["props"].clone();
    let clients: Vec<u64> = objects
        .iter()
        .filter(|o| {
            let properties = props(o);
            o["type"] == "PipeWire:Interface:Client"
                && (same(&properties["application.process.id"])
                    || same(&properties["pipewire.sec.pid"]))
        })
        .filter_map(|o| o["id"].as_u64())
        .collect();
    objects.iter().find_map(|o| {
        let properties = props(o);
        let ours = same(&properties["application.process.id"])
            || properties["client.id"]
                .as_u64()
                .is_some_and(|c| clients.contains(&c));
        // The client object has the same media class, but only the node can be recorded.
        (o["type"] == "PipeWire:Interface:Node"
            && properties["media.class"] == "Stream/Output/Audio"
            && ours)
            .then(|| properties["object.serial"].as_u64())?
    })
}

pub async fn record(tap: &AudioTap, pid: u32) -> anyhow::Result<()> {
    let serial = find_stream(pid)
        .await
        .ok_or_else(|| anyhow::anyhow!("no stream yet"))?;
    let mut child = Command::new("pw-record")
        .args(["--target", &serial.to_string(), "--raw"])
        .args(["--format", "f32", "--rate", "48000", "--channels", "2"])
        .args(["--latency", "20ms", "-P", RECORDER_PROPERTIES, "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("no output"))?;
    let mut buffer = vec![0u8; 16_384];
    let mut held = 0;
    loop {
        if !tap.wants(pid) {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(700), out.read(&mut buffer[held..])).await
        {
            Ok(Ok(0)) | Ok(Err(_)) => break,
            Ok(Ok(n)) => {
                held += n;
                let whole = held / 8 * 8;
                tap.push(&buffer[..whole]);
                buffer.copy_within(whole..held, 0);
                held -= whole;
            }
            // No data arrives while paused.
            Err(_) => tap.clear(),
        }
    }
    let _ = child.kill().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Analyzer, SAMPLE_RATE, record_while_watched};
    use serde_json::json;
    use std::{
        f32::consts::PI,
        sync::{Arc, atomic::Ordering},
    };

    #[test]
    fn only_the_players_own_stream_is_picked() {
        let dump = json!([
            {"id": 5, "type": "PipeWire:Interface:Client", "info": {"props": {
                "pipewire.sec.pid": 42,
                "application.process.id": 42,
                "media.class": "Stream/Output/Audio",
                "object.serial": 89,
            }}},
            {"id": 8, "type": "PipeWire:Interface:Node", "info": {"props": {
                "media.class": "Stream/Output/Audio",
                "application.process.id": "7",
                "object.serial": 80,
            }}},
            {"id": 9, "type": "PipeWire:Interface:Node", "info": {"props": {
                "media.class": "Stream/Output/Audio",
                "client.id": 5,
                "object.serial": 90,
            }}},
        ]);
        assert_eq!(stream_serial(&dump, 42), Some(90));
        assert_eq!(stream_serial(&dump, 7), Some(80));
        assert_eq!(stream_serial(&dump, 1), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs PipeWire"]
    async fn real_stream_is_heard_without_being_moved() {
        let properties = "{ factory.name=support.null-audio-sink node.name=ghostify-silent \
            media.class=Audio/Sink object.linger=false audio.position=[FL FR] }";
        let mut sink = Command::new("pw-cli")
            .args(["-m", "create-node", "adapter", properties])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let file = std::env::temp_dir().join(format!("ghostify-tone-{}.wav", std::process::id()));
        let tone: Vec<u8> = (0..48_000 * 12)
            .flat_map(|i| {
                (((2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE).sin() * 16_000.0) as i16)
                    .to_le_bytes()
            })
            .collect();
        let (size, rate) = (tone.len() as u32, 48_000u32);
        let mut wav = [
            b"RIFF".as_slice(),
            &(size + 36).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &[1, 0, 1, 0],
            &rate.to_le_bytes(),
            &(rate * 2).to_le_bytes(),
            &[2, 0, 16, 0],
            b"data",
            &size.to_le_bytes(),
        ]
        .concat();
        wav.extend(tone);
        std::fs::write(&file, wav).unwrap();
        let mut song = Command::new("pw-play")
            .args(["--target", "ghostify-silent"])
            // Otherwise the tone plays at whatever volume the desktop remembers for pw-play.
            .args(["-P", "{ state.restore-props=false }"])
            .arg(&file)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let tap = Arc::new(AudioTap::default());
        tap.pid.store(song.id().unwrap(), Ordering::Relaxed);
        let task = tokio::spawn(record_while_watched(tap.clone()));
        let mut analyzer = Analyzer::default();
        let mut heard = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tap.set_watched(true);
            analyzer.update(&tap, true, 0.05);
            heard |= analyzer.shown.iter().any(|v| *v > 0.6);
        }
        let playing = song.try_wait().unwrap().is_none();
        tokio::time::sleep(Duration::from_millis(2900)).await;
        let quiet = tap.latest().iter().all(|s| *s == 0.0);
        task.abort();
        let _ = song.kill().await;
        let _ = sink.kill().await;
        std::fs::remove_file(file).unwrap();
        assert!(
            heard && playing && quiet,
            "heard {heard}, still playing {playing}, let go {quiet}"
        );
    }
}
