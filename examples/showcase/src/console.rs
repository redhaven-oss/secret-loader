//! The application's commands.

use std::io;

use laravel::config::Section;
use laravel::console::{Console, clap};
use laravel::db;

use crate::payments::Payments;

/// Say whether the application has the payments' key, and whether a child process gets it.
#[derive(clap::Parser)]
#[command(name = "payments:check")]
pub struct CheckPayments;

#[laravel::console::command]
impl CheckPayments {
    #[expect(clippy::unused_async, reason = "a command's `handle` is async")]
    async fn handle(self, console: &mut Console, payments: Section<Payments>) {
        let length = payments.key.as_deref().unwrap_or_default().len();
        let region = payments.region.as_deref().unwrap_or("no region");
        console.info(format!("The key has {length} characters, for {region}."));
        let inherited = std::env::var_os("PAYMENTS_KEY").is_some();
        console.info(format!("A child process gets the key: {inherited}."));
    }
}

/// Open a new connection for each line of the input, and keep each one open.
///
/// Rotate the password between two lines to see a new login without a restart.
#[derive(clap::Parser)]
#[command(name = "db:login")]
pub struct LogIn;

#[laravel::console::command]
impl LogIn {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let mut open = Vec::new();
        while io::stdin().read_line(&mut String::new())? > 0 {
            match db::default_connection()?.begin().await {
                Ok(connection) => open.push(connection),
                Err(error) => console.error(error.to_string()),
            }
            for connection in &mut open {
                connection.query("SELECT 1").scalar::<i64>().await?;
            }
            console.info(format!("{} connections work.", open.len()));
        }
        Ok(())
    }
}
