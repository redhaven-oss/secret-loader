use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::console;

/// The application, with no secret. `src/main.rs` adds them, and `testing::configure` adds values
/// of its own.
pub fn configure() -> ApplicationBuilder {
    Application::configure().with_commands(|commands, _| {
        commands.add::<console::CheckPayments>();
        commands.add::<console::LogIn>();
    })
}
