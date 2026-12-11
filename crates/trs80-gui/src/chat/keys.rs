//! Where the chat's keys are kept: the system keychain, read once per provider and remembered, and the
//! curl transport that carries a request with one.

use super::*;

/// How a request travels, with the key it carries if it carries one: the status and body that came
/// back, or why nothing did.
pub(crate) type Transport =
    Arc<dyn Fn(&Request, Option<&str>) -> Result<(u16, Vec<u8>), String> + Send + Sync>;

/// Where keys are kept. Any of these can be slow, or put up a prompt of the system's, so none is
/// ever called on the window's thread.
pub(crate) trait Keys: Send + Sync {
    fn get(&self, provider: Provider) -> Result<Option<String>, String>;
    fn set(&self, provider: Provider, key: &str) -> Result<(), String>;
    fn forget(&self, provider: Provider) -> Result<(), String>;
    /// Where they are kept, as a person knows it; `None` when a key lasts only until the window
    /// closes.
    fn store(&self) -> Option<&'static str>;
}

/// The system's keychain, and what has been read from it this run.
///
/// Each provider's key is read once and then remembered: on Windows every read starts PowerShell,
/// which takes a second, and one question can take twenty requests.
#[derive(Default)]
pub(super) struct SystemKeys {
    pub(super) keychain: OnceLock<Option<Keychain>>,
    pub(super) known: Mutex<HashMap<Provider, Option<String>>>,
}

impl SystemKeys {
    pub(super) fn keychain(&self) -> Option<&Keychain> {
        self.keychain.get_or_init(Keychain::system).as_ref()
    }

    pub(super) fn remember(&self, provider: Provider, key: Option<String>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(provider, key);
    }
}

impl Keys for SystemKeys {
    fn get(&self, provider: Provider) -> Result<Option<String>, String> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = known.get(&provider) {
            return Ok(key.clone());
        }
        drop(known);
        let key = match self.keychain() {
            Some(k) => k.get(provider.id()).map_err(|e| e.to_string())?,
            None => None,
        };
        self.remember(provider, key.clone());
        Ok(key)
    }

    fn set(&self, provider: Provider, key: &str) -> Result<(), String> {
        if !keychain::well_formed(key) {
            return Err(keychain::KeyError::Malformed.to_string());
        }
        if let Some(k) = self.keychain() {
            k.set(provider.id(), key).map_err(|e| e.to_string())?;
        }
        self.remember(provider, Some(key.to_string()));
        Ok(())
    }

    fn forget(&self, provider: Provider) -> Result<(), String> {
        if let Some(k) = self.keychain() {
            k.forget(provider.id()).map_err(|e| e.to_string())?;
        }
        self.remember(provider, None);
        Ok(())
    }

    fn store(&self) -> Option<&'static str> {
        self.keychain().map(|k| k.store().name())
    }
}

/// The real transport: curl, with the key in the header the request names.
pub(super) fn curl(request: &Request, key: Option<&str>) -> Result<(u16, Vec<u8>), String> {
    let http = Http::from(request);
    let secret = match (request.auth, key) {
        (Some(auth), Some(key)) => vec![(auth.header.to_string(), format!("{}{key}", auth.prefix))],
        _ => Vec::new(),
    };
    Downloader::Curl
        .exchange(&http, &secret)
        .map(|reply| (reply.status, reply.body))
        .map_err(|e| e.to_string())
}
