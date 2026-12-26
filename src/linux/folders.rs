//! Where the desktop wants settings and data to be.
use crate::store::Dirs;
use std::path::PathBuf;

/// What the app was called before, which its saved data and sign-in may still be filed under.
pub const OLD_NAME: &str = "ghostly-desktop";

pub fn dirs() -> anyhow::Result<Dirs> {
    let home =
        PathBuf::from(std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME is not set"))?);
    let at = |var: &str, fallback: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(fallback))
    };
    let parents = Dirs {
        config: at("XDG_CONFIG_HOME", ".config"),
        state: at("XDG_STATE_HOME", ".local/state"),
        cache: at("XDG_CACHE_HOME", ".cache"),
    };
    let dirs = join(&parents, "ghostify");
    adopt(&dirs, &join(&parents, OLD_NAME))?;
    Ok(dirs)
}

pub fn pictures_dir() -> anyhow::Result<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let home = home.ok_or_else(|| anyhow::anyhow!("HOME is not set"))?;
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or(home.join(".config"), PathBuf::from);
    let chosen = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    Ok(parse_pictures_dir(&chosen, &home).unwrap_or_else(|| home.join("Pictures")))
}

/// The desktop's list has lines such as `XDG_PICTURES_DIR="$HOME/Зураг"`.
fn parse_pictures_dir(list: &str, home: &std::path::Path) -> Option<PathBuf> {
    let mut lines = list.lines().map(str::trim);
    let value = lines.find_map(|line| line.strip_prefix("XDG_PICTURES_DIR="))?;
    let path = value.trim_matches('"');
    if let Some(inside) = path.strip_prefix("$HOME/") {
        return Some(home.join(inside));
    }
    Some(PathBuf::from(path)).filter(|path| path.is_absolute())
}

fn join(parents: &Dirs, name: &str) -> Dirs {
    Dirs {
        config: parents.config.join(name),
        state: parents.state.join(name),
        cache: parents.cache.join(name),
    }
}

/// Takes over what the app saved under its old name.
fn adopt(new: &Dirs, old: &Dirs) -> anyhow::Result<()> {
    if new.state.exists() || !old.state.exists() {
        return Ok(());
    }
    let Some(_lock) = old.lock_instance() else {
        anyhow::bail!("Ghostly, the old version, is still running. Quit it first.");
    };
    // The state folder goes last, so an interrupted move is picked up again next time.
    for (from, to) in [
        (&old.config, &new.config),
        (&old.cache, &new.cache),
        (&old.state, &new.state),
    ] {
        if from.exists() && !to.exists() {
            std::fs::rename(from, to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_folder_is_the_one_the_desktop_uses() {
        let home = std::path::Path::new("/home/me");
        let find = |list: &str| parse_pictures_dir(list, home);
        let list = "# A comment\nXDG_MUSIC_DIR=\"$HOME/Music\"\nXDG_PICTURES_DIR=\"$HOME/Зураг\"\n";
        assert_eq!(find(list), Some("/home/me/Зураг".into()));
        assert_eq!(find("XDG_PICTURES_DIR=\"/data/p\""), Some("/data/p".into()));
        assert_eq!(find("XDG_PICTURES_DIR=\"odd\""), None);
        assert_eq!(find(""), None);
    }

    #[test]
    fn data_saved_under_the_old_name_is_taken_over_once() {
        let root = std::env::temp_dir().join(format!("ghostify-adopt-{}", std::process::id()));
        let parents = Dirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        };
        let (old, new) = (join(&parents, OLD_NAME), join(&parents, "ghostify"));
        adopt(&new, &old).unwrap();
        assert!(!new.state.exists());
        for dir in [&old.config, &old.state, &old.cache] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("file"), "kept").unwrap();
        }

        let running = old.lock_instance().unwrap();
        assert!(adopt(&new, &old).is_err());
        assert!(old.config.join("file").exists() && !new.config.exists());
        drop(running);

        adopt(&new, &old).unwrap();
        for (old, new) in [
            (&old.config, &new.config),
            (&old.state, &new.state),
            (&old.cache, &new.cache),
        ] {
            assert_eq!(std::fs::read_to_string(new.join("file")).unwrap(), "kept");
            assert!(!old.exists());
        }
        std::fs::create_dir_all(&old.state).unwrap();
        adopt(&new, &old).unwrap();
        assert!(new.state.join("file").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
