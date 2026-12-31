# Red Haven Secret Loader

Load secrets from any vault into Laravel for Rust.

[SecretSpec](https://secretspec.dev), by [Cachix](https://github.com/cachix/secretspec), does the vault work: it talks to each vault, and its `secretspec.toml` declares an application's secrets. This crate is a thin wrapper that gives the values to the application.

`secretspec run -- ./app` does that too, through the process environment. This crate adds two things:

- The values stay out of the process environment. So no child process inherits them.
- A database password rotates without a restart. Each new connection reads the current one from the vault.

[`docs/design.md`](docs/design.md) gives the design, and [`ROADMAP.md`](ROADMAP.md) what is still missing. [`examples/showcase`](examples/showcase) is an application that uses each feature.

## Installation

```toml
[dependencies]
redhaven-secret-loader = { version = "0.4", features = ["vault"] }
```

It needs `laravel-rust` 0.7 and Rust 1.99. An application on an older `laravel-rust` needs an older version of this crate. It uses the database driver that the application's `laravel-rust` selects.

Declare the secrets in a `secretspec.toml`, beside `Cargo.toml`. It holds no value, so commit it:

```toml
[project]
name = "shop"
revision = "1.0"

[providers]
local = "dotenv:.env.secrets"
team = "vault://vault.internal:8200/secret"

[profiles.default]
APP_KEY = { description = "Encrypts the sessions", providers = ["local"] }
DB_PASSWORD = { description = "The database's password", providers = ["local"] }

[profiles.production]
APP_KEY = { description = "Encrypts the sessions", providers = ["team"] }
DB_PASSWORD = { description = "The database's password", providers = ["team"] }
```

The provider `local` reads the values from `.env.secrets`, in the folder where the application starts. The `.gitignore` of a new application doesn't cover that file. So ignore it before it holds a value:

```sh
printf '\n.env.secrets\n' >> .gitignore
git check-ignore .env.secrets
```

The second command prints `.env.secrets`. When it prints nothing, Git would commit the file. Then create `.env.secrets`, with the `APP_KEY` of your `.env`, and your database's password:

```dotenv
APP_KEY=base64:...
DB_PASSWORD=...
```

`SECRETSPEC_PROFILE=production` in the process environment chooses the profile.

## Load the secrets

Load them in `src/main.rs`:

```rust
use std::process::ExitCode;

use redhaven_secret_loader::{Error, Manifest};

fn main() -> Result<ExitCode, Error> {
    let manifest = Manifest::embedded(include_str!("../secretspec.toml"));
    let values = manifest.load()?;

    Ok(app::configure().with_envs(values).run())
}
```

The application starts with all of its secrets, or not at all. A failed load exits with status 1, and names each missing secret:

```text
Error: The secrets of the profile `production`, with the provider `vault://vault.internal:8200/secret`, didn't load. Required, with no value: `APP_KEY`, `DB_PASSWORD`
```

No error, log, or `Debug` output of the crate holds a value.

Never load in the application's `configure()`. `app::testing::configure()` calls it, so each test would contact the vault. A test gives values of its own, with `with_envs`.

`Manifest::embedded` puts the manifest in the binary, so the binary starts from any folder. `Manifest::file` reads it at each load. Use that for a manifest with `extends`.

## Rotate a database password

Give the connection the function of `Manifest::password`, in `main` too:

```rust
let password = manifest.password("DB_PASSWORD")?;

Ok(app::configure()
    .with_envs(values)
    .with_config(move |config, _| {
        let name = config.database.default.clone();
        if let Some(connection) = config.database.connections.remove(&name) {
            config.database.add_connection(name, connection.password_provider(password));
        }
    })
    .run())
```

The connection reads the password from the vault each time it opens. So change the password in the vault and in the database, in either order, and restart nothing. The connections that are open keep working. Between the two changes, the database refuses a new connection. Once both have the new password, each new connection logs in.

The password never comes from a cache of SecretSpec. When its provider has a `cache`, `Manifest::password` fails, and says which one.

It works on PostgreSQL, MySQL, and MariaDB. SQLite has no passwords, and the framework refuses the function there.

## Vaults

SecretSpec 0.22 reads these. [Its own list](https://secretspec.dev/concepts/providers/) is the current one.

Each of these is a feature of this crate, with SecretSpec's name for it. None is on by default:

| Feature | Vault |
| --- | --- |
| `aac` | Azure App Configuration |
| `age` | Files encrypted with age |
| `akv` | Azure Key Vault |
| `awsps` | AWS Systems Manager Parameter Store |
| `awssm` | AWS Secrets Manager |
| `bw` | Bitwarden Password Manager |
| `bws` | Bitwarden Secrets Manager |
| `doppler` | Doppler |
| `ejson` | Files encrypted with EJSON |
| `gcsm` | Google Cloud Secret Manager |
| `infisical` | Infisical |
| `kdbx` | KeePass databases |
| `keeper` | Keeper Secrets Manager |
| `keyring` | The system's keychain |
| `kubernetes` | Kubernetes secrets |
| `openbao` | OpenBao |
| `scaleway` | Scaleway Secret Manager |
| `setec` | Tailscale Setec |
| `sops` | Files encrypted with SOPS |
| `vault` | HashiCorp Vault |

These need no feature: `dotenv`, `env`, `file`, systemd credentials, 1Password, Dashlane, LastPass, Passbolt, Proton Pass, `pass`, and `gopass`. Most of the password managers need their command-line tool where the application runs.

CI loads secrets and rotates a password with real servers of HashiCorp Vault, OpenBao, Infisical, and Kubernetes, and with files that SOPS and age encrypt. For AWS Secrets Manager and Parameter Store, it uses the [AWS Emulator](https://github.com/aws/aws-emulator), which AWS makes. The other tests use `dotenv` and `file`. The rest is SecretSpec's own work, and no test here reads it: most of those vaults run only in their maker's cloud.

## Limits

- A value of the vault replaces a local variable of the same name, from `.env` or from the process environment.
- A library that reads the process environment itself, such as the AWS SDK, doesn't see the values. Give it its credentials from the application's configuration.
- A secret other than a database password needs a restart to change.
- `main` also runs the console commands, so each one loads the secrets, and fails when the vault does. An application can test the command in its own `main`, before the load.
- A load stops after 30 seconds, and the application doesn't start. When a vault is slower, or a password manager waits for a person, give it more time with `Manifest::load_within`.
- The read of a password runs within the connection's `acquire_timeout`, 30 seconds by default. When that ends, the connection fails, and the thread of the read goes on until SecretSpec gives up. In a long outage of a vault that never answers, those threads add up. `docs/design.md` has the numbers.
- The function gives one password, for whatever host and user the connection has. A replica with another password needs a connection of its own.
- The settings of SecretSpec, such as `SECRETSPEC_PROFILE`, and a vault's own credentials, such as `VAULT_TOKEN`, belong in the process environment. The framework reads `.env` after the load.
- The `kubernetes` provider fails when the process environment has `HTTPS_PROXY` or `HTTP_PROXY`. SecretSpec builds its Kubernetes client without support for a proxy.
- A secret with `as_path` fails the load. SecretSpec deletes the file of such a secret once the load is done.
- A value that isn't UTF-8 text fails the load.
- SecretSpec makes a value for a secret with `generate` that has none, and stores it. So a load can write to the vault.
- SecretSpec logs each access, with names and no values, in `~/.local/state/secretspec/audit.log`.
- An error of SecretSpec gives only its kind, such as `provider_operation_failed`. Its text can hold a value. SecretSpec prints a warning with the provider's own reason to stderr, and `secretspec check` shows the rest.
- SecretSpec adds about 200 crates to a build, with no vault's feature.

## Its own tests

`cargo test` runs them on SQLite. `SECRET_LOADER_TEST_DATABASE` names a PostgreSQL, MySQL, or MariaDB database instead. [`CONTRIBUTING.md`](CONTRIBUTING.md) says how to start each server.

- `tests/load.rs`: the values of a load, and what each failure names.
- `tests/password.rs`: which passwords the crate refuses, and that a slow vault blocks no other work.
- `tests/production.rs`: rotations on a real server, in both orders, with connections that stay open, and an outage of the vault.
- `tests/secrets_model.rs`: a Stateright model of the load and of a rotation, with a crash, a timeout, or an error of the vault at any step.
- `tests/oracle/`: random rotations, outages, lost secrets, and restarts on a real database, and a search of each log for a value.
- `tests/vaults.rs`: loads and rotations with real vaults. `scripts/vaults` starts them in Docker and runs it.
- `with-tenantry/`: an application with [Tenantry](https://crates.io/crates/redhaven-tenantry), which has a database for each tenant. A tenant's new connection logs in after a rotation. This crate itself never depends on Tenantry.
- `readme/`: the Rust examples of this file, compiled and run.
- `examples/showcase`: the application's own binary, through a missing secret and a rotation.

## Disclaimer

Red Haven Secret Loader is an unofficial, community package. It is not affiliated with, sponsored by, or endorsed by Laravel or Cachix.
