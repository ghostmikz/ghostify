//! The Spotify sign-in, kept in the Mac's Keychain.
use security_framework::{
    base::Error,
    passwords::{delete_generic_password, get_generic_password, set_generic_password},
};

const NAME: &str = "Ghostify: Spotify sign-in";
const ACCOUNT: &str = "spotify-refresh-token";
const NOT_FOUND: i32 = -25_300;

pub async fn read_token() -> anyhow::Result<Option<String>> {
    // The Mac may ask the user first, which takes as long as it takes.
    tokio::task::spawn_blocking(|| read(NAME)).await?
}

pub async fn save_token(token: &str) -> anyhow::Result<()> {
    let token = token.to_owned();
    tokio::task::spawn_blocking(move || save(NAME, &token)).await?
}

pub async fn delete_token() -> anyhow::Result<()> {
    tokio::task::spawn_blocking(|| delete(NAME)).await?
}

fn unless_missing<T>(result: Result<T, Error>) -> anyhow::Result<Option<T>> {
    match result {
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        result => Ok(Some(result?)),
    }
}

fn read(name: &str) -> anyhow::Result<Option<String>> {
    let found = unless_missing(get_generic_password(name, ACCOUNT))?;
    Ok(found.map(String::from_utf8).transpose()?)
}

fn save(name: &str, token: &str) -> anyhow::Result<()> {
    Ok(set_generic_password(name, ACCOUNT, token.as_bytes())?)
}

fn delete(name: &str) -> anyhow::Result<()> {
    unless_missing(delete_generic_password(name, ACCOUNT)).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_kept_until_it_is_deleted() {
        let name = format!("Ghostify test {}", std::process::id());
        assert_eq!(read(&name).unwrap(), None);
        delete(&name).unwrap();
        for token in ["pretend", "newer"] {
            save(&name, token).unwrap();
            assert_eq!(read(&name).unwrap().as_deref(), Some(token));
        }
        delete(&name).unwrap();
        assert_eq!(read(&name).unwrap(), None);
    }
}
