//! The test application, which calls the same `configure` as `src/main.rs`. It contacts no vault.

#[path = "../../../tests/common/mod.rs"]
mod common;

use app::payments::Payments;
use app::testing::configure;
use common::{Vault, alone};

/// SecretSpec writes each access to a log in the home folder. The binary's load makes that log,
/// as `tests/binary.rs` checks. The test application makes none.
#[test]
fn the_test_application_contacts_no_provider() {
    let home = Vault::new("test_application");
    let folder = home.folder().to_str().unwrap();
    let variables = [("HOME", folder), ("XDG_STATE_HOME", folder)];
    let name = "the_test_application_contacts_no_provider";
    if alone(name, &variables).is_some() {
        assert!(!home.folder().join("secretspec").exists());
        return;
    }

    let app = configure().create();

    let payments: &Payments = app.config().section();
    assert_eq!(payments.key.as_deref(), Some("a test key"));
    assert_eq!(payments.region, None, "a load would give the default");
}
