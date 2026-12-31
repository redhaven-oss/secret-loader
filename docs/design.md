# Design

This file records the design of Red Haven Secret Loader 0.3: what it does, its types, and the answers of the spikes that came before the code. Each measurement is of SecretSpec 0.22.0 and Laravel for Rust 0.4.0. The README names the version that the crate needs now. It takes one version of the framework, because `Manifest::password` has a type of the framework: with two, Cargo could give the crate another one than the application has.

## Scope

The crate gives an application its secrets. SecretSpec talks to the vaults, and this crate never does.

The crate does:

- Load each secret that the manifest declares, before the application is created.
- Give all of the values, or an error that names each missing secret, and no value.
- Give a database connection its current password each time it opens.

The crate doesn't:

- Talk to a vault, or have a provider trait of its own.
- Put a value in the process environment.
- Check that Git ignores the file of a `dotenv` provider. SecretSpec reads that file, and a deployed binary has no repository. The README's steps ignore the file first, and `readme/` tests them.
- Read the secrets of a customer. Customers come and go while an application runs, so their secrets belong in the application's database, or in a read of the application's own. A load at startup is too early for them.
- Refresh a secret other than a database password. The framework reads its configuration once.

## The words

- A **manifest** is a `secretspec.toml`: the secrets that an application declares.
- A **secret** is one declared name. Its **value** is what the vault holds for it.
- A **vault** is where the values are. A **provider** is SecretSpec's way in to one, and its address.
- A **profile** is one set of declarations in a manifest, such as `production`.
- A **load** reads each secret of the profile at startup.
- A **rotation** changes a password in the vault and in the database, in either order.

## The types

| Item | What it is |
| --- | --- |
| `struct Manifest` | Where the declarations are: `Manifest::embedded(text)` and `Manifest::file(path)`. It reads nothing until a load. |
| `Manifest::load` | Gives `Values`, or an `Error`, within 30 seconds. |
| `Manifest::load_within` | The same, with a time limit of its own. |
| `struct Values` | The name and the value of each secret, for `ApplicationBuilder::with_envs`. Its `Debug` shows the names alone. |
| `Manifest::password` | Checks one secret, then gives the function for `ConnectionConfig::password_provider`. |
| `struct Error` | What is wrong, with the names, the provider, and the profile. Its `Debug` is its `Display` text. |

No type of SecretSpec is in the public API. So a new version of SecretSpec doesn't force a breaking release of this crate. The framework's `PasswordRequest` and its `Result` are in the API, because `password_provider` asks for them.

The modules, from the bottom: `error`, `values`, `vault`, `manifest`, `password`. `error` and `values` need nothing of the framework or of SecretSpec. Only `vault` uses SecretSpec.

## In `main`

```rust
fn main() -> Result<ExitCode, redhaven_secret_loader::Error> {
    let manifest = Manifest::embedded(include_str!("../secretspec.toml"));
    let values = manifest.load()?;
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
}
```

- `main` returns a `Result`. On an error, Rust prints `Error: ` and the error's `Debug` text to stderr, and exits with status 1. So `Debug` writes the `Display` text, and the library prints nothing.
- The framework prints a `StartupError` with `Console::terminal()`. That function is on a hidden trait, so the crate doesn't use it.
- The load and the password function are in `main`, not in the application's `configure()`. `app::testing::configure()` calls `configure()`, so a load there would make each test contact a vault.

## An error

An error names the secrets, the provider, and the profile. It never holds the text of a SecretSpec error, and never wraps one. The spikes showed why:

- The error of a manifest that doesn't parse holds the line, with a secret's default value in it.
- `ValidationErrors` holds default values, and its `Debug` prints them.
- The error of a provider can hold the body of the vault's response.

So the crate takes only the kind of a SecretSpec error, such as `provider_operation_failed`. SecretSpec itself writes a warning with the provider's reason to stderr. For the rest, such as a wrong manifest, the error says to run `secretspec check`.

`Debug` of a `Manifest` shows none of its text either, for its default values.

## The model

`tests/secrets_model.rs` is a Stateright model of the startup and of a rotation. It came before the code. Up to three connections open at once, and the password rotates in the vault and in the database, in either order. The application can crash, the load or a connection can time out, and the vault can fail, at any step. These properties hold in each state:

- The application never starts when a required secret is missing.
- A failed load passes no secret.
- A password is no older than the vault's when its read began.
- A connection that logged in keeps working through a rotation.
- A new connection logs in when the vault and the database agree.

A provider that reads from a cache breaks the third and the fifth. That is why the crate refuses a cached route.

## The spikes

### Does the password read go through SecretSpec's cache?

Yes. `resolve_named_bytes_read_only` skips only the writes to a cache. With a cached route, it gave the old password for as long as `max_age`, after the vault held the new one. It did so through:

- An alias of the manifest that has a `cache`.
- An alias of the user's own SecretSpec config.
- An override in `SECRETSPEC_PROVIDER` that names a cached alias.
- A derived secret, whose source has a cached route.

SecretSpec has no option to read past a cache. `clear_cache` before each read isn't enough: another process can fill the cache between the two calls.

So the crate refuses a password with a cached route, in `Manifest::password` and again at each read. The error names the fix: give that secret a provider alias without a cache. SecretSpec's own planner knows each cached route, and `clear_cache` asks it. For a route without a cache, it fails, says so, and contacts nothing.

- For a direct secret, the crate asks for that secret.
- For a derived secret, the crate asks for each secret of the profile, because the public API doesn't name its sources. One cached route in the profile is enough to refuse.
- `clear_cache` ignores an override. So for `SECRETSPEC_PROVIDER`, the crate adds a secret of its own with that provider to a copy of the manifest, and asks for it.

The answer is in the text of SecretSpec's error. If a release changes that text, the crate refuses each password, and its tests fail. It never reads a stale one instead.

A `Secrets` of SecretSpec keeps the vault's credentials for as long as it lives. So each read makes a new one, and a rotated token of the vault works too.

### Does a rotation work without a restart?

Yes, on PostgreSQL 17, MySQL 8.4, and MariaDB 11.7. The spike changed the password in the vault and in the database, in each order. While the two differ, the database refuses a new login. Once they agree, the next connection logs in. The connections that were open kept working.

SQLite has no passwords, and the framework refuses a password provider on it.

### How does the read stay off the async runtime?

SecretSpec's API blocks. One function calls `tokio::task::spawn_blocking`. The framework's own `laravel::task::spawn_blocking` panics outside an application's scope, and a connection can open outside one.

The read runs within the connection's `acquire_timeout`. When that ends, the connection fails, but nothing can stop the thread. It goes on until SecretSpec's own limits: for a provider over HTTP, 60 seconds for a request, and three tries. A vault that accepted the connection and never answered held the thread for 181 seconds. A pool has at most `max_connections` reads at once, and starts new ones after each `acquire_timeout`. So with 10 connections and 30 seconds, such an outage holds about 60 threads. Tokio's blocking pool has 512.

### Does SecretSpec work before `try_create`?

Yes. `try_create` installs the framework's TLS crypto provider, only when the process has none. SecretSpec's HTTP client brings its own, and installs none for the process. A load over TLS from a local stand-in for Vault's API worked before `try_create` and after it, and `try_create` worked after the load. SecretSpec's OpenBao provider gave the same. `tests/vaults.rs` now loads over TLS from a real Kubernetes cluster, before the application exists.

AWS Secrets Manager, AWS Parameter Store, Google Secret Manager, Azure Key Vault, Infisical, and Doppler got as far as their first connection before `try_create`, with no panic. No real account was behind them.

### How does a load stop at its limit?

SecretSpec's own limits let a load wait for 181 seconds, and it takes none from its caller. So the load runs on a thread, and the caller waits for the result up to the limit. When the time is up, the load fails, and gives no value.

Nothing can stop the thread. It ends with the process, which exits at once when `main` returns the error. An application that goes on after the error keeps the thread until SecretSpec gives up. That thread can still store a value for a secret with `generate`, and the next load reads it.

The limit is 30 seconds, as for a connection of the framework. A provider such as 1Password can wait for a person, so `Manifest::load_within` takes another limit.

### What does a load cost a console command?

`main` also runs the console commands, so each one loads. One secret took:

| Vault | Time |
| --- | --- |
| dotenv | 1 ms |
| A stand-in for Vault over TLS, on the same machine | 12 to 25 ms |
| Vault that refuses the connection, with SecretSpec's retries | 770 ms, then the error |
| Vault that accepts and never answers, before 0.3 | 181 s, then the error |
| Vault that accepts and never answers, since 0.3 | 30 s, then the error |

A remote vault adds its own round trips.

The crate skips no command. The framework builds the whole application, with its configuration, before it looks at the command, and only the application knows which of its commands need a secret. An application that has one can test the command in its own `main`, before the load. A command that runs where no vault is, such as in the build of an image, needs that test.

### How does a deployed binary find the manifest?

| | `Manifest::embedded` | `Manifest::file` |
| --- | --- | --- |
| The binary starts in another folder | Works | Works with an absolute path |
| The manifest and the code are of one version | Always | When the deployment copies both |
| A change of a provider without a build | With `SECRETSPEC_PROVIDER` and `SECRETSPEC_PROFILE` | By an edit of the file |
| `extends` in the manifest | Refused by SecretSpec | Works |
| A relative path of a provider, such as `dotenv:.env` | From the folder where the binary starts | From the manifest's folder |

Use `embedded`, with `include_str!`. A manifest holds no value, unless a secret has a `default`. Use `file` for a manifest with `extends`.

SecretSpec's own search goes up from the folder where the binary starts, and fails elsewhere. `SECRETSPEC_FILE` is only for its command line. So the crate offers neither.

### What happens to a secret with `as_path`?

SecretSpec writes its value to a temporary file, and deletes the file when the result drops. In the spike, the file was gone once the result was. SecretSpec can keep the files, but then a plain copy of the secret stays on the disk after the application ends.

The crate refuses each load of a manifest with such a secret, with an error that names it. It refuses it with no value too, so the first value doesn't stop a deployment that worked. It gives SecretSpec a function that writes no file. SecretSpec refuses a password read of one itself.

### What happens to a value that isn't UTF-8?

`with_envs` takes strings. SecretSpec gives such a value as bytes. The crate refuses the load, with an error that names each such secret.

### Which providers does a build have?

The crate turns SecretSpec's default features off. `dotenv`, `env`, `file`, and the providers that call a command-line tool need no feature. Each other provider is a feature of this crate, with SecretSpec's name for it. An application never names SecretSpec in its own `Cargo.toml`, so the two versions can't differ.

Crates in a build on Linux, with the framework and its SQLite driver:

| Build | Crates |
| --- | --- |
| The framework alone | 296 |
| With SecretSpec, no feature | 496 |
| `vault` | 498 |
| `gcsm` | 526 |
| `keyring` | 536 |
| `awssm` | 540 |
| SecretSpec's default features | 711 |

SecretSpec alone adds 200 crates, with no provider feature. The crate can't make that smaller.

`kubernetes` needs `smallvec` before 1.16. When an application's `Cargo.lock` has a later one, `cargo update -p smallvec --precise 1.15.2` lets it build.

## What SecretSpec does on its own

- It writes a log of each access to `~/.local/state/secretspec/audit.log`, with names and no values, and says so once on stderr. When it can't write the log, it warns, and the load goes on.
- It makes and stores a secret that has `generate` and no value. So a load can write to the vault.
- It reads `SECRETSPEC_PROVIDER`, `SECRETSPEC_PROFILE`, and `SECRETSPEC_SCOPE` from the process environment. The framework reads `.env` after the load, and then exports it. So a load doesn't see these variables in `.env`, and a later password read does. Set them in the process environment.
