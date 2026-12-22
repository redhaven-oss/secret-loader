use std::pin::Pin;
use std::sync::Arc;

use laravel::config::database::PasswordRequest;

use crate::error::{Error, Problem};
use crate::manifest::Manifest;
use crate::vault::{self, Source};

type Read = Pin<Box<dyn Future<Output = laravel::Result<String>> + Send>>;

impl Manifest {
    /// The function for `ConnectionConfig::password_provider`, which reads the password `secret`
    /// each time a connection opens. So a new connection logs in after a rotation, without a
    /// restart.
    ///
    /// It asks the vault each time, and never gives a password from a cache. It gives the same
    /// password for each host and user.
    ///
    /// The read runs within the connection's `acquire_timeout`. When that ends, the connection
    /// fails, and the thread of the read goes on until SecretSpec gives up.
    ///
    /// SQLite has no passwords, and the framework refuses the function on it.
    ///
    /// ```
    /// use laravel::config::database::ConnectionConfig;
    /// use redhaven_secret_loader::Manifest;
    ///
    /// let manifest = Manifest::embedded(
    ///     r#"
    ///     [project]
    ///     name = "shop"
    ///     revision = "1.0"
    ///
    ///     [providers]
    ///     local = "dotenv:.env.secrets"
    ///
    ///     [profiles.default]
    ///     DB_PASSWORD = { description = "The database's password", providers = ["local"] }
    ///     "#,
    /// );
    ///
    /// let connection = ConnectionConfig::new("postgres://app@db.internal/app")
    ///     .password_provider(manifest.password("DB_PASSWORD")?);
    /// # Ok::<(), redhaven_secret_loader::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Fails when the manifest doesn't declare the secret, and when SecretSpec would read it
    /// through a cache. It doesn't contact the vault.
    pub fn password(
        &self,
        secret: &str,
    ) -> Result<impl Fn(PasswordRequest) -> Read + Clone + Send + Sync + use<>, Error> {
        let source = self.source();
        let secret = secret.to_owned();
        vault::refuse_a_cache(&source, &secret)?;

        Ok(move |_| {
            let read: Read = Box::pin(current(Arc::clone(&source), secret.clone()));
            read
        })
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "SecretSpec's API blocks. The caller awaits the read, and the read needs no context \
              of the application"
)]
async fn current(source: Arc<Source>, secret: String) -> laravel::Result<String> {
    let password = tokio::task::spawn_blocking(move || vault::read(&source, &secret))
        .await
        .map_err(|_| Error::from(Problem::Stopped))??;

    Ok(password)
}
