use super::AuthError;

pub(crate) trait Vault: Send + Sync {
    fn read(&self) -> Result<Option<String>, AuthError>;
    fn write(&self, token: &str) -> Result<(), AuthError>;
    fn clear(&self) -> Result<(), AuthError>;
}

pub(crate) struct Keyring(pub String);

impl Keyring {
    fn entry(&self) -> Result<keyring::Entry, AuthError> {
        let service = nuvio_core::paths::CREDENTIAL_SERVICE;
        keyring::Entry::new(service, &format!("refresh:{}", self.0)).map_err(|_| AuthError::Storage)
    }

    /// A refresh token saved under the previous service name (`Nuvio-rs`) is moved to the new
    /// name on first read, so the rename does not sign the account out.
    fn read_previous_service(&self) -> Result<Option<String>, AuthError> {
        if option_env!("NUVIO_APP_NAME").is_some()
            || nuvio_core::paths::CREDENTIAL_SERVICE == nuvio_core::paths::PREVIOUS_APP_DIR_NAME
        {
            return Ok(None);
        }
        let account = format!("refresh:{}", self.0);
        let previous = keyring::Entry::new(nuvio_core::paths::PREVIOUS_APP_DIR_NAME, &account)
            .map_err(|_| AuthError::Storage)?;
        match previous.get_password() {
            Ok(token) => {
                if let Ok(entry) = self.entry() {
                    let _ = entry.set_password(&token);
                }
                let _ = previous.delete_credential();
                Ok(Some(token))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AuthError::Storage),
        }
    }
}

impl Vault for Keyring {
    fn read(&self) -> Result<Option<String>, AuthError> {
        match self.entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => self.read_previous_service(),
            Err(_) => Err(AuthError::Storage),
        }
    }

    fn write(&self, token: &str) -> Result<(), AuthError> {
        self.entry()?.set_password(token).map_err(|_| AuthError::Storage)
    }

    fn clear(&self) -> Result<(), AuthError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AuthError::Storage),
        }
    }
}
