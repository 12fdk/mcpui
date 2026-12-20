//! The bearer token, kept in the login Keychain.

use security_framework::passwords::{get_generic_password, set_generic_password};

use crate::server::new_token;

const SERVICE: &str = "dk.12f.mcpui";
const ACCOUNT: &str = "mcp-bearer-token";

/// The stored token, created on first use.
pub fn token() -> String {
    if let Ok(bytes) = get_generic_password(SERVICE, ACCOUNT)
        && let Ok(t) = String::from_utf8(bytes)
        && !t.is_empty()
    {
        return t;
    }
    reset_token()
}

/// Replace the stored token with a new one.
pub fn reset_token() -> String {
    let t = new_token();
    if let Err(e) = set_generic_password(SERVICE, ACCOUNT, t.as_bytes()) {
        tracing::error!("cannot store token in Keychain: {e}");
    }
    t
}
