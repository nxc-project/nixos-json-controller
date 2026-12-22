use nixos_json_controller::nixos::{
    config::{ConfigFile, ConfigState, WriteSafety},
    system::SystemState,
    write_strategy::{PackageInstallStrategy, install_package_strategy},
};

#[test]
fn replanning_install_reports_only_files_declaring_the_requested_package() {
    let file = |path: &str, package: &str| ConfigFile {
        path: path.into(),
        has_system_packages: true,
        has_systemd_services: false,
        has_service_options: false,
        declared_packages: [package.to_owned()].into(),
        declared_services: Default::default(),
        imports: Vec::new(),
        write_safety: WriteSafety::Safe,
    };
    let mut config = ConfigState {
        files: vec![file("browser.nix", "firefox-esr")],
    };
    let system = SystemState {
        current_generation: "synthetic-generation".into(),
        binaries: Default::default(),
        packages: Default::default(),
        enabled_services: Default::default(),
    };

    assert_eq!(
        install_package_strategy(&config, &system, "pkgs.firefox"),
        PackageInstallStrategy::ExistingFile {
            path: "browser.nix".into(),
        }
    );

    config.files.push(file("desktop.nix", "firefox"));
    config.files.push(file("work.nix", "firefox"));
    assert_eq!(
        install_package_strategy(&config, &system, "pkgs.firefox"),
        PackageInstallStrategy::AlreadyDeclared {
            paths: vec!["desktop.nix".into(), "work.nix".into()],
        }
    );
}
