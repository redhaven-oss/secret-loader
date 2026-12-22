//! An application that gets its secrets from a vault. `src/main.rs` loads them, and gives each
//! new connection its password.

mod app;
pub mod console;
pub mod payments;
pub mod testing;

pub use app::configure;
