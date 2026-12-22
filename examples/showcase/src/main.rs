use std::process::ExitCode;

use redhaven_secret_loader::{Error, Manifest};

/// Loads the secrets, then runs the application. `app::configure` loads nothing, because each test
/// calls it.
fn main() -> Result<ExitCode, Error> {
    let manifest = Manifest::embedded(include_str!("../secretspec.toml"));
    let values = manifest.load()?;
    let password = manifest.password("DB_PASSWORD")?;

    Ok(app::configure()
        .with_envs(values)
        .with_config(move |config, env| {
            let url: String = env.get("DATABASE_URL").unwrap_or_default();
            if url.starts_with("sqlite") {
                return;
            }
            let name = config.database.default.clone();
            if let Some(connection) = config.database.connections.remove(&name) {
                let connection = connection.password_provider(password);
                config.database.add_connection(name, connection);
            }
        })
        .run())
}
