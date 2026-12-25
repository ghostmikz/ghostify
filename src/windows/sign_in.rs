//! The Spotify sign-in, kept in Windows' Credential Manager.
use windows::{
    Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
            CredReadW, CredWriteW,
        },
    },
    core::{HSTRING, PWSTR},
};

const NAME: &str = "Ghostify: Spotify sign-in";

pub async fn read_token() -> anyhow::Result<Option<String>> {
    read(NAME)
}

pub async fn save_token(token: &str) -> anyhow::Result<()> {
    save(NAME, token)
}

pub async fn delete_token() -> anyhow::Result<()> {
    delete(NAME)
}

fn read(name: &str) -> anyhow::Result<Option<String>> {
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        match CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &mut found) {
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
            result => result?,
        }
        let length = (*found).CredentialBlobSize as usize;
        let secret = if length == 0 {
            vec![]
        } else {
            std::slice::from_raw_parts((*found).CredentialBlob, length).to_vec()
        };
        CredFree(found.cast());
        Ok(Some(String::from_utf8(secret)?))
    }
}

fn save(name: &str, token: &str) -> anyhow::Result<()> {
    let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut secret = token.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlob: secret.as_mut_ptr(),
        CredentialBlobSize: secret.len() as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0)? };
    Ok(())
}

fn delete(name: &str) -> anyhow::Result<()> {
    match unsafe { CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None) } {
        Err(error) if error.code() != ERROR_NOT_FOUND.to_hresult() => Err(error.into()),
        _ => Ok(()),
    }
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
