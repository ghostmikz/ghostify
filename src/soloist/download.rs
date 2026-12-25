//! Downloads the player and unpacks it.
use super::*;

const MAX_ARCHIVE_BYTES: usize = 80 << 20;
const MAX_FILE_BYTES: u64 = 160 << 20;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Build {
    pub version: String,
    pub built: u64,
    pub digest: String,
    pub checked: u64,
}

pub async fn download(
    http: &reqwest::Client,
    builds: &Path,
    progress: impl Fn(f32),
) -> Result<Build> {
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

pub async fn install(bytes: Vec<u8>, stage: &Path, builds: &Path) -> Result<Build> {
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

pub fn read_version(text: &str) -> Result<(String, u64)> {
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
