use std::process::Command;

#[test]
fn usage_and_error_exit_codes() {
    for (args, code, message) in [
        (vec![], 0, "Use nxc --help"),
        (vec!["--help"], 0, "--dry-run"),
        (vec!["--version"], 0, env!("CARGO_PKG_VERSION")),
        (vec!["search"], 1, "invalid command arguments"),
        (
            vec!["list", "--dry-run"],
            1,
            "only valid for configuration actions",
        ),
        (vec!["--dry-run", "r", "bad/path"], 1, "unknown target"),
        (vec!["--unknown"], 2, "unexpected argument"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_nixos-json-controller"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        let stream = if code == 0 {
            output.stdout
        } else {
            output.stderr
        };
        assert!(
            String::from_utf8_lossy(&stream).contains(message),
            "{args:?} {stream:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn preview_prints_prepared_plan_without_mutating_the_fixture() {
    use nixos_json_controller::nixos::discovery::DiscoveryMetadata;
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    // SystemState resolves the live generation path even with mocked commands.
    if !Path::new("/run/current-system/sw/bin").is_dir() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nxc-preview-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let config = root.join("nxc");
    fs::create_dir(&config).unwrap();
    let flake = root.join("flake.nix");
    fs::write(&flake, "{}").unwrap();
    let module = root.join("configuration.nix");
    let original = "{ services.openssh.enable = false; }";
    fs::write(&module, original).unwrap();
    let state = serde_json::json!({
        "flake_root":root,"flake_file":flake,"selection_method":"ExplicitCli",
        "selected_configuration":{"name":"fixture"},
        "metadata":DiscoveryMetadata::capture(&root).unwrap()
    });
    fs::write(config.join("discovery.json"), state.to_string()).unwrap();
    for (name, script) in [
        ("nix-store", "exit 0"),
        ("systemctl", "exit 0"),
        ("nix", "echo '[]'"),
        ("sudo", ": > unexpected; exit 1"),
        ("nixos-rebuild", ": > unexpected; exit 1"),
    ] {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_nixos-json-controller"))
        .current_dir(&root)
        .env("XDG_CONFIG_HOME", &root)
        .env("PATH", &root)
        .args(["e", "ssh", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    for marker in [
        "Execution Plan",
        "Target: openssh",
        "Strategy:",
        "Dry run: no configuration changes",
    ] {
        assert!(stdout.contains(marker), "{stdout}");
    }
    assert_eq!(fs::read_to_string(module).unwrap(), original);
    assert!(!root.join("unexpected").exists());
    fs::remove_dir_all(root).unwrap();
}
