//! The configuration of the payments, whose key is a secret.

use laravel::config::Section;

/// The framework fills it from the loaded values, as from any variable.
#[derive(Clone, Section)]
pub struct Payments {
    #[env("PAYMENTS_KEY")]
    pub key: Option<String>,
    #[env("PAYMENTS_REGION")]
    pub region: Option<String>,
}
