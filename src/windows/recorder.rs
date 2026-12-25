//! Records only the player's own sound, which Windows 10 can do since version 2004.
use crate::spectrum::{AudioTap, SAMPLE_RATE};
use std::{
    mem::ManuallyDrop,
    sync::{
        Arc,
        mpsc::{Sender, channel},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
            AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
            IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
        },
        System::{
            Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
            Threading::{CreateEventW, WaitForSingleObject},
            Variant::VT_BLOB,
        },
    },
    core::{IUnknown, Interface, Owned, Ref, Result, implement},
};

const CHANNELS: u16 = 2;
const FRAME_BYTES: u16 = CHANNELS * 4;
const FLOAT_SAMPLES: u16 = 3;
/// In Windows' unit of 100 nanoseconds.
const BUFFER_LENGTH: i64 = 20 * 10_000;

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Opened(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Opened_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

pub async fn record(tap: &Arc<AudioTap>, pid: u32) -> anyhow::Result<()> {
    let tap = tap.clone();
    let (tell, done) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("recorder".into())
        .spawn(move || {
            let _ = tell.send(capture(&tap, pid));
        })?;
    Ok(done.await??)
}

fn capture(tap: &AudioTap, pid: u32) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let client = open_player_sound(pid)?;
        let rate = SAMPLE_RATE as u32;
        let format = WAVEFORMATEX {
            wFormatTag: FLOAT_SAMPLES,
            nChannels: CHANNELS,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(FRAME_BYTES),
            nBlockAlign: FRAME_BYTES,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            BUFFER_LENGTH,
            0,
            &format,
            None,
        )?;
        let ready: Owned<HANDLE> = Owned::new(CreateEventW(None, false, false, None)?);
        client.SetEventHandle(*ready)?;
        let sound: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        while tap.wants(pid) {
            if WaitForSingleObject(*ready, 700) == WAIT_OBJECT_0 {
                read_sound(tap, &sound)?;
            } else {
                // No data arrives while paused.
                tap.clear();
            }
        }
        client.Stop()
    }
}

unsafe fn read_sound(tap: &AudioTap, sound: &IAudioCaptureClient) -> Result<()> {
    unsafe {
        while sound.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            sound.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let length = frames as usize * usize::from(FRAME_BYTES);
            if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                tap.push(&vec![0; length]);
            } else {
                tap.push(std::slice::from_raw_parts(data, length));
            }
            sound.ReleaseBuffer(frames)?;
        }
    }
    Ok(())
}

fn open_player_sound(pid: u32) -> Result<IAudioClient> {
    let mut wish = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let mut wrapped = PROPVARIANT::default();
    unsafe {
        let inner = &mut *wrapped.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: size_of_val(&wish) as u32,
            pBlobData: (&raw mut wish).cast(),
        };
    }
    // It points at `wish`, which Windows must not free.
    let wrapped = ManuallyDrop::new(wrapped);
    let (tell, opened) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Opened(tell).into();
    unsafe {
        let request = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*wrapped),
            &handler,
        )?;
        let _ = opened.recv_timeout(Duration::from_secs(5));
        let (mut result, mut client): (_, Option<IUnknown>) = (windows::core::HRESULT(0), None);
        request.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or_else(windows::core::Error::empty)?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Analyzer, record_while_watched};
    use std::sync::atomic::Ordering;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a sound card"]
    async fn real_sound_of_one_program_is_heard() {
        let script = "$p = New-Object System.Media.SoundPlayer \
            'C:\\Windows\\Media\\Alarm01.wav'; $p.PlaySync(); $p.PlaySync()";
        let mut song = tokio::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let tap = Arc::new(AudioTap::default());
        tap.pid.store(song.id().unwrap(), Ordering::Relaxed);
        let task = tokio::spawn(record_while_watched(tap.clone()));
        let mut analyzer = Analyzer::default();
        let mut heard = false;
        for _ in 0..160 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tap.set_watched(true);
            analyzer.update(&tap, true, 0.05);
            heard |= analyzer.shown.iter().any(|v| *v > 0.3);
        }
        task.abort();
        let _ = song.kill().await;
        assert!(heard);
    }
}
