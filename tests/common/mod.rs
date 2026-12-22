#![allow(
    dead_code,
    reason = "each test file uses a part of this module, and `expect` would fail in the others"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs, process};

use redhaven_secret_loader::Manifest;

pub mod server;

/// A vault for one test: a folder with a `secretspec.toml`, and a dotenv file that holds the
/// values. It needs no account, and no network.
pub struct Vault {
    folder: PathBuf,
}

impl Vault {
    pub fn new(name: &str) -> Self {
        let vaults = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vaults");
        let folder = vaults.join(format!("{name}-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Replaces each value of the vault, in one step: a read finds the old values or the new ones.
    pub fn set(&self, values: &[(&str, &str)]) {
        let lines: Vec<String> = values
            .iter()
            .map(|(name, value)| format!("{name}={value}\n"))
            .collect();
        let next = self.folder.join("next.env");
        fs::write(&next, lines.concat()).unwrap();
        fs::rename(next, self.folder.join("vault.env")).unwrap();
    }

    /// The names that the vault holds.
    pub fn names(&self) -> Vec<String> {
        let text = fs::read_to_string(self.folder.join("vault.env")).unwrap();
        text.lines()
            .filter_map(|line| Some(line.split_once('=')?.0.to_owned()))
            .collect()
    }

    /// Breaks the vault: a folder is in the place of its file, so each read of it fails.
    pub fn fail(&self) {
        let _ = fs::remove_file(self.folder.join("vault.env"));
        fs::create_dir_all(self.folder.join("vault.env")).unwrap();
    }

    /// Ends what `fail` did.
    pub fn mend(&self) {
        let _ = fs::remove_dir(self.folder.join("vault.env"));
    }

    /// Makes each read of the vault wait for a call of `answer`.
    pub fn hang(&self) {
        let file = self.folder.join("vault.env");
        let _ = fs::remove_file(&file);
        let made = Command::new("mkfifo").arg(file).status().unwrap();
        assert!(made.success());
    }

    /// Gives `values` to the read that waits.
    pub fn answer(&self, values: &str) {
        fs::write(self.folder.join("vault.env"), values).unwrap();
    }

    /// The text of a manifest whose `default` profile has `secrets`. Its provider `plain` is the
    /// vault, `cached` is the vault behind a cache, and `raw` reads each file of the folder.
    pub fn text(&self, secrets: &str) -> String {
        let folder = self.folder.display();
        format!(
            r#"
[project]
name = "secret-loader-tests"
revision = "1.0"

[providers]
plain = "dotenv://{folder}/vault.env"
raw = "file://{folder}"
store = "dotenv://{folder}/cache.env"
cached = {{ uri = "dotenv://{folder}/vault.env", cache = {{ provider = "store", max_age = "1h" }} }}

[profiles.default]
{secrets}
"#
        )
    }

    pub fn manifest(&self, secrets: &str) -> Manifest {
        Manifest::embedded(self.text(secrets))
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Runs the test `name` of this file again, in a process of its own that has `variables` in its
/// environment, and gives what it printed. `None` in that process: go on with the test there.
///
/// No test changes its own environment, because each other thread reads it.
pub fn alone(name: &str, variables: &[(&str, &str)]) -> Option<Output> {
    const ALONE: &str = "SECRET_LOADER_TEST_ALONE";
    if env::var_os(ALONE).is_some() {
        return None;
    }
    let output = Command::new(env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture"])
        .env(ALONE, "1")
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && printed.contains("1 passed"),
        "{printed}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
    Some(output)
}
