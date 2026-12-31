//! The Rust examples of the README, run as programs.

#[path = "../../tests/common/mod.rs"]
mod common;

use std::process::{Command, ExitCode};
use std::{env, fs, thread};

use common::Vault;
use common::server::User;
use laravel::config::database::Source;
use laravel::testing::prelude::*;

mod app {
    use laravel::Application;
    use laravel::config::Section;
    use laravel::console::{Console, clap};
    use laravel::db;
    use laravel::foundation::ApplicationBuilder;

    #[derive(Clone, Section)]
    struct Secrets {
        #[env("APP_KEY")]
        key: Option<String>,
    }

    /// Says how long the key is, and whether a child process gets it.
    #[derive(clap::Parser)]
    #[command(name = "loads")]
    struct Loads;

    #[laravel::console::command]
    impl Loads {
        #[expect(clippy::unused_async, reason = "a command's `handle` is async")]
        async fn handle(self, console: &mut Console, secrets: Section<Secrets>) {
            let length = secrets.key.as_deref().unwrap_or_default().len();
            let inherited = std::env::var_os("APP_KEY").is_some();
            console.info(format!("key: {length}, inherited: {inherited}"));
        }
    }

    /// Logs in to the database.
    #[derive(clap::Parser)]
    #[command(name = "rotates")]
    struct Rotates;

    #[laravel::console::command]
    impl Rotates {
        async fn handle(self, console: &mut Console) -> laravel::Result<()> {
            let mut login = db::default_connection()?.begin().await?;
            login.query("SELECT 1").scalar::<i64>().await?;
            console.info("logged in");
            Ok(())
        }
    }

    pub fn configure() -> ApplicationBuilder {
        Application::configure()
            .with_config(|config, env| {
                config.set(Secrets::from_env(env));
            })
            .with_commands(|commands, _| {
                commands.add::<Loads>();
                commands.add::<Rotates>();
            })
    }
}

mod load {
    use std::process::ExitCode;

    use redhaven_secret_loader::{Error, Manifest};

    use super::app;

    pub fn main() -> Result<ExitCode, Error> {
        let manifest = Manifest::embedded(include_str!("../secretspec.toml"));
        let values = manifest.load()?;

        Ok(app::configure().with_envs(values).run())
    }
}

mod rotate {
    use std::process::ExitCode;

    use redhaven_secret_loader::{Error, Manifest};

    use super::app;

    pub fn main() -> Result<ExitCode, Error> {
        let manifest = Manifest::embedded(include_str!("../secretspec.toml"));
        let values = manifest.load()?;
        let password = manifest.password("DB_PASSWORD")?;

        Ok(app::configure()
            .with_envs(values)
            .with_config(move |config, _| {
                let name = config.database.default.clone();
                if let Some(connection) = config.database.connections.remove(&name) {
                    config
                        .database
                        .add_connection(name, connection.password_provider(password));
                }
            })
            .run())
    }
}

/// The variable that says that this process is the program.
const PROGRAM: &str = "README_PROGRAM";

/// Runs the test `name` again as a program, in the folder of `vault`. There, the argument picks the
/// test, and is the command that its `main` runs. Gives whether it succeeded, and what it printed.
fn program(name: &str, vault: &Vault, database: &str) -> (bool, String) {
    let output = Command::new(env::current_exe().unwrap())
        .arg(name)
        .current_dir(vault.folder())
        .env(PROGRAM, "1")
        .env("RUST_TEST_NOCAPTURE", "1")
        .env("HOME", vault.folder())
        .env("XDG_STATE_HOME", vault.folder())
        .env("DATABASE_URL", database)
        .output()
        .unwrap();
    let printed = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(printed).unwrap())
}

fn is_the_program() -> bool {
    env::var_os(PROGRAM).is_some()
}

/// The README, before and in its block `dotenv`, which shows the file with the values.
fn values() -> (&'static str, &'static str) {
    let (before, block) = include_str!("../../README.md")
        .split_once("```dotenv\n")
        .expect("README.md shows the file with the values, in a block `dotenv`");
    (before, block.split_once("```").unwrap().0)
}

/// A folder with the `.env.secrets` that the README's manifest names, and `password` in it.
fn vault(name: &str, password: &str) -> Vault {
    let vault = Vault::new(name);
    let secrets = values()
        .1
        .replace("DB_PASSWORD=...", &format!("DB_PASSWORD={password}"));
    fs::write(vault.folder().join(".env.secrets"), secrets).unwrap();
    vault
}

#[test]
fn loads() {
    if is_the_program() {
        assert_eq!(load::main().unwrap(), ExitCode::SUCCESS);
        return;
    }

    let (succeeded, printed) = program("loads", &vault("readme_load", "one"), "sqlite::memory:");

    assert!(succeeded, "{printed}");
    assert!(printed.contains("key: 10, inherited: false"), "{printed}");
}

/// The URL of the database has no password, so only the vault's one logs in. SQLite has no
/// passwords, and the framework refuses the function there.
#[laravel::test]
async fn rotates() {
    if is_the_program() {
        let ended = thread::scope(|scope| scope.spawn(rotate::main).join());
        assert_eq!(ended.unwrap().unwrap(), ExitCode::SUCCESS);
        return;
    }
    let vault = vault("readme_rotate", "s3cr3t-one");
    let Some(user) = User::new("readme") else {
        let (succeeded, printed) = program("rotates", &vault, "sqlite::memory:");
        let refused =
            "has a password provider, but SQLite connections don't log in with a password";
        assert!(!succeeded && printed.contains(refused), "{printed}");
        return;
    };
    let Source::Url(url) = user.connection().source else {
        panic!("the user's connection has a URL");
    };
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create();
    app.scope(async || {
        let administrator = user.administrator();
        user.set(&administrator, "s3cr3t-one").await;
        let (succeeded, printed) = program("rotates", &vault, &url);
        user.set(&administrator, "s3cr3t-two").await;
        let (stale, refused) = program("rotates", &vault, &url);
        user.drop(&administrator).await;

        assert!(succeeded && printed.contains("logged in"), "{printed}");
        assert!(!stale && !refused.contains("logged in"), "{refused}");
        assert!(!refused.contains("s3cr3t"), "{refused}");
    })
    .await;
}

/// The examples embed `secretspec.toml` of this crate, so the README shows that file.
#[test]
fn the_readme_has_the_manifest_that_its_examples_embed() {
    let readme = include_str!("../../README.md");
    let block = format!("```toml\n{}```", include_str!("../secretspec.toml"));

    assert!(
        readme.contains(&block),
        "README.md and readme/secretspec.toml have different manifests. Write the same in both."
    );
}

/// The README's steps, in the repository of a new application, whose `.gitignore` has no line for
/// the file of the values. The last line there has no end, so a step that only appends would join it.
#[test]
fn the_steps_of_the_readme_ignore_the_values_before_the_file_has_any() {
    let application = Vault::new("readme_gitignore");
    let run = |program: &str, arguments: &[&str]| {
        let output = Command::new(program)
            .args(arguments)
            .current_dir(application.folder())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
        )
    };
    assert!(run("git", &["init", "--quiet"]).0);
    fs::write(application.folder().join(".gitignore"), ".env\nThumbs.db").unwrap();
    let (_, file) = include_str!("../secretspec.toml")
        .split_once("\"dotenv:")
        .expect("the manifest has a file with values");
    let (file, _) = file.split_once('"').unwrap();
    assert!(!run("git", &["check-ignore", file]).0);

    let steps = values()
        .0
        .rsplit_once("```sh\n")
        .and_then(|(_, steps)| steps.split_once("```"))
        .map_or("", |(steps, _)| steps);
    let (_, printed) = run("sh", &["-ec", steps]);

    assert_eq!(
        printed.trim(),
        file,
        "a reader who follows README.md commits the values. The last block `sh` before the block \
         `dotenv` has to add the file of the provider `local` to .gitignore, and to end with \
         `git check-ignore` of it."
    );
}
