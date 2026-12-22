//! Rules for the shape of `src/`, read from its syntax. Each failure says how to fix it.

use std::collections::BTreeMap;
use std::fs;

use proc_macro2::{LineColumn, TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Item, UseTree};

/// The modules of `src/`, from the bottom layer up. A module uses only the modules below it.
const LAYERS: [&str; 5] = ["error", "values", "vault", "password", "manifest"];

/// The modules that know nothing of the framework or of SecretSpec: what an error says, and
/// which values a load gives.
const APART: [&str; 2] = ["error", "values"];

/// SecretSpec and the framework's surfaces, with the only modules that use each one, and what the
/// others do instead. A path is on the longest surface that it starts with.
const SURFACES: [(&str, &[&str], &str); 4] = [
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

#[test]
fn each_module_uses_only_the_modules_below_it() {
    let source = Source::read();
    let mut broken = Vec::new();
    for module in source.modules.keys().filter(|module| *module != "lib") {
        if !LAYERS.contains(&module.as_str()) {
            broken.push(format!(
                "src/{module}.rs has no layer. Add `{module}` to `LAYERS` in \
                 tests/architecture.rs, above every module that it uses."
            ));
        }
    }
    for ((from, to), line) in source.uses() {
        if layer(&to) > layer(&from) {
            let below = LAYERS.get(..layer(&from)).unwrap_or_default();
            let fix = if below.is_empty() {
                format!(
                    "`{from}` is the bottom layer. Move what it needs from `{to}` into `{from}`."
                )
            } else {
                format!(
                    "`{from}` uses only the modules below it: `{}`. Move what it needs from \
                     `{to}` down into one of them, or into `{from}`.",
                    below.join("`, `")
                )
            };
            broken.push(format!(
                "src/{from}.rs:{line} uses `{to}`, which is above it. {fix}"
            ));
        }
    }

    assert!(broken.is_empty(), "\n{}\n", broken.join("\n"));
}

#[test]
fn only_its_owners_use_each_framework_surface() {
    let source = Source::read();
    let mut broken = Vec::new();
    for (module, paths) in &source.modules {
        for (path, line) in paths {
            let path = path.join("::");
            let on = SURFACES
                .iter()
                .filter(|(surface, ..)| {
                    path == *surface || path.starts_with(&format!("{surface}::"))
                })
                .max_by_key(|(surface, ..)| surface.len());
            if let Some((surface, owners, why)) = on
                && !owners.contains(&module.as_str())
            {
                broken.push(format!("src/{module}.rs:{line} uses `{surface}`. {why}"));
            }
        }
    }
    broken.dedup();

    assert!(broken.is_empty(), "\n{}\n", broken.join("\n"));
}

#[test]
fn src_uses_no_item_that_the_framework_or_secretspec_hides() {
    let mut broken = Vec::new();
    for (file, text) in library_files() {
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
    let found = comments();

    assert!(
        found.is_empty(),
        "\nThe library has `//` comments:\n{}\nPut the fact of each comment in a name, a \
         type, an assert's message, or a test that fails without it. Then delete the comment.\n",
        found.join("\n"),
    );
}

#[test]
fn private_items_have_no_docs() {
    let mut found = Vec::new();
    for (file, text) in library_files() {
        let mut docs = PrivateDocs::default();
        docs.visit_file(&syn::parse_file(&text).expect("a file of the library parses"));
        found.extend(docs.0.into_iter().map(|line| format!("{file}:{line}")));
    }

    assert!(
        found.is_empty(),
        "\nItems that aren't `pub` have doc lines:\n{}\nRustdoc shows no private item, so its doc \
         is a comment. Put the fact of each line in a name, a type, an assert's message, or a test \
         that fails without it. Then delete the line. Text that a derive reads, such as clap's \
         help, goes in its attribute: `#[arg(help = \"...\")]`.\n",
        found.join("\n"),
    );
}

#[test]
fn a_function_that_cargo_mutants_skips_holds_no_logic() {
    let mut found = Vec::new();
    for (file, text) in library_files() {
        let mut unmutated = Unmutated::default();
        unmutated.visit_file(&syn::parse_file(&text).expect("a file of the library parses"));
        found.extend(unmutated.found.into_iter().map(|((line, function), code)| {
            format!("{file}:{line} `{function}` holds {}", code.join(", "))
        }));
    }

    assert!(
        found.is_empty(),
        "\ncargo-mutants makes no mutant in a function named `new`, or in an `impl Default`. So \
         `scripts/mutants-in-diff` asks for no test of these lines:\n{}\nMove the logic into a \
         function with another name, and call that from `new` or from `default`. \
         cargo-mutants mutates it there, and a missed mutant names each line that no test checks.\n",
        found.join("\n"),
    );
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
    for (module, paths) in Source::read()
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
    named.extend(library_files().into_iter().map(|(file, _)| file));
    named.retain(|name| name.to_lowercase().contains("laravel"));

    assert!(
        named.is_empty(),
        "\n{}\n\"Laravel\" is a trademark, and this project isn't affiliated with Laravel. Take the \
         word out of the name. Prose says what the crate is for, as in \"for Laravel for Rust\".\n",
        named.join("\n"),
    );
}

fn layer(module: &str) -> usize {
    LAYERS
        .iter()
        .position(|layer| *layer == module)
        .unwrap_or(usize::MAX)
}

/// The paths in each file of `src/`, by module, with the line of each path.
struct Source {
    modules: BTreeMap<String, Vec<(Vec<String>, usize)>>,
    /// The module that each name of the crate root comes from.
    root: BTreeMap<String, String>,
}

impl Source {
    fn read() -> Self {
        let mut modules = BTreeMap::new();
        let mut root = BTreeMap::new();
        for (module, text) in files() {
            let file = syn::parse_file(&text).expect("a file of src/ parses");
            if module == "lib" {
                root = root_names(&file);
            }
            let mut paths = Paths::default();
            paths.visit_file(&file);
            modules.insert(module, paths.found);
        }

        Self { modules, root }
    }

    /// Each use of one module by another, with the first line of it.
    fn uses(&self) -> BTreeMap<(String, String), usize> {
        let mut uses = BTreeMap::new();
        for (from, paths) in self.modules.iter().filter(|(module, _)| *module != "lib") {
            for (path, line) in paths {
                if let Some(to) = self.owner(path)
                    && to != *from
                {
                    let first = uses.entry((from.clone(), to)).or_insert(*line);
                    *first = (*first).min(*line);
                }
            }
        }
        uses
    }

    /// The module that a path through the crate root names. `None` for an item of the root.
    fn owner(&self, path: &[String]) -> Option<String> {
        let [first, name, ..] = path else {
            return None;
        };
        if first != "crate" {
            return None;
        }
        if LAYERS.contains(&name.as_str()) {
            return Some(name.clone());
        }
        self.root.get(name).cloned()
    }
}

/// Each file of `src/`, by its module, with its text.
fn files() -> Vec<(String, String)> {
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut files = Vec::new();
    for entry in fs::read_dir(src).expect("src/ is readable") {
        let path = entry.expect("src/ is readable").path();
        let module = path
            .file_stem()
            .expect("a file")
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(&path).expect("a file of src/ is readable");
        files.push((module, text));
    }
    files
}

/// Each file of the library, as `src/lib.rs`, with its text.
fn library_files() -> Vec<(String, String)> {
    files()
        .into_iter()
        .map(|(module, text)| (format!("src/{module}.rs"), text))
        .collect()
}

/// Each `//` comment of the library, as `src/lib.rs:12`. A doc comment doesn't count,
/// and neither does `//` in a string.
fn comments() -> Vec<String> {
    let mut found = Vec::new();
    for (file, text) in library_files() {
        let tokens: TokenStream = text.parse().expect("a file of src/ lexes");
        let mut literals = Vec::new();
        literal_spans(tokens, &mut literals);
        let in_a_literal = |at: LineColumn| {
            let at = (at.line, at.column);
            literals
                .iter()
                .any(|(start, end)| (start.line, start.column) <= at && at < (end.line, end.column))
        };
        for (index, line) in text.lines().enumerate() {
            let is_a_comment = |&(at, _): &(usize, &str)| {
                let doc = line[at + 2..].starts_with(['/', '!']) || line[..at].ends_with('/');
                let column = line[..at].chars().count();
                !doc && !in_a_literal(LineColumn {
                    line: index + 1,
                    column,
                })
            };
            if line.match_indices("//").any(|found| is_a_comment(&found)) {
                found.push(format!("{file}:{}", index + 1));
            }
        }
    }
    found
}

/// Adds the start and the end of each literal in `tokens` to `spans`.
fn literal_spans(tokens: TokenStream, spans: &mut Vec<(LineColumn, LineColumn)>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => literal_spans(group.stream(), spans),
            TokenTree::Literal(literal) => {
                spans.push((literal.span().start(), literal.span().end()));
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) => {}
        }
    }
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

/// The names that `lib.rs` takes from its modules, such as `pub use self::module::name`.
fn root_names(lib: &syn::File) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for item in &lib.items {
        match item {
            Item::Use(item) => {
                for path in expand(&item.tree) {
                    if let [first, module, .., name] = path.as_slice()
                        && first == "self"
                    {
                        names.insert(name.clone(), module.clone());
                    }
                }
            }
            Item::Mod(item) => {
                let uses = item.content.iter().flat_map(|(_, items)| items);
                for path in uses.filter_map(|item| match item {
                    Item::Use(item) => Some(expand(&item.tree)),
                    _ => None,
                }) {
                    if let Some([_, module, ..]) = path.first().map(Vec::as_slice) {
                        names.insert(item.ident.to_string(), module.clone());
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// Each path that a `use` item names, such as `crate::module::Name` in `use crate::module::{Name}`.
fn expand(tree: &UseTree) -> Vec<Vec<String>> {
    fn walk(tree: &UseTree, prefix: &mut Vec<String>, paths: &mut Vec<Vec<String>>) {
        let mut leaf = |name: String| {
            let mut path = prefix.clone();
            path.push(name);
            paths.push(path);
        };
        match tree {
            UseTree::Path(tree) => {
                prefix.push(tree.ident.to_string());
                walk(&tree.tree, prefix, paths);
                prefix.pop();
            }
            UseTree::Name(tree) => leaf(tree.ident.to_string()),
            UseTree::Rename(tree) => leaf(tree.ident.to_string()),
            UseTree::Glob(_) => leaf("*".to_owned()),
            UseTree::Group(group) => {
                for tree in &group.items {
                    walk(tree, prefix, paths);
                }
            }
        }
    }

    let mut paths = Vec::new();
    walk(tree, &mut Vec::new(), &mut paths);
    paths
}

/// Collects each path of a file: in `use` items, in code, and in the tokens of macro calls.
#[derive(Default)]
struct Paths {
    /// How many `mod` blocks deep the visit is.
    depth: usize,
    found: Vec<(Vec<String>, usize)>,
}

impl Paths {
    fn add(&mut self, mut path: Vec<String>, line: usize) {
        if path.first().is_some_and(|first| first == "super") {
            // Inside a `mod` block, `super` is the module itself. At the top, it is the root.
            if self.depth > 0 {
                return;
            }
            "crate".clone_into(&mut path[0]);
        }
        self.found.push((path, line));
    }

    fn add_tokens(&mut self, tokens: TokenStream) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            at += 1;
            match token {
                TokenTree::Group(group) => self.add_tokens(group.stream()),
                TokenTree::Ident(first) => {
                    let mut path = vec![first.to_string()];
                    while let (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b))) =
                        (tokens.get(at), tokens.get(at + 1))
                        && a.as_char() == ':'
                        && b.as_char() == ':'
                        && let Some(TokenTree::Ident(next)) = tokens.get(at + 2)
                    {
                        path.push(next.to_string());
                        at += 3;
                    }
                    if path.len() > 1 {
                        self.add(path, first.span().start().line);
                    }
                }
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Paths {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.depth += 1;
        visit::visit_item_mod(self, item);
        self.depth -= 1;
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let line = item.span().start().line;
        for path in expand(&item.tree) {
            self.add(path, line);
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segments = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string());
        self.add(segments.collect(), path.span().start().line);
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        visit::visit_macro(self, mac);
        self.add_tokens(mac.tokens.clone());
    }
}

/// The last segment of `path`, such as `name` of `module::name`.
fn last(path: &syn::Path) -> String {
    path.segments
        .last()
        .map_or_default(|segment| segment.ident.to_string())
}

/// The line of each doc comment on an item that isn't `pub`. A variant, and an item of a trait or
/// of a trait's impl, is as public as its enum or its trait. A `#[macro_export]` macro is public.
#[derive(Default)]
struct PrivateDocs(Vec<usize>);

impl PrivateDocs {
    fn docs(&mut self, attributes: &[syn::Attribute], visibility: &syn::Visibility) {
        if matches!(visibility, syn::Visibility::Public(_)) {
            return;
        }
        let docs = attributes.iter().filter(|attribute| {
            attribute.path().is_ident("doc") && matches!(attribute.style, syn::AttrStyle::Outer)
        });
        self.0.extend(docs.map(|doc| doc.span().start().line));
    }

    fn fields(&mut self, fields: &syn::Fields, visibility: Option<&syn::Visibility>) {
        for field in fields {
            self.docs(&field.attrs, visibility.unwrap_or(&field.vis));
        }
    }
}

impl Visit<'_> for PrivateDocs {
    fn visit_item(&mut self, item: &Item) {
        let private = syn::Visibility::Inherited;
        match item {
            Item::Const(item) => self.docs(&item.attrs, &item.vis),
            Item::Fn(item) => self.docs(&item.attrs, &item.vis),
            Item::Mod(item) => self.docs(&item.attrs, &item.vis),
            Item::Static(item) => self.docs(&item.attrs, &item.vis),
            Item::Type(item) => self.docs(&item.attrs, &item.vis),
            Item::Use(item) => self.docs(&item.attrs, &item.vis),
            Item::Macro(item) => {
                let exported = item
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("macro_export"));
                if !exported {
                    self.docs(&item.attrs, &private);
                }
            }
            Item::Struct(item) => {
                self.docs(&item.attrs, &item.vis);
                self.fields(&item.fields, None);
            }
            Item::Enum(item) => {
                self.docs(&item.attrs, &item.vis);
                for variant in &item.variants {
                    self.docs(&variant.attrs, &item.vis);
                    self.fields(&variant.fields, Some(&item.vis));
                }
            }
            Item::Trait(item) => {
                self.docs(&item.attrs, &item.vis);
                for inner in &item.items {
                    let attributes = match inner {
                        syn::TraitItem::Const(inner) => &inner.attrs,
                        syn::TraitItem::Fn(inner) => &inner.attrs,
                        syn::TraitItem::Type(inner) => &inner.attrs,
                        _ => continue,
                    };
                    self.docs(attributes, &item.vis);
                }
            }
            Item::Impl(item) if item.trait_.is_none() => {
                for inner in &item.items {
                    match inner {
                        syn::ImplItem::Const(inner) => self.docs(&inner.attrs, &inner.vis),
                        syn::ImplItem::Fn(inner) => self.docs(&inner.attrs, &inner.vis),
                        syn::ImplItem::Type(inner) => self.docs(&inner.attrs, &inner.vis),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        visit::visit_item(self, item);
    }
}

/// The code of the functions that cargo-mutants skips, which it mutates in other functions, by
/// line and function. cargo-mutants 27.1 skips each function named `new` of an `impl` or a trait,
/// and each `impl Default`: see `visit_impl_item_fn`, `visit_trait_item_fn`, and `visit_item_impl`
/// in its `src/visit.rs`. In other functions it mutates each binary operator, each `!` and `-`,
/// each arm of a `match` with a `_` arm, each match guard, and each field of a struct literal
/// with `..`. Like cargo-mutants, the visit skips tests.
#[derive(Default)]
struct Unmutated {
    /// The type of the `impl`, or the trait, that the visit is in.
    of_type: String,
    /// The visit is in an `impl Default`.
    in_default: bool,
    /// The function that cargo-mutants skips, and that the visit is in.
    within: Option<String>,
    found: BTreeMap<(usize, String), Vec<String>>,
}

impl Unmutated {
    fn function(
        &mut self,
        name: &syn::Ident,
        attributes: &[syn::Attribute],
        visit: impl FnOnce(&mut Self),
    ) {
        if is_a_test(attributes) {
            return;
        }
        let skipped = self.within.is_none() && (name == "new" || self.in_default);
        if skipped {
            self.within = Some(format!("{}::{name}", self.of_type));
        }
        visit(self);
        if skipped {
            self.within = None;
        }
    }

    fn add(&mut self, at: proc_macro2::Span, code: String) {
        if let Some(function) = &self.within {
            let line = (at.start().line, function.clone());
            self.found.entry(line).or_default().push(code);
        }
    }

    fn add_operator(&mut self, operator: &impl Spanned) {
        let span = operator.span();
        let text = span.source_text().unwrap_or_default();
        self.add(span, format!("`{text}`"));
    }
}

/// `#[cfg(test)]`, or an attribute whose path ends in `test`, such as `#[tokio::test]`.
fn is_a_test(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let cfg_test = attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<syn::Ident>()
                .is_ok_and(|ident| ident == "test");
        cfg_test || last(attribute.path()) == "test"
    })
}

impl Visit<'_> for Unmutated {
    fn visit_item_mod(&mut self, item: &syn::ItemMod) {
        if !is_a_test(&item.attrs) {
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_impl(&mut self, item: &syn::ItemImpl) {
        if is_a_test(&item.attrs) {
            return;
        }
        let of_type = match &*item.self_ty {
            syn::Type::Path(path) => last(&path.path),
            _ => "_".to_owned(),
        };
        let default = item
            .trait_
            .as_ref()
            .is_some_and(|(_, path, _)| last(path) == "Default");
        let outer_type = std::mem::replace(&mut self.of_type, of_type);
        let outer_default = std::mem::replace(&mut self.in_default, default);
        visit::visit_item_impl(self, item);
        self.of_type = outer_type;
        self.in_default = outer_default;
    }

    fn visit_item_trait(&mut self, item: &syn::ItemTrait) {
        if is_a_test(&item.attrs) {
            return;
        }
        let outer = std::mem::replace(&mut self.of_type, item.ident.to_string());
        visit::visit_item_trait(self, item);
        self.of_type = outer;
    }

    fn visit_impl_item_fn(&mut self, item: &syn::ImplItemFn) {
        self.function(&item.sig.ident, &item.attrs, |this| {
            visit::visit_impl_item_fn(this, item);
        });
    }

    fn visit_trait_item_fn(&mut self, item: &syn::TraitItemFn) {
        self.function(&item.sig.ident, &item.attrs, |this| {
            visit::visit_trait_item_fn(this, item);
        });
    }

    fn visit_expr_binary(&mut self, expr: &syn::ExprBinary) {
        self.add_operator(&expr.op);
        visit::visit_expr_binary(self, expr);
    }

    fn visit_expr_unary(&mut self, expr: &syn::ExprUnary) {
        if matches!(expr.op, syn::UnOp::Not(_) | syn::UnOp::Neg(_)) {
            self.add_operator(&expr.op);
        }
        visit::visit_expr_unary(self, expr);
    }

    fn visit_expr_match(&mut self, expr: &syn::ExprMatch) {
        let wild = |arm: &syn::Arm| matches!(arm.pat, syn::Pat::Wild(_));
        let has_wild = expr.arms.iter().any(wild);
        for arm in &expr.arms {
            if let Some((if_token, _)) = &arm.guard {
                self.add(if_token.span, "a match guard".to_owned());
            } else if has_wild && !wild(arm) {
                self.add(arm.pat.span(), "an arm of a `match` with `_`".to_owned());
            }
        }
        visit::visit_expr_match(self, expr);
    }

    fn visit_expr_struct(&mut self, expr: &syn::ExprStruct) {
        if expr.rest.is_some() {
            for field in &expr.fields {
                if let syn::Member::Named(name) = &field.member {
                    self.add(name.span(), format!("the field `{name}` beside `..`"));
                }
            }
        }
        visit::visit_expr_struct(self, expr);
    }
}
