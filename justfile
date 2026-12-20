# Timer App (GPUI). `just` lists the commands.

_default:
    @just --list --unsorted

# Run the app
dev:
    cargo run -p timer-desktop

# Run the app, optimized
run:
    cargo run --release -p timer-desktop

# Type-check
check:
    cargo check --workspace --all-targets

# Run the tests
test:
    cargo test --workspace

# Check formatting and clippy
lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# macOS: .app + .dmg; Windows: .exe (NSIS) + .msi.
# Needs `cargo install cargo-packager --version 0.11.8 --locked`.

# Build this system's installers into dist/
package:
    cargo build --release --locked -p timer-desktop
    cargo packager --release -p timer-desktop --formats {{ if os() == "macos" { "app,dmg" } else if os() == "windows" { "nsis,wix" } else { "deb,appimage" } }}
