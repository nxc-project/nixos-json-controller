pub(super) fn print_plan(plan: &nixos_json_controller::planner::ExecutionPlan) {
    println!("Execution Plan");
    println!();
    println!("  Action: {:?}", plan.action);
    println!("  Target: {}", plan.target.name);

    if let Some(details) = &plan.details {
        println!("  Strategy: {}", details.strategy);
        println!("  Change required: {}", yes_no(details.change_required));
        println!("  Rebuild required: {}", yes_no(details.rebuild_required));
        println!("  Reason: {}", details.reason);
        println!("  Affected files: {}", details.affected_files.len());

        for path in &details.affected_files {
            println!("    {}", path.display());
        }
    }

    if plan.dry_run {
        println!();
        println!("Dry run: no configuration changes or rebuild will be performed.");
    }
}

pub(super) fn print_locations(label: &str, paths: &[std::path::PathBuf]) {
    println!("{}: {}", label, paths.len());

    for path in paths {
        println!("  {}", path.display());
    }
}

pub(super) fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

pub(super) fn selection_method_name(
    method: &nixos_json_controller::nixos::discovery::SelectionMethod,
) -> &'static str {
    use nixos_json_controller::nixos::discovery::SelectionMethod;

    match method {
        SelectionMethod::ExplicitCli => "explicit CLI",
        SelectionMethod::ConfigFile => "config file",
        SelectionMethod::EnvironmentVariable => "environment variable",
        SelectionMethod::UniqueCandidate => "unique candidate",
        SelectionMethod::HostnameMatch => "hostname match",
        SelectionMethod::SystemMatch => "system match",
        SelectionMethod::UserSelection => "user selection",
    }
}

pub(super) fn print_plan_json(
    plan: &nixos_json_controller::planner::ExecutionPlan,
) -> Result<(), String> {
    #[derive(serde::Serialize)]
    struct Preview<'a> {
        target: &'a str,
        change_required: bool,
        rebuild_required: bool,
        affected_files: &'a [std::path::PathBuf],
    }

    let details = plan.details.as_ref().ok_or("missing plan details")?;
    let preview = Preview {
        target: &plan.target.name,
        change_required: details.change_required,
        rebuild_required: details.rebuild_required,
        affected_files: &details.affected_files,
    };
    let json = serde_json::to_string(&preview).map_err(|e| e.to_string())?;
    use std::io::Write;
    writeln!(std::io::stdout(), "{json}").map_err(|e| e.to_string())
}
