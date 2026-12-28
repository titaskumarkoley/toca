//! What must stay secret, in the OS credential store, one entry each: `toca:<name>`.

use toca_core::{Error, Result};

/// A stored secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    /// The person's Claude API key.
    Claude,
    /// The address of the Zoho Mail connection, which may hold a key of its own.
    Mail,
}

impl Secret {
    fn target(self) -> &'static str {
        match self {
            Self::Claude => "toca:claude",
            Self::Mail => "toca:mail",
        }
    }

    /// The stored secret, if there is one.
    pub fn get(self) -> Result<Option<String>> {
        imp::read(self.target())
    }

    /// Stores it, replacing any earlier one.
    pub fn set(self, value: &str) -> Result<()> {
        let value = value.trim();
        if value.is_empty() {
            return Err(Error::Other("the key is empty".into()));
        }
        if value.chars().any(char::is_control) {
            return Err(Error::Other("the key contains control characters".into()));
        }
        imp::write(self.target(), value)
    }

    /// Removes it. Returns whether one was stored.
    pub fn delete(self) -> Result<bool> {
        imp::delete(self.target())
    }
}

/// Shows only the start and the last four characters of a key.
pub fn mask(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 12 {
        return "•".repeat(chars.len());
    }
    let head: String = chars[..7].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(windows)]
mod imp {
    use toca_core::{Error, Result};
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PWSTR};

    fn err(what: &str, e: windows::core::Error) -> Error {
        Error::Other(format!("Credential Manager: {what}: {e}"))
    }

    pub fn read(target: &str) -> Result<Option<String>> {
        let name = HSTRING::from(target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` outlives the call; on success `cred` points at a CREDENTIALW that we
        // read once and free with CredFree.
        unsafe {
            match CredReadW(&name, CRED_TYPE_GENERIC, None, &mut cred) {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
                Err(e) => return Err(err("read", e)),
            }
            let c = &*cred;
            if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
                CredFree(cred.cast());
                return Ok(None);
            }
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let value = String::from_utf8(bytes.to_vec());
            CredFree(cred.cast());
            value
                .map(Some)
                .map_err(|_| Error::Other("Credential Manager: stored key is not UTF-8".into()))
        }
    }

    pub fn write(target: &str, value: &str) -> Result<()> {
        let mut name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
        let mut user: Vec<u16> = "toca".encode_utf16().chain(Some(0)).collect();
        let mut blob = value.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            UserName: PWSTR(user.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: every pointer in `cred` points into a local buffer that outlives the call.
        let res = unsafe { CredWriteW(&cred, 0) };
        blob.fill(0);
        res.map_err(|e| err("write", e))
    }

    pub fn delete(target: &str) -> Result<bool> {
        let name = HSTRING::from(target);
        // SAFETY: `name` outlives the call.
        match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(true),
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(false),
            Err(e) => Err(err("delete", e)),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use toca_core::{Error, Result};

    pub fn read(_: &str) -> Result<Option<String>> {
        Ok(None)
    }
    pub fn write(_: &str, _: &str) -> Result<()> {
        Err(Error::Unsupported(
            "storing keys arrives with the macOS and Linux ports",
        ))
    }
    pub fn delete(_: &str) -> Result<bool> {
        Ok(false)
    }
}
