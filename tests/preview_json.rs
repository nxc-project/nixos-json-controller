use std::process::Command;

#[test]
fn json_requires_dry_run_before_discovery() {
    let output = Command::new(env!("CARGO_BIN_EXE_nixos-json-controller"))
        .env_clear()
        .args(["e", "ssh", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("--dry-run"), "{error}");
}

#[cfg(target_os = "linux")]
#[ignore = "requires bubblewrap and permission to create a mount namespace"]
#[test]
fn json_preview_only_emits_plan_fields() {
    use nixos_json_controller::nixos::discovery::DiscoveryMetadata;
    use serde_json::{Value, json};
    use std::{fs, os::unix::fs::PermissionsExt};

    let root = std::env::temp_dir().join(format!("nxc-json-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("nxc")).unwrap();
    let flake = root.join("flake.nix");
    fs::write(&flake, "{}").unwrap();
    let module = root.join("configuration.nix");
    let original = "{ services.openssh.enable = false; }";
    fs::write(&module, original).unwrap();
    let state = json!({
        "flake_root":"/fixture","flake_file":"/fixture/flake.nix","selection_method":"ExplicitCli",
        "selected_configuration":{"name":"fixture"},
        "metadata":DiscoveryMetadata::capture(&root).unwrap()
    });
    fs::write(root.join("nxc/discovery.json"), state.to_string()).unwrap();
    for (name, script) in [
        ("nix-store", "exit 0"),
        ("systemctl", "exit 0"),
        (
            "nix",
            r#"read -r definitions < definitions.json
echo "$definitions""#,
        ),
    ] {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    for enabled in [false, true] {
        let definitions = json!([{"file":"/fixture/configuration.nix","value":enabled}]);
        fs::write(root.join("definitions.json"), definitions.to_string()).unwrap();
        let mut command = Command::new("bwrap");
        command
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
            .arg(&root)
            .args([
                "/fixture",
                "--chdir",
                "/fixture",
                "--clearenv",
                "--setenv",
                "XDG_CONFIG_HOME",
                "/fixture",
                "--setenv",
                "PATH",
                "/fixture",
                "--",
                "/nxc",
            ])
            .args(["--json", "e", "ssh", "--dry-run"]);
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            json!({
                "target":"openssh",
                "change_required":!enabled,
                "rebuild_required":!enabled,
                "affected_files":["/fixture/configuration.nix"]
            })
        );
        assert!(output.stdout.ends_with(b"\n"));

        let failed = command
            .stdout(
                fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            )
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&failed.stderr);
        assert_eq!(failed.status.code(), Some(1), "{error}");
        assert!(
            error.contains("error: ") && error.contains("os error 28"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&module).unwrap(), original);
    }
    fs::remove_dir_all(root).unwrap();
}
