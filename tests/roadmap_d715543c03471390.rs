use nixos_json_controller::command::Action;
use nixos_json_controller::core::NxcCore;
use nixos_json_controller::planner::{ExecutionPlan, PlanDetails};
use nixos_json_controller::resolver::ResolvedTarget;

fn assert_preview_unverified(action: Action, details: PlanDetails) {
    let plan = ExecutionPlan {
        action,
        target: ResolvedTarget {
            name: "firefox".into(),
        },
        dry_run: true,
        details: Some(details),
    };

    let outcome = NxcCore::execute_with_outcome(plan, None).expect("preview should succeed");
    assert!(!outcome.state_verified);
}

#[test]
fn declared_not_active_install_preview_does_not_verify_state() {
    assert_preview_unverified(
        Action::InstallPackage,
        PlanDetails {
            strategy: "declared-not-active".into(),
            affected_files: vec!["modules/browser.nix".into()],
            change_required: false,
            rebuild_required: true,
            reason: "package is declared in the NixOS configuration but is not present in the active system".into(),
        },
    );
}

#[test]
fn system_only_removal_preview_does_not_verify_state() {
    assert_preview_unverified(
        Action::RemovePackage,
        PlanDetails {
            strategy: "system-only".into(),
            affected_files: Vec::new(),
            change_required: false,
            rebuild_required: true,
            reason: "package is present in the active system but has no local evaluated declaration; rebuild is required to remove it from the active system".into(),
        },
    );
}
