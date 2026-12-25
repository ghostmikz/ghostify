//! The Spotify sign-in, kept in the desktop's keyring.
use super::folders::OLD_NAME;

const ATTRIBUTES: [(&str, &str); 2] = sign_in_attributes("ghostify");

const fn sign_in_attributes(app: &str) -> [(&str, &str); 2] {
    [("app", app), ("kind", "spotify-refresh-token")]
}

pub async fn read_token() -> anyhow::Result<Option<String>> {
    if let Some(token) = find_token(&ATTRIBUTES).await? {
        return Ok(Some(token));
    }
    let old_attributes = sign_in_attributes(OLD_NAME);
    let Some(token) = find_token(&old_attributes).await? else {
        return Ok(None);
    };
    save_token(&token).await?;
    oo7::Keyring::new().await?.delete(&old_attributes).await?;
    Ok(Some(token))
}

async fn find_token(attributes: &[(&str, &str); 2]) -> anyhow::Result<Option<String>> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    let Some(item) = keyring.search_items(attributes).await?.into_iter().next() else {
        return Ok(None);
    };
    Ok(Some(String::from_utf8(
        item.secret().await?.as_bytes().to_vec(),
    )?))
}

pub async fn save_token(token: &str) -> anyhow::Result<()> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    keyring
        .create_item("Ghostify: Spotify sign-in", &ATTRIBUTES, token, true)
        .await?;
    Ok(())
}

pub async fn delete_token() -> anyhow::Result<()> {
    oo7::Keyring::new().await?.delete(&ATTRIBUTES).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "needs a throwaway keyring on a bus of its own"]
    async fn a_sign_in_saved_under_the_old_name_still_works() {
        assert_eq!(read_token().await.unwrap(), None);
        let old_attributes = sign_in_attributes(OLD_NAME);
        let keyring = oo7::Keyring::new().await.unwrap();
        keyring.unlock().await.unwrap();
        keyring
            .create_item("old", &old_attributes, "pretend", true)
            .await
            .unwrap();
        for _ in 0..2 {
            assert_eq!(read_token().await.unwrap().as_deref(), Some("pretend"));
            assert_eq!(find_token(&old_attributes).await.unwrap(), None);
        }
        delete_token().await.unwrap();
        assert_eq!(read_token().await.unwrap(), None);
    }
}
