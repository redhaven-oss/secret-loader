//! Loads and rotations with real vaults, each on this machine. `scripts/vaults` starts them, sets
//! the variables that this file reads, and runs it. Each test stores its values with the vault's
//! own API or tool, never with SecretSpec, so SecretSpec reads what another program wrote.

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, UNIX_EPOCH};
use std::{env, fs, process};

use common::alone;
use common::server::{User, production};
use laravel::config::database::PasswordRequest;
use laravel::db;
use redhaven_secret_loader::Manifest;
use serde_json::{Value, json};

/// Each value holds it, so a search of the output finds a leak.
const MARK: &str = "s3cr3t";
const STAGE: &str = "SECRET_LOADER_TEST_STAGE";
const SECRETS: [&str; 2] = ["APP_KEY", "DB_PASSWORD"];

/// Stores one value, by its name, with the vault's own API or tool.
type Set = Box<dyn Fn(&str, &str)>;

/// A real vault, as one test uses it.
struct Kept {
    /// Its address, as a manifest has it.
    uri: String,
    set: Set,
}

fn variable(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| {
        panic!("`{name}` isn't set. Run `scripts/vaults`, which starts the vaults and sets it")
    })
}

/// The name of the project, which no other run has. So the vault holds none of its secrets yet.
fn project() -> String {
    format!("loader-{}", process::id())
}

fn manifest(uri: &str) -> Manifest {
    let secrets: Vec<String> = SECRETS
        .iter()
        .map(|name| format!("{name} = {{ description = \"A value\", providers = [\"vault\"] }}\n"))
        .collect();
    let (project, secrets) = (project(), secrets.concat());
    Manifest::embedded(format!(
        "[project]\nname = \"{project}\"\nrevision = \"1.0\"\n\n[providers]\nvault = \"{uri}\"\n\n\
         [profiles.default]\n{secrets}"
    ))
}

/// Runs `program` with `input`, and gives what it printed. `None` when it fails.
fn run(program: &str, arguments: &[&str], input: &str) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    output.status.success().then_some(printed)
}

/// Sends `body` as JSON. `None` when the vault refuses it.
fn send(arguments: &[&str], body: &Value) -> Option<String> {
    send_as("application/json", arguments, body)
}

fn send_as(content: &str, arguments: &[&str], body: &Value) -> Option<String> {
    let content = format!("content-type: {content}");
    let mut all = vec!["-sS", "--fail", "-H", &content];
    all.extend(arguments);
    all.extend(["--data-binary", "@-"]);
    run("curl", &all, &body.to_string())
}

/// Runs the test `test` once with the vault as it is, then once with each of `broken` in its
/// environment, which makes each read fail. No run prints a value.
async fn check(test: &str, broken: &[(&str, &str)], vault: impl Fn() -> Kept) {
    match env::var(STAGE).as_deref() {
        Ok("works") => works(test, &vault()).await,
        Ok(_) => fails(&vault().uri).await,
        Err(_) => {
            let mut stages = vec![vec![(STAGE, "works")]];
            stages.extend(broken.iter().map(|one| vec![(STAGE, "fails"), *one]));
            for stage in stages {
                let output = alone(test, &stage).unwrap();
                for printed in [output.stdout, output.stderr] {
                    let printed = String::from_utf8_lossy(&printed);
                    let leak = printed.lines().find(|line| line.contains(MARK));
                    assert!(leak.is_none(), "{stage:?} printed a value: {leak:?}");
                }
            }
        }
    }
}

async fn works(test: &str, vault: &Kept) {
    let manifest = manifest(&vault.uri);
    let missing = manifest.load().unwrap_err().to_string();
    for name in SECRETS {
        assert!(missing.contains(&format!("`{name}`")), "{missing}");
    }

    let odd = format!("{MARK} \"quoted\" it's $HOME = #1 \\ é");
    (vault.set)("APP_KEY", &odd);
    let missing = manifest.load().unwrap_err().to_string();
    assert!(
        missing.contains("`DB_PASSWORD`") && !missing.contains("`APP_KEY`"),
        "{missing}"
    );

    let one = format!("{MARK}-one");
    (vault.set)("DB_PASSWORD", &one);
    let mut loaded: Vec<_> = manifest.load().unwrap().into_iter().collect();
    loaded.sort();
    let expected = [("APP_KEY", odd), ("DB_PASSWORD", one.clone())];
    assert_eq!(
        loaded,
        expected.map(|(name, value)| (name.to_owned(), value))
    );

    rotates(test, vault, &manifest, &one).await;
}

/// A user of the database logs in with the password of the vault, before a rotation and after it.
async fn rotates(test: &str, vault: &Kept, manifest: &Manifest, one: &str) {
    let user = User::new(test).expect("`scripts/vaults` sets `SECRET_LOADER_TEST_DATABASE`");
    let password = manifest.password("DB_PASSWORD").unwrap();
    // A read of a vault on this machine can take longer than the two seconds of the other tests.
    let mut connection = user.connection();
    connection.acquire_timeout = Duration::from_secs(20).into();
    production(connection.password_provider(password))
        .create()
        .scope(async || {
            let administrator = user.administrator();
            user.set(&administrator, one).await;
            let log_in = async || db::default_connection()?.begin().await;
            let mut open = log_in().await.unwrap();

            let two = format!("{MARK}-two");
            user.set(&administrator, &two).await;
            let refused = log_in().await.expect_err("the vault has the old password");
            assert!(!format!("{refused} {refused:?}").contains(MARK));
            (vault.set)("DB_PASSWORD", &two);
            let new = log_in().await.unwrap();
            open.query("SELECT 1").scalar::<i64>().await.unwrap();

            drop((open, new));
            db::default_connection().unwrap().close().await;
            user.drop(&administrator).await;
        })
        .await;
}

/// The error of a vault that gives no answer, or refuses the login, says that no secret is missing.
async fn fails(uri: &str) {
    let manifest = manifest(uri);
    let error = manifest.load().unwrap_err().to_string();
    assert!(!error.contains("with no value"), "{error}");

    let password = manifest.password("DB_PASSWORD").unwrap();
    let request = PasswordRequest::new("db.internal", 5432, "app");
    let error = password(request).await.unwrap_err().to_string();
    assert!(!error.contains("no value"), "{error}");
}

/// HashiCorp Vault and OpenBao, which have the same API.
fn key_value(scheme: &str, address: &str, token: &str) -> Kept {
    let address = variable(address);
    let token = format!("X-Vault-Token: {}", variable(token));
    Kept {
        uri: format!("{scheme}://{address}/secret?tls=false"),
        set: Box::new(move |name, value| {
            let project = project();
            let url =
                format!("http://{address}/v1/secret/data/secretspec/{project}/default/{name}");
            let body = json!({ "data": { "value": value } });
            send(&["-H", &token, &url], &body).unwrap();
        }),
    }
}

const NOWHERE: &str = "127.0.0.1:1";

#[tokio::test]
async fn hashicorp_vault() {
    let broken = [
        ("SECRET_LOADER_TEST_VAULT", NOWHERE),
        ("VAULT_TOKEN", "wrong"),
    ];
    check("hashicorp_vault", &broken, || {
        key_value("vault", "SECRET_LOADER_TEST_VAULT", "VAULT_TOKEN")
    })
    .await;
}

#[tokio::test]
async fn openbao() {
    let broken = [
        ("SECRET_LOADER_TEST_OPENBAO", NOWHERE),
        ("BAO_TOKEN", "wrong"),
    ];
    check("openbao", &broken, || {
        key_value("openbao", "SECRET_LOADER_TEST_OPENBAO", "BAO_TOKEN")
    })
    .await;
}

#[tokio::test]
async fn infisical() {
    let broken = [
        ("SECRET_LOADER_TEST_INFISICAL", NOWHERE),
        ("INFISICAL_TOKEN", "wrong"),
    ];
    check("infisical", &broken, || {
        let address = variable("SECRET_LOADER_TEST_INFISICAL");
        let workspace = variable("SECRET_LOADER_TEST_INFISICAL_PROJECT");
        let login = format!("authorization: Bearer {}", variable("INFISICAL_TOKEN"));
        Kept {
            uri: format!("infisical://{address}/{workspace}?env=dev&tls=false"),
            set: Box::new(move |name, value| {
                let project = project();
                // A folder that is there already is refused, and so is a new secret.
                for (path, folder) in [
                    ("/".to_owned(), "secretspec"),
                    ("/secretspec".to_owned(), project.as_str()),
                    (format!("/secretspec/{project}"), "default"),
                ] {
                    let body = json!({ "projectId": workspace, "environment": "dev", "name": folder, "path": path });
                    let url = format!("http://{address}/api/v2/folders");
                    let _ = send(&["-H", &login, &url], &body);
                }
                let body = json!({
                    "projectId": workspace,
                    "environment": "dev",
                    "secretPath": format!("/secretspec/{project}/default"),
                    "secretValue": value,
                });
                let url = format!("http://{address}/api/v4/secrets/{name}");
                send(&["-H", &login, &url], &body)
                    .or_else(|| send(&["-X", "PATCH", "-H", &login, &url], &body))
                    .unwrap();
            }),
        }
    })
    .await;
}

#[tokio::test]
async fn kubernetes() {
    let refused = variable("SECRET_LOADER_TEST_KUBECONFIG_REFUSED");
    let broken = [
        ("KUBECONFIG", "/nowhere/kubeconfig"),
        ("KUBECONFIG", refused.as_str()),
    ];
    check("kubernetes", &broken, || Kept {
        uri: "k8s+secret://loader@default".to_owned(),
        set: Box::new(|name, value| {
            let key = format!("secretspec--{}--default--{name}", project());
            let patch = json!({ "stringData": { key: value } }).to_string();
            let server = variable("SECRET_LOADER_TEST_KUBERNETES");
            let kubectl = [
                "exec", "-i", &server, "kubectl", "patch", "secret", "loader",
            ];
            let patched = [&kubectl[..], &["--patch-file", "/dev/stdin"]].concat();
            run("docker", &patched, &patch).unwrap();
        }),
    })
    .await;
}

/// One service of AWS, on the AWS Emulator.
fn aws(service: &str, target: &str, body: &Value) -> Option<String> {
    let user = format!(
        "{}:{}",
        variable("AWS_ACCESS_KEY_ID"),
        variable("AWS_SECRET_ACCESS_KEY")
    );
    let signature = format!("aws:amz:{}:{service}", variable("AWS_REGION"));
    let target = format!("X-Amz-Target: {target}");
    send_as(
        "application/x-amz-json-1.1",
        &[
            "-H",
            &target,
            "--aws-sigv4",
            &signature,
            "--user",
            &user,
            "--cacert",
            &variable("SSL_CERT_FILE"),
            &variable("AWS_ENDPOINT_URL"),
        ],
        body,
    )
}

const AWS_BROKEN: [(&str, &str); 2] = [
    ("AWS_ENDPOINT_URL", "https://127.0.0.1:1"),
    ("AWS_SECRET_ACCESS_KEY", "wrong"),
];

#[tokio::test]
async fn aws_secrets_manager() {
    check("aws_secrets_manager", &AWS_BROKEN, || Kept {
        uri: "awssm://us-east-1".to_owned(),
        set: Box::new(|name, value| {
            let id = format!("secretspec/{}/default/{name}", project());
            // AWS wants a new token of 32 characters or more for each version. Its SDKs add one.
            let since = UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let token = format!("{since:0>32}");
            let new = json!({ "Name": id, "SecretString": value, "ClientRequestToken": token });
            let next =
                json!({ "SecretId": id, "SecretString": value, "ClientRequestToken": token });
            aws("secretsmanager", "secretsmanager.CreateSecret", &new)
                .or_else(|| aws("secretsmanager", "secretsmanager.PutSecretValue", &next))
                .unwrap();
        }),
    })
    .await;
}

#[tokio::test]
async fn aws_parameter_store() {
    check("aws_parameter_store", &AWS_BROKEN, || Kept {
        uri: "awsps://us-east-1".to_owned(),
        set: Box::new(|name, value| {
            let id = format!("/secretspec/{}/default/{name}", project());
            let parameter =
                json!({ "Name": id, "Value": value, "Type": "SecureString", "Overwrite": true });
            aws("ssm", "AmazonSSM.PutParameter", &parameter).unwrap();
        }),
    })
    .await;
}

/// A new folder for the file `name` of one test.
fn file(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(project());
    fs::create_dir_all(&folder).unwrap();
    folder.join(name)
}

#[tokio::test]
async fn sops() {
    let other = variable("SECRET_LOADER_TEST_OTHER_AGE_IDENTITY");
    check("sops", &[("SOPS_AGE_KEY", &other)], || {
        let path = file("secrets.enc.json").display().to_string();
        let recipient = variable("SECRET_LOADER_TEST_AGE_RECIPIENT");
        let encrypt = ["encrypt", "--age", &recipient, "--filename-override", &path];
        let empty = run("sops", &encrypt, "{\"unused\": \"\"}").unwrap();
        fs::write(&path, empty).unwrap();
        Kept {
            uri: format!("sops://{path}"),
            set: Box::new(move |name, value| {
                let index = format!("[\"{name}\"]");
                let value = json!(value).to_string();
                run("sops", &["set", "--value-stdin", &path, &index], &value).unwrap();
            }),
        }
    })
    .await;
}

#[tokio::test]
async fn age() {
    let other = variable("SECRET_LOADER_TEST_OTHER_AGE_IDENTITY");
    check("age", &[("AGE_IDENTITY", &other)], || {
        let path = file("secrets.age").display().to_string();
        let uri = format!("age://{path}");
        let values = RefCell::new(BTreeMap::new());
        let set = move |name: &str, value: &str| {
            let quoted = value.replace('\\', "\\\\").replace('"', "\\\"");
            let quoted = quoted.replace('$', "\\$");
            values
                .borrow_mut()
                .insert(name.to_owned(), format!("{name}=\"{quoted}\"\n"));
            let text: String = values.borrow().values().cloned().collect();
            let recipient = variable("SECRET_LOADER_TEST_AGE_RECIPIENT");
            let encrypt = ["--armor", "--recipient", &recipient, "--output", &path];
            run("age", &encrypt, &text).unwrap();
        };
        set("UNUSED", "");
        Kept {
            uri,
            set: Box::new(set),
        }
    })
    .await;
}
