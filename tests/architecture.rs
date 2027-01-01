//! Rules for the shape of `src/`, read from its syntax. Each failure says how to fix it.

use std::fs;

use proc_macro2::{TokenStream, TokenTree};

#[path = "architecture/model.rs"]
mod model;
#[path = "architecture/shape.rs"]
mod shape;

use model::Model;
use shape::{Library, Surface};

/// The modules of `src/`, from the bottom layer up. A module uses only the modules below it.
const LAYERS: [&str; 5] = ["error", "values", "vault", "manifest", "password"];

/// The modules that know nothing of the framework or of SecretSpec: what an error says, and
/// which values a load gives.
const APART: [&str; 2] = ["error", "values"];

/// SecretSpec and the framework's surfaces, with the only modules that use each one, and what the
/// others do instead. A path is on the longest surface that it starts with.
const SURFACES: [Surface; 4] = [
    (
        "secretspec",
        &["vault"],
        "Only `src/vault.rs` uses the `secretspec` crate, so a new version of it changes one \
         module, and none of its types is in the public API. Add what you need to `src/vault.rs`, \
         and give the other modules plain values, such as a name and its text.",
    ),
    (
        "laravel",
        &["password"],
        "Only `src/password.rs` uses the framework: it gives a connection its password. A load \
         gives plain values, which the application passes to `ApplicationBuilder::with_envs`. Add \
         what you need to `src/password.rs`.",
    ),
    (
        "tokio",
        &["password"],
        "Only `src/password.rs` uses Tokio, for its one call of `tokio::task::spawn_blocking`, \
         which reads the vault off the async runtime. Call that function.",
    ),
    (
        "laravel_database",
        &[],
        "`laravel_database` is the framework's own crate, outside its public API, so a release can \
         change it. No module of src/ uses it. Build what you need from the public API of \
         `laravel`.",
    ),
];

/// The items that SecretSpec 0.22 hides from its docs, and whose names don't start with `__`.
const HIDDEN_BY_SECRETSPEC: [&str; 5] = [
    "integration",
    "into_resolved",
    "load_for_codegen",
    "load_typed",
    "windows_security",
];

/// The library of the crate.
fn library() -> Library {
    Library {
        folder: "src".to_owned(),
        layers: &LAYERS,
        surfaces: SURFACES.to_vec(),
    }
}

#[test]
fn each_module_uses_only_the_modules_below_it() {
    let broken = shape::layers(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn only_its_owners_use_each_framework_surface() {
    let broken = shape::surfaces(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn src_uses_no_item_that_the_framework_hides() {
    let broken = shape::hidden(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn src_uses_no_item_that_the_framework_or_secretspec_hides() {
    let mut broken = Vec::new();
    for (file, text) in shape::files(&[library()]) {
        let mut names = Vec::new();
        identifiers(text.parse().expect("a file of src/ lexes"), &mut names);
        for (name, line) in names {
            if name.starts_with("__")
                || name.ends_with("Internals")
                || HIDDEN_BY_SECRETSPEC.contains(&name.as_str())
            {
                broken.push(format!(
                    "{file}:{line} uses `{name}`. The framework or SecretSpec hides it from its \
                     docs, so a release can change it. Build what you need from the public API of \
                     `laravel` or of `secretspec`."
                ));
            }
        }
    }

    assert!(broken.is_empty(), "\n{}\n", broken.join("\n"));
}

#[test]
fn the_library_has_no_comments() {
    let broken = shape::comments(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn private_items_have_no_docs() {
    let broken = shape::private_docs(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn a_function_that_cargo_mutants_skips_holds_no_logic() {
    let broken = shape::unmutated(&[library()]);
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn the_secrets_model_names_functions_that_src_has() {
    let broken = Model::read("tests/secrets_model.rs", &library()).names();
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn the_secrets_model_has_the_awaits_of_src() {
    let broken = Model::read("tests/secrets_model.rs", &library()).awaits();
    assert!(broken.is_empty(), "\n{broken}\n");
}

#[test]
fn each_async_call_of_the_secrets_model_is_in_it_or_outside_it() {
    let broken = Model::read("tests/secrets_model.rs", &library()).calls();
    assert!(broken.is_empty(), "\n{broken}\n");
}

/// The text of a `Cargo.toml` of the workspace, by its folder: `.` for the root.
fn manifest(folder: &str) -> String {
    let path = format!("{}/{folder}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
    fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} is readable"))
}

#[test]
fn the_published_crate_never_depends_on_tenantry() {
    let mut table = String::new();
    let mut broken = Vec::new();
    for (index, line) in manifest(".").lines().enumerate() {
        let line = line.trim();
        if line.starts_with('[') {
            line.clone_into(&mut table);
        }
        let names_tenantry =
            line.contains("redhaven-tenantry") || line.contains("redhaven_tenantry");
        if names_tenantry && !line.starts_with('#') && !table.starts_with("[patch.") {
            broken.push(format!("Cargo.toml:{} in `{table}`", index + 1));
        }
    }

    assert!(
        broken.is_empty(),
        "\nThe manifest of `redhaven-secret-loader` names Tenantry:\n{}\nThe crate works with \
         any tenancy package or none, so it depends on none, in each section, `[dev-dependencies]` \
         too. Put a test that needs Tenantry in `with-tenantry/`, which is never published, and \
         remove the line.\n",
        broken.join("\n"),
    );
}

#[test]
fn the_modules_apart_keep_the_framework_and_secretspec_out() {
    let mut broken = Vec::new();
    for (module, paths) in library()
        .source()
        .modules
        .iter()
        .filter(|(module, _)| APART.contains(&module.as_str()))
    {
        for (path, line) in paths {
            let [first, _, ..] = path.as_slice() else {
                continue;
            };
            if first.starts_with("laravel") || first == "secretspec" {
                broken.push(format!("src/{module}.rs:{line} uses `{}`", path.join("::")));
            }
        }
    }
    broken.dedup();

    assert!(
        broken.is_empty(),
        "\n{}\n`{}` know nothing of the framework or of SecretSpec, so the property tests run them \
         with no vault and no application. `src/vault.rs` passes them plain values. Move the code \
         that needs SecretSpec to src/vault.rs, and the code that needs the framework to \
         src/password.rs.\n",
        broken.join("\n"),
        APART.join("` and `"),
    );
}

#[test]
fn each_member_of_the_workspace_is_never_published() {
    let root = manifest(".");
    let members = root
        .lines()
        .find_map(|line| line.strip_prefix("members = "))
        .expect("Cargo.toml lists the members of the workspace");
    let mut broken = Vec::new();
    for member in members
        .trim_matches(['[', ']'])
        .split(',')
        .map(|member| member.trim().trim_matches('"'))
        .filter(|member| !member.is_empty())
    {
        if !manifest(member)
            .lines()
            .any(|line| line.trim() == "publish = false")
        {
            broken.push(format!("{member}/Cargo.toml"));
        }
    }

    assert!(
        broken.is_empty(),
        "\n{} can be published. A member of the workspace holds tests or tools, and \
         `cargo publish --workspace` would publish it beside `redhaven-secret-loader`. Give its \
         `[package]` the line `publish = false`. Code of the library goes in a module of src/.\n",
        broken.join(", "),
    );
}

#[test]
fn each_package_outside_the_workspace_is_never_published_and_scripts_check_tests_it() {
    let root = manifest(".");
    let workspace = root
        .split("\n[")
        .find_map(|table| table.strip_prefix("workspace]"))
        .expect("Cargo.toml has a `[workspace]` table");
    let excluded = workspace
        .lines()
        .find_map(|line| line.strip_prefix("exclude = "))
        .unwrap_or_default();
    let check = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/check"))
        .expect("scripts/check is readable");
    let mut broken = Vec::new();
    for package in excluded
        .trim_matches(['[', ']'])
        .split(',')
        .map(|package| package.trim().trim_matches('"'))
        .filter(|package| !package.is_empty())
    {
        if !manifest(package)
            .lines()
            .any(|line| line.trim() == "publish = false")
        {
            broken.push(format!(
                "{package}/Cargo.toml can be published. It holds tests, so give its `[package]` the \
                 line `publish = false`."
            ));
        }
        if !check.contains(&format!("--manifest-path {package}/Cargo.toml")) {
            broken.push(format!(
                "scripts/check doesn't run the tests of {package}. `cargo test` of the workspace \
                 doesn't build a package that the workspace excludes. Run its fmt, clippy, and \
                 tests in scripts/check with `--manifest-path {package}/Cargo.toml`, and in each \
                 database step of .github/workflows/tests.yml."
            ));
        }
    }

    assert!(
        broken.is_empty(),
        "\nA package that `exclude` of `[workspace]` in Cargo.toml names:\n{}\n",
        broken.join("\n"),
    );
}

#[test]
fn nothing_of_ours_is_named_laravel() {
    let mut named: Vec<String> = manifest(".")
        .lines()
        .filter(|line| line.starts_with("name = ") || line.starts_with("repository = "))
        .map(|line| format!("Cargo.toml: {line}"))
        .collect();
    named.extend(shape::files(&[library()]).into_iter().map(|(file, _)| file));
    named.retain(|name| name.to_lowercase().contains("laravel"));

    assert!(
        named.is_empty(),
        "\n{}\n\"Laravel\" is a trademark, and this project isn't affiliated with Laravel. Take the \
         word out of the name. Prose says what the crate is for, as in \"for Laravel for Rust\".\n",
        named.join("\n"),
    );
}

/// Adds each identifier in `tokens` to `names`, with its line.
fn identifiers(tokens: TokenStream, names: &mut Vec<(String, usize)>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => identifiers(group.stream(), names),
            TokenTree::Ident(name) => names.push((name.to_string(), name.span().start().line)),
            TokenTree::Literal(_) | TokenTree::Punct(_) => {}
        }
    }
}
