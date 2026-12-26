# Roadmap

This file records the gaps of Red Haven Secret Loader 0.3. For each gap, it says what the crate has, what stays the application's job or SecretSpec's, and when the gap is done. `docs/design.md` gives the design that each gap keeps.

Three rules hold for each gap:

1. SecretSpec talks to the vaults. A new vault is a change of SecretSpec, and then a feature here. The crate has no provider trait of its own.
2. A value goes in no error, no log, and no `Debug` output, and never in the process environment.
3. The crate never depends on a tenancy package.

## The gaps

| Gap | What it is | The crate's part |
| --- | --- | --- |
| G-1 | The tests with Tenantry. | Closed. `with-tenantry/` has them. |
| G-2 | A public way to ask SecretSpec for a value past its cache. | Open. SecretSpec's part comes first. |
| G-3 | A password read that stops at its timeout. | Open. SecretSpec's part comes first. |
| G-4 | A password for each host and user. | Open. |
| G-5 | A console command that loads no secret. | Closed by decision. |
| G-6 | A secret other than a password that changes without a restart. | Closed by decision for 0.1. |

### G-1: The tests with Tenantry

- **Before.** With a database for each tenant, Tenantry copies the application's connection for each tenant, and its password function with it. So a rotation has to reach each tenant's pool. No test of this repository checked it.
- **What it has now.** `with-tenantry/`, which is never published, starts an application with Tenantry and loaded secrets. A tenant's new connection logs in after a rotation, on each server. The published crate names no tenancy package, and `tests/architecture.rs` checks that.
- **Stays.** The secrets of a customer. Customers come and go while an application runs, so a load at startup is too early for them.
- **Closed** by the tests in `with-tenantry/tests/tenantry.rs`, with Tenantry 0.15.

### G-2: A read past the cache

- **Before.** SecretSpec reads a password through its cache, and has no option to skip it.
- **What it has now.** The crate refuses a password with a cached route. It finds one by the text of an error of `Secrets::clear_cache`. An answer that it doesn't know is a refusal too, so a change of that text can't let a cached password through. It would refuse each password until a new version of the crate.
- **Stays.** A cache for the load at startup. It is SecretSpec's, and the manifest's choice.
- **Done when.** SecretSpec has a public way to skip its cache, or to say that a route has one. The crate uses that, and `tests/password.rs` keeps each of its cases.

### G-3: A read that stops

- **Before.** A blocking read of a password can't be stopped. After the `acquire_timeout` of its connection, its thread goes on until SecretSpec gives up.
- **What it has now.** The connection fails in time, and the next one logs in once the vault answers. `tests/production.rs` checks both. A load at startup has a time limit of its own, and its thread ends with the process.
- **Stays.** The `acquire_timeout` itself, which the application sets.
- **Done when.** SecretSpec takes a time limit for a read, and the crate gives it one. A test with a vault that never answers finds no thread of a read after the limit.

### G-4: A password for each host and user

- **Before.** The framework gives the password function the host and the user of the connection.
- **What it has now.** `Manifest::password` names one secret, and gives it for each host and user. A replica with another password needs a connection of its own.
- **Stays.** The names of the secrets, and which user has which.
- **Done when.** An application has a primary and a replica with a password each, on one connection. Then the function chooses the secret from the framework's request.

### G-5: A command that loads no secret

- **Before.** `main` loads the secrets before the framework reads the command.
- **What it has now.** Each command loads them. `docs/design.md` has the cost for each kind of vault. An application can test the command in its own `main`.
- **Stays.** Which commands need no secret. Only the application knows that.
- **Closed** by decision. A command that runs with a secret missing is worse than one that fails, and other loaders, such as `secretspec run`, load before each command too. An application can skip the load in its own `main`.

### G-6: A secret that changes while the application runs

- **Before.** The framework reads its configuration once, at startup.
- **What it has now.** A database password rotates, because the framework asks for it at each connection.
- **Stays.** A restart for each other secret.
- **Closed** by decision for 0.1. The framework would have to ask for each other secret again, as it does for a password.
