use nixos_json_controller::nixos::status::PackageState;
use serde_json::{json, to_value};

#[test]
fn package_state_json_preserves_attribute_paths_order_and_unknown_flags() {
    let states = [
        PackageState {
            name: "pkgs.preview.editor".into(),
            configured: Some(true),
            active: Some(false),
        },
        PackageState {
            name: "pkgs.current.editor".into(),
            configured: Some(true),
            active: Some(true),
        },
        PackageState {
            name: "pkgs.legacy.editor".into(),
            configured: Some(false),
            active: Some(true),
        },
        PackageState {
            name: "pkgs.missing.editor".into(),
            configured: None,
            active: None,
        },
    ];
    let expected = json!([
        {"name": "pkgs.preview.editor", "configured": true, "active": false},
        {"name": "pkgs.current.editor", "configured": true, "active": true},
        {"name": "pkgs.legacy.editor", "configured": false, "active": true},
        {"name": "pkgs.missing.editor", "configured": null, "active": null}
    ]);

    for (index, state) in states.iter().enumerate() {
        assert_eq!(to_value(state).unwrap(), expected[index], "{}", state.name);
    }
    assert_eq!(to_value(&states).unwrap(), expected);
}
