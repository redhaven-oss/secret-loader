//! The application of the tests.

use laravel::foundation::ApplicationBuilder;

/// The application with values of the test's own. It contacts no vault: only `src/main.rs` loads
/// the secrets.
pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("DATABASE_URL", "sqlite::memory:"),
            ("PAYMENTS_KEY", "a test key"),
        ])
}
