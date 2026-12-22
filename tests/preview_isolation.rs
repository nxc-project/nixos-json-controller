#![cfg(target_os = "linux")]

use nixos_json_controller::nixos::{config::ConfigState, discovery::DiscoveryMetadata};
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ORIGINALS: [(&str, &str); 3] = [
    ("flake.nix", "{}"),
    (
        "a.nix",
        "{ environment.systemPackages = [ pkgs.alpha.tool ]; }",
    ),
    (
        "b.nix",
        "{ environment.systemPackages = [ pkgs.beta.tool ]; }",
    ),
];

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("nxc-{name}-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let fixture = Fixture(root.canonicalize().unwrap());
    for (file, content) in ORIGINALS {
        fs::write(fixture.0.join(file), content).unwrap();
    }
    fixture
}

#[test]
fn full_attribute_selects_only_its_declaring_module() {
    let Fixture(ref root) = fixture("declarations");
    let config = ConfigState::discover(root).unwrap();
    for (target, expected) in [("alpha.tool", "a.nix"), ("beta.tool", "b.nix")] {
        assert_eq!(config.package_declarations(target), [root.join(expected)]);
    }
    assert!(config.package_declarations("tool").is_empty());
}

// Run with cargo test --test preview_isolation -- --ignored.
#[test]
#[ignore = "requires bubblewrap and permission to create a mount namespace"]
fn removal_preview_isolates_attributes_with_the_same_leaf() {
    let Fixture(ref root) = fixture("isolation");
    fs::create_dir(root.join("nxc")).unwrap();
    let state = serde_json::json!({
        "flake_root": "/fixture", "flake_file": "/fixture/flake.nix",
        "selection_method": "ExplicitCli", "selected_configuration": {"name": "fixture"},
        "metadata": DiscoveryMetadata::capture(root).unwrap()
    });
    fs::write(root.join("nxc/discovery.json"), state.to_string()).unwrap();

    // Both definitions contribute the same output. Only the full attribute
    // in the source module distinguishes the requested declaration.
    let nix = r#"case "$4" in
    --apply) echo '[["tool-1"]]' ;;
    *.environment.systemPackages.definitionsWithLocations)
        case "$SCENARIO" in
            error) echo "fixture evaluation error" >&2; exit 1 ;;
            invalid) echo "not json"; exit 0 ;;
        esac
        echo '[{"file":"a.nix","value":["/nix/store/00000000000000000000000000000000-tool-1"]},
               {"file":"b.nix","value":["/nix/store/00000000000000000000000000000000-tool-1"]}]' ;;
    *) exit 1 ;;
esac"#;
    for (name, script) in [
        ("nix", nix),
        ("nix-store", "exit 0"),
        ("systemctl", "exit 0"),
        ("sudo", ": > /fixture/unexpected; exit 1"),
        ("nixos-rebuild", ": > /fixture/unexpected; exit 1"),
    ] {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    let bwrap = env::split_paths(&env::var_os("PATH").expect("PATH is required"))
        .map(|dir| dir.join("bwrap"))
        .find(|p| {
            p.is_file()
                && p.metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
        })
        .expect("install bubblewrap on PATH")
        .canonicalize()
        .unwrap();

    for (target, scenario, expected) in [
        ("alpha.tool", "ok", "a.nix"),
        ("beta.tool", "ok", "b.nix"),
        ("alpha.tool", "error", "fixture evaluation error"),
        (
            "alpha.tool",
            "invalid",
            "failed to parse definitionsWithLocations",
        ),
    ] {
        // SystemState scans /run/current-system directly, even with mocked commands.
        let output = Command::new(&bwrap)
            .env_clear()
            .args([
                "--ro-bind-try",
                "/nix/store",
                "/nix/store",
                "--ro-bind-try",
                "/lib",
                "/lib",
                "--ro-bind-try",
                "/lib64",
                "/lib64",
                "--ro-bind",
                "/bin/sh",
                "/bin/sh",
                "--dev",
                "/dev",
                "--dir",
                "/run/current-system/sw/bin",
                "--ro-bind",
                env!("CARGO_BIN_EXE_nixos-json-controller"),
                "/nxc",
                "--bind",
            ])
            .arg(root)
            .args([
                "/fixture",
                "--chdir",
                "/fixture",
                "--setenv",
                "SCENARIO",
                scenario,
                "--setenv",
                "PATH",
                "/fixture",
                "--setenv",
                "XDG_CONFIG_HOME",
                "/fixture",
                "--",
                "/nxc",
                "r",
                target,
                "--dry-run",
            ])
            .output()
            .expect("isolated preview requires bubblewrap (bwrap)");
        assert!(!root.join("unexpected").exists());
        for (file, content) in ORIGINALS {
            assert_eq!(
                fs::read(root.join(file)).unwrap(),
                content.as_bytes(),
                "{file}"
            );
        }
        if scenario != "ok" {
            assert!(!output.status.success(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected),
                "{output:?}"
            );
            continue;
        }
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        for line in [
            format!("Target: {target}"),
            "Strategy: evaluated-provenance".into(),
            "Affected files: 1".into(),
        ] {
            assert!(stdout.lines().any(|s| s.trim() == line), "{stdout}");
        }
        let files: Vec<_> = stdout
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("/fixture/"))
            .collect();
        assert_eq!(files, [format!("/fixture/{expected}")], "{stdout}");
        assert!(
            stdout.contains("Dry run: no configuration changes"),
            "{stdout}"
        );
    }
}
