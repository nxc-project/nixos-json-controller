# Testing and CI coverage

NXC uses separate checks for portable Rust logic, the frontend, the Tauri wrapper, and Nix packaging. Passing CI is not the same as validating a real NixOS activation on a user's machine.

## Checks run in CI

| Area | CI check | What it covers |
| --- | --- | --- |
| Root Rust crate | `cargo fmt --all -- --check` | Formatting for the root crate's Rust source and tests |
| Tauri Rust crate | `cargo fmt --manifest-path frontend/src-tauri/Cargo.toml --all -- --check` | Formatting for the separately managed Tauri crate |
| Rust logic | `cargo test --all-targets` | Root crate unit and integration tests on the CI host |
| Rust static analysis | `cargo clippy --all-targets --all-features` | Clippy diagnostics for root-crate targets and features |
| Root Rust build | `cargo check`, `cargo build` | Root crate compilation and build |
| Tauri wrapper | `cargo check --manifest-path frontend/src-tauri/Cargo.toml` | Compile-checks the Tauri crate and its native Linux build dependencies |
| Frontend tests | `pnpm test` | Discovers and executes Node test files, including newly added `*.test.mjs` tests |
| Frontend lint | `pnpm lint` | ESLint checks for configured TypeScript and TSX sources |
| Frontend build | `pnpm build` | TypeScript project build/type-check followed by Vite production build |
| GUI package | `nix build .#nxc-app --no-link --print-out-paths` | Builds the Tauri GUI package and checks the executable, Desktop Entry, static icons, and AppStream / GSettings wrapper configuration |
| CLI package | `nix build .#default --no-link --print-out-paths` | Builds the CLI Flake package and validates its packaging/wrapper steps |

Cargo tests are executed by the dedicated Rust test job. The Flake derivation keeps `doCheck = false`, so Nix packaging validation does not silently substitute for the Cargo test job or repeat the suite in the package build.

The separate Nix-availability smoke test runs the ignored `nix_command_is_available` test after installing Nix. This only verifies that the Nix command can be invoked in that environment; it does not run `nixos-rebuild switch` against a real system.

## Not fully covered by hosted CI

The standard GitHub-hosted Linux runner is not a disposable NixOS machine configured like a user's host. CI does not prove the behavior of:

- real `sudo` password prompting and credential caching;
- a full `nixos-rebuild switch` and system activation on NixOS;
- recovery after a rebuild fails part-way through activation on a live system;
- interactive desktop/WebView behavior, including native authentication dialogs.

Changes to those paths still require a NixOS VM or a real NixOS test machine. Keep those checks separate from portable unit tests and record the environment and result when running them.

### Discover recommendation round trip (#216)

With an isolated WebView and mocked Tauri IPC, delay catalog preparation and
reject remote ranking updates. With the bundled ranking, expect 132 provisional
IDs and no catalog batch before preparation settles. Fail the first preparation
and lookup, then retry. Check that fallback cards remain and that a successful
lookup requests 40, 40, 40 and 28 IDs in ranking order. Open the first card
(git), return and count calls again. A complete lookup should add zero calls
(71cbbc7 added four). A partial result, changed ranking or explicit refresh
must still allow another lookup. Check horizontal navigation, state badges and
disabled actions for unknown state without attempting an installation.

### Sidebar paint regression (#134)

Use a private headless Wayland output with nested Niri, animations and startup
overlay off. In a fullscreen WebKitGTK window, wait for recommendation and
state updates to settle. Over the main pane send ten wheel events down and ten
up at 50 ms intervals, first one notch then eight per event. Record successive
frames. Compare the sidebar interior against its resting pixels separately
from changes in the scrolling pane. Check background loss, displaced glyphs
and duplicated labels independently. Sample the count of aside.bg-sidebar
and its first child's bounding rect on scroll (one element, top 40 CSS px).

On 71cbbc7 with Niri 26.04 and WebKitGTK 2.54.1 on Intel ADL GT2, all 62
samples matched. Making only the sticky child's background transparent in
the inspector caused two white patches in 45 samples. Neither run reproduced
double text. Keep compositing enabled and repeat on affected hardware.
