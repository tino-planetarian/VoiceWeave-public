//! The API keys, in the Windows Credential Manager: never in the settings file or logs.

use super::Provider;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

/// The name of the key's entry.
fn entry(provider: Provider) -> Vec<u16> {
    super::wide(match provider {
        Provider::OpenAi => "VoiceWeave/openai-api-key",
        Provider::Anthropic => "VoiceWeave/anthropic-api-key",
        Provider::Groq => "VoiceWeave/groq-api-key",
    })
}

pub fn save_key(provider: Provider, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() || key.len() > 512 || key.chars().any(char::is_whitespace) {
        return Err("APIキーの形式が正しくありません".into());
    }
    let mut name = entry(provider);
    let mut user = super::wide("VoiceWeave");
    let mut blob = key.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: user.as_mut_ptr(),
        ..Default::default()
    };
    let saved = unsafe { CredWriteW(&credential, 0) } != 0;
    blob.fill(0);
    if saved {
        Ok(())
    } else {
        Err("APIキーをWindowsの資格情報に保存できませんでした".into())
    }
}

pub fn load_key(provider: Provider) -> Option<String> {
    let name = entry(provider);
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
        return None;
    }
    let key = unsafe {
        let blob = std::slice::from_raw_parts(
            (*credential).CredentialBlob,
            (*credential).CredentialBlobSize as usize,
        );
        let key = String::from_utf8(blob.to_vec()).ok();
        CredFree(credential as *const _);
        key
    };
    key.filter(|key| !key.is_empty())
}

pub fn has_key(provider: Provider) -> bool {
    load_key(provider).is_some()
}

/// Remove the saved key. A key that was not there counts as removed; any other failure,
/// or a key still readable afterwards, is an error (review 2026-12, N-07: a failed
/// deletion was reported as done).
pub fn delete_key(provider: Provider) -> Result<(), String> {
    let name = entry(provider);
    let deleted = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0;
    let error = if deleted {
        0
    } else {
        unsafe { GetLastError() }
    };
    deletion_result(deleted, error, has_key(provider))
}

/// An error unless the key is gone; "not found" means there was none to delete.
fn deletion_result(deleted: bool, error: u32, still_there: bool) -> Result<(), String> {
    if still_there || !(deleted || error == ERROR_NOT_FOUND) {
        return Err(
            "APIキーを削除できませんでした。Windowsの資格情報マネージャーで確かめてください".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_deletion_succeeds_only_when_the_key_is_gone() {
        assert!(deletion_result(true, 0, false).is_ok());
        // There was no key to delete.
        assert!(deletion_result(false, ERROR_NOT_FOUND, false).is_ok());
        // Refused (for example access denied), or still readable afterwards.
        assert!(deletion_result(false, 5, true).is_err());
        assert!(deletion_result(false, 5, false).is_err());
        assert!(deletion_result(true, 0, true).is_err());
    }

    #[test]
    fn malformed_keys_are_refused_before_saving() {
        assert!(save_key(Provider::OpenAi, "").is_err());
        assert!(save_key(Provider::OpenAi, "sk abc").is_err());
    }
}
