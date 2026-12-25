//! Records only the player's own sound, which macOS can do since version 14.2.
use crate::spectrum::AudioTap;
use anyhow::{Context, Result, ensure};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};
use std::{
    ffi::{CStr, c_void},
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

const FRAME_BYTES: u32 = 8;
const CHECK_EVERY: Duration = Duration::from_millis(700);
/// macOS sometimes lets us listen but sends nothing. Asking again helps.
const SILENT_CHECKS_ALLOWED: u32 = 4;

type CreateTap = unsafe extern "C-unwind" fn(*const AnyObject, *mut AudioObjectID) -> i32;
type DestroyTap = unsafe extern "C-unwind" fn(AudioObjectID) -> i32;

struct Listener {
    tap: Arc<AudioTap>,
    deliveries: AtomicU32,
}

/// A private device that hears nothing but the player. Dropping it takes it apart again.
struct PlayerSound {
    source: AudioObjectID,
    destroy_tap: DestroyTap,
    device: AudioObjectID,
    reader: AudioDeviceIOProcID,
    listener: Box<Listener>,
}

impl PlayerSound {
    fn open(tap: &Arc<AudioTap>, pid: u32) -> Result<Self> {
        // Looked up while running, so that Ghostify also starts on older versions.
        let (create_tap, destroy_tap) = unsafe {
            (
                std::mem::transmute::<*mut c_void, CreateTap>(find(
                    c"AudioHardwareCreateProcessTap",
                )?),
                std::mem::transmute::<*mut c_void, DestroyTap>(find(
                    c"AudioHardwareDestroyProcessTap",
                )?),
            )
        };
        let mut this = Self {
            source: 0,
            destroy_tap,
            device: 0,
            reader: None,
            listener: Box::new(Listener {
                tap: tap.clone(),
                deliveries: AtomicU32::new(0),
            }),
        };
        let processes = NSArray::from_retained_slice(&[NSNumber::new_u32(find_process(pid)?)]);
        let id = NSUUID::new();
        unsafe {
            let wish: Retained<AnyObject> = {
                let wish: objc2::rc::Allocated<AnyObject> =
                    msg_send![class!(CATapDescription), alloc];
                msg_send![wish, initStereoMixdownOfProcesses: &*processes]
            };
            let _: () = msg_send![&wish, setUUID: &*id];
            let _: () = msg_send![&wish, setPrivate: true];
            check(create_tap(&*wish, &mut this.source), "the player's sound")?;
            let device = describe_device(&id.UUIDString());
            let device = &*Retained::as_ptr(&device).cast::<CFDictionary>();
            check(
                AudioHardwareCreateAggregateDevice(device, NonNull::from(&mut this.device)),
                "a private device",
            )?;
            check(
                AudioDeviceCreateIOProcID(
                    this.device,
                    Some(hear),
                    (&raw const *this.listener).cast_mut().cast(),
                    NonNull::from(&mut this.reader),
                ),
                "a reader",
            )?;
            check(AudioDeviceStart(this.device, this.reader), "the recording")?;
        }
        Ok(this)
    }
}

impl Drop for PlayerSound {
    fn drop(&mut self) {
        unsafe {
            if self.reader.is_some() {
                AudioDeviceStop(self.device, self.reader);
                AudioDeviceDestroyIOProcID(self.device, self.reader);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            if self.source != 0 {
                (self.destroy_tap)(self.source);
            }
        }
    }
}

pub async fn record(tap: &Arc<AudioTap>, pid: u32) -> Result<()> {
    let tap = tap.clone();
    let (tell, done) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("recorder".into())
        .spawn(move || {
            let _ = tell.send(capture(&tap, pid));
        })?;
    done.await?
}

fn capture(tap: &Arc<AudioTap>, pid: u32) -> Result<()> {
    let player = PlayerSound::open(tap, pid)?;
    let (mut heard, mut silent_checks) = (0, 0);
    while tap.wants(pid) {
        std::thread::sleep(CHECK_EVERY);
        let now = player.listener.deliveries.load(Ordering::Relaxed);
        if now == heard {
            // No data arrives while paused.
            tap.clear();
            silent_checks += 1;
            ensure!(silent_checks <= SILENT_CHECKS_ALLOWED, "No sound arrives");
        } else {
            silent_checks = 0;
        }
        heard = now;
    }
    Ok(())
}

fn check(status: i32, what: &str) -> Result<()> {
    ensure!(status == 0, "macOS didn't give us {what}: {status}");
    Ok(())
}

fn find(function: &CStr) -> Result<*mut c_void> {
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, function.as_ptr()) };
    ensure!(!found.is_null(), "The visualizer needs macOS 14.2");
    Ok(found)
}

/// Core Audio has its own numbers for programs, and only for those that use sound.
fn find_process(pid: u32) -> Result<AudioObjectID> {
    let question = AudioObjectPropertyAddress {
        mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let (mut process, mut size): (AudioObjectID, _) = (0, size_of::<AudioObjectID>() as u32);
    let status = unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&question),
            size_of::<u32>() as u32,
            (&raw const pid).cast(),
            NonNull::from(&mut size),
            NonNull::from(&mut process).cast(),
        )
    };
    check(status, "the player's number")?;
    (process != 0)
        .then_some(process)
        .context("The player isn't making sound yet")
}

fn describe_device(tap: &NSString) -> Retained<NSDictionary<NSString, AnyObject>> {
    let key = |name: &CStr| NSString::from_str(&name.to_string_lossy());
    let yes = NSNumber::new_bool(true);
    let source = NSDictionary::<NSString, AnyObject>::from_slices(
        &[
            &*key(kAudioSubTapUIDKey),
            &*key(kAudioSubTapDriftCompensationKey),
        ],
        &[tap.as_ref(), yes.as_ref()],
    );
    let sources = NSArray::from_retained_slice(&[source]);
    NSDictionary::from_slices(
        &[
            &*key(kAudioAggregateDeviceNameKey),
            &*key(kAudioAggregateDeviceUIDKey),
            &*key(kAudioAggregateDeviceIsPrivateKey),
            &*key(kAudioAggregateDeviceTapAutoStartKey),
            &*key(kAudioAggregateDeviceTapListKey),
        ],
        &[
            NSString::from_str("Ghostify visualizer").as_ref(),
            NSUUID::new().UUIDString().as_ref(),
            yes.as_ref(),
            yes.as_ref(),
            sources.as_ref(),
        ],
    )
}

unsafe extern "C-unwind" fn hear(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    sound: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    listener: *mut c_void,
) -> i32 {
    let (listener, sound) = unsafe { (&*listener.cast::<Listener>(), sound.as_ref()) };
    let buffer = &sound.mBuffers[0];
    if sound.mNumberBuffers > 0 && !buffer.mData.is_null() && buffer.mNumberChannels == 2 {
        let length = (buffer.mDataByteSize / FRAME_BYTES * FRAME_BYTES) as usize;
        listener
            .tap
            .push(unsafe { std::slice::from_raw_parts(buffer.mData.cast::<u8>(), length) });
        listener.deliveries.fetch_add(1, Ordering::Relaxed);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::{Analyzer, record_while_watched};
    use std::{
        f32::consts::TAU, path::Path, process::Child, ptr::null_mut, sync::Mutex, time::Instant,
    };

    /// macOS can take minutes to let a program listen, and the tone has to outlast that.
    const SECONDS: u32 = 600;

    static LAYOUT: Mutex<Option<String>> = Mutex::new(None);

    /// A plain, loud tone as a WAV file.
    fn write_tone(path: &Path) {
        const RATE: u32 = 8_000;
        let size = RATE * SECONDS * 2;
        let mut file = b"RIFF".to_vec();
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        file.extend(RATE.to_le_bytes());
        file.extend((RATE * 2).to_le_bytes());
        file.extend(b"\x02\0\x10\0data");
        file.extend(size.to_le_bytes());
        for i in 0..RATE * SECONDS {
            let height = (i as f32 * 440.0 / RATE as f32 * TAU).sin() * 0.6;
            file.extend(((height * f32::from(i16::MAX)) as i16).to_le_bytes());
        }
        std::fs::write(path, file).unwrap();
    }

    /// Notes how the sound arrives, also when `hear` wouldn't accept it.
    unsafe extern "C-unwind" fn note_layout(
        _: AudioObjectID,
        _: NonNull<AudioTimeStamp>,
        sound: NonNull<AudioBufferList>,
        _: NonNull<AudioTimeStamp>,
        _: NonNull<AudioBufferList>,
        _: NonNull<AudioTimeStamp>,
        _: *mut c_void,
    ) -> i32 {
        let sound = unsafe { sound.as_ref() };
        let first = &sound.mBuffers[0];
        *LAYOUT.lock().unwrap() = Some(format!(
            "{} buffers, the first with {} channels and {} bytes",
            sound.mNumberBuffers, first.mNumberChannels, first.mDataByteSize
        ));
        0
    }

    /// Goes through the recording step by step, to tell a missing permission from a bug.
    fn explain_recording(song: &mut Child) {
        let ended = song.try_wait().unwrap();
        println!("1. afplay is playing: {}", ended.is_none());
        println!("2. its number: {:?}", find_process(song.id()));
        let tap = Arc::new(AudioTap::default());
        let asked = Instant::now();
        let sound = match PlayerSound::open(&tap, song.id()) {
            Ok(sound) => sound,
            Err(error) => return println!("3. macOS refused: {error}"),
        };
        println!("3. macOS let us listen after {:?}", asked.elapsed());
        let mut reader = None;
        let status = unsafe {
            AudioDeviceCreateIOProcID(
                sound.device,
                Some(note_layout),
                null_mut(),
                NonNull::from(&mut reader),
            )
        };
        let started = unsafe { AudioDeviceStart(sound.device, reader) };
        std::thread::sleep(Duration::from_secs(5));
        println!("4. a second reader: {status}, {started}");
        println!("5. the sound arrives as: {:?}", LAYOUT.lock().unwrap());
        let deliveries = sound.listener.deliveries.load(Ordering::Relaxed);
        let loudest = tap.latest().iter().fold(0.0, |a: f32, b| a.max(b.abs()));
        println!("6. accepted {deliveries} times, loudest {loudest} (silence is 0)");
        let ended = song.try_wait().unwrap();
        println!("7. afplay is still playing: {}", ended.is_none());
        unsafe {
            AudioDeviceStop(sound.device, reader);
            AudioDeviceDestroyIOProcID(sound.device, reader);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a sound card, and permission to record sound"]
    async fn real_sound_of_one_program_is_heard() {
        let file = std::env::temp_dir().join(format!("ghostify-{}.wav", std::process::id()));
        write_tone(&file);
        let mut song = std::process::Command::new("afplay")
            .arg(&file)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let tap = Arc::new(AudioTap::default());
        tap.pid.store(song.id(), Ordering::Relaxed);
        let task = tokio::spawn(record_while_watched(tap.clone()));
        let mut analyzer = Analyzer::default();
        let mut heard = false;
        let started = Instant::now();
        while !heard && started.elapsed() < Duration::from_secs(200) {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tap.set_watched(true);
            analyzer.update(&tap, true, 0.05);
            heard = analyzer.shown.iter().any(|v| *v > 0.3);
        }
        println!(
            "The visualizer moved: {heard}, after {:?}",
            started.elapsed()
        );
        task.abort();
        let mut song = tokio::task::spawn_blocking(move || {
            if !heard {
                explain_recording(&mut song);
            }
            song
        })
        .await
        .unwrap();
        let _ = song.kill();
        let _ = song.wait();
        std::fs::remove_file(&file).unwrap();
        assert!(heard);
    }
}
