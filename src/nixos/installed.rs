//! Discovery-scoped inventory. No catalog search or per-attribute Nix evaluation.
use super::{
    catalog,
    config::ConfigState,
    discovery::{self, DiscoveryContext},
    module,
    provenance::{self, EvaluatedProvenance, PackageOutputs},
    system::{self, PackageSystemSnapshot},
    writer,
};
use crate::{command::Action, core::NxcCore, executor::Executor, planner::ExecutionPlan};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub struct Inventory {
    discovery: PathBuf,
    root: Option<PathBuf>,
    configuration: Option<String>,
    error: Option<&'static str>,
    apps: Vec<App>,
}

#[derive(Serialize, Clone)]
struct App {
    id: String,
    name: String,
    configured: Option<bool>,
    active: Option<bool>,
    files: Vec<PathBuf>,
    binaries: Vec<PathBuf>,
    blocked: Option<&'static str>,
    removal: Option<Removal>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Removal {
    pub id: String,
    root: PathBuf,
    configuration: String,
    file: PathBuf,
    revision: String,
    output: String,
}

pub fn list() -> Result<Inventory, String> {
    let discovery = discovery::state_path()?;
    let mut result = Inventory {
        discovery,
        root: None,
        configuration: None,
        error: None,
        apps: Vec::new(),
    };
    if !result
        .discovery
        .try_exists()
        .map_err(|_| "Discovery の保存先を確認できません")?
    {
        result.error = Some("Discovery は未設定です。nxc discover を実行してください。");
        return Ok(result);
    }
    let Ok(context) = DiscoveryContext::load() else {
        result.error =
            Some("Discovery を読み込めません。設定を確認し、nxc discover を再実行してください。");
        return Ok(result);
    };
    result.root = Some(context.flake_root().to_owned());
    result.configuration = Some(context.configuration_name().into());
    match inventory(&context) {
        Ok(apps) => result.apps = apps,
        Err(_) => {
            result.error = Some(
                "設定の宣言または状態を取得できません。Flake と Nix の評価結果を確認してください。",
            )
        }
    }
    Ok(result)
}

fn inventory(context: &DiscoveryContext) -> Result<Vec<App>, String> {
    let root = context.flake_root();
    let configuration = context.configuration_name();
    let definitions =
        provenance::evaluate_option(root, configuration, "environment.systemPackages")?;
    let config = ConfigState::discover(root)?;
    let local = LocalDeclarations::read(root, &definitions)?;
    let ids: Vec<_> = local.names.keys().cloned().collect();
    if ids.is_empty() && !local.by_output.is_empty() {
        return Err("no identifiable package attributes".into());
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let outputs = provenance::evaluate_package_paths(root, configuration, &ids)?;
    let system = PackageSystemSnapshot::discover().ok();
    let binaries = system::discover_binaries(Path::new("/run/current-system/sw/bin"))
        .unwrap_or_default()
        .into_values()
        .filter_map(|path| Some((path.canonicalize().ok()?, path)))
        .collect::<Vec<_>>();
    let snapshot = Snapshot {
        root,
        configuration,
        config: &config,
        local: &local,
        system: system.as_ref(),
        binaries: &binaries,
    };
    Ok(ids
        .into_iter()
        .zip(outputs)
        .map(|(id, output)| snapshot.inspect(id, output))
        .collect())
}

#[derive(Default)]
struct LocalDeclarations {
    sources: BTreeMap<PathBuf, String>,
    names: BTreeMap<String, Vec<PathBuf>>,
    by_output: BTreeMap<String, Vec<PathBuf>>,
    editable: BTreeSet<PathBuf>,
}

impl LocalDeclarations {
    fn read(root: &Path, definitions: &EvaluatedProvenance) -> Result<Self, String> {
        let mut local = Self::default();
        for definition in &definitions.definitions {
            let Some(path) = provenance::resolve_definition_file(root, &definition.file) else {
                if definition.file.starts_with(root) {
                    return Err("missing declaration source".into());
                }
                continue;
            };
            let file = writer::resolve_write_target(root, &path)?;
            for value in definition.value.as_array().ok_or("invalid package list")? {
                let output = value.as_str().ok_or("invalid package output")?;
                local
                    .by_output
                    .entry(output.into())
                    .or_default()
                    .push(file.clone());
            }
            if local.sources.contains_key(&file) {
                continue;
            }
            let source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let names = match module::editable_package_names(&source) {
                Ok(names) => {
                    local.editable.insert(file.clone());
                    names
                }
                Err(_) => super::config::parse_system_package_names(&source),
            };
            // Preserve duplicate atoms even in one file. The writer requires exactly one.
            for name in names {
                local.names.entry(name).or_default().push(file.clone());
            }
            local.sources.insert(file, source);
        }
        Ok(local)
    }
}

struct Snapshot<'a> {
    root: &'a Path,
    configuration: &'a str,
    config: &'a ConfigState,
    local: &'a LocalDeclarations,
    system: Option<&'a PackageSystemSnapshot>,
    binaries: &'a [(PathBuf, PathBuf)],
}

impl Snapshot<'_> {
    fn inspect(&self, id: String, output: Option<PackageOutputs>) -> App {
        let mut files = self.local.names.get(&id).cloned().unwrap_or_default();
        let matches = output
            .as_ref()
            .and_then(|o| self.local.by_output.get(&o.declared))
            .map(Vec::as_slice)
            .unwrap_or_default();
        let configured = output
            .as_ref()
            .map(|_| matches.iter().any(|p| files.contains(p)));
        let active = output
            .as_ref()
            .and_then(|o| self.system.map(|s| s.has_any_package_output(&o.linked)));
        let binaries = self
            .binaries
            .iter()
            .filter(|(target, _)| {
                active == Some(true)
                    && output
                        .as_ref()
                        .is_some_and(|o| o.linked.iter().any(|path| target.starts_with(path)))
            })
            .map(|(_, path)| path.clone())
            .collect();
        let eligibility = (|| {
            if active.is_none() {
                return Err("状態を取得できないため削除できません");
            }
            if configured != Some(true) {
                return Err("評価結果と宣言元が一致しないため管理対象外です");
            }
            if files.len() != 1 || matches.len() != 1 {
                return Err("複数の宣言があるため削除できません");
            }
            let file = &files[0];
            let source = &self.local.sources[file];
            if !self.config.is_safe_write_target(file)
                || !self.local.editable.contains(file)
                || !NxcCore::resolve(Action::RemovePackage, &id)
                    .is_ok_and(|target| target.name == id)
            {
                return Err("安全に変更できる設定ではありません");
            }
            Ok(Removal {
                id: id.clone(),
                root: self.root.into(),
                configuration: self.configuration.into(),
                file: file.clone(),
                output: output.as_ref().ok_or(CHANGED)?.declared.clone(),
                revision: revision(source),
            })
        })();
        files.sort();
        files.dedup();
        App {
            name: catalog::cached_display_name(&id).unwrap_or_else(|| id.clone()),
            id,
            configured,
            active,
            files,
            binaries,
            blocked: eligibility.as_ref().err().copied(),
            removal: eligibility.ok(),
        }
    }
}

// Optimistic concurrency check only. Authority comes from a fresh inventory and plan.
fn revision(source: &str) -> String {
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

const CHANGED: &str = "削除対象または設定が変更されました。一覧を更新して再確認してください。";

pub fn remove(confirmed: Removal, password: Option<&str>) -> Result<(), String> {
    let plan = NxcCore::plan(Action::RemovePackage, &confirmed.id)
        .map_err(|_| "削除計画を作成できません。設定とパッケージを確認してください。")?;
    let current = list()?;
    checked_remove(&confirmed, current, plan, |plan| {
        let config = ConfigState::discover(&confirmed.root)?;
        let context = DiscoveryContext::load()?;
        if context.flake_root() != confirmed.root
            || context.configuration_name() != confirmed.configuration
            || writer::resolve_write_target(context.flake_root(), &confirmed.file)?
                != confirmed.file
            || revision(&fs::read_to_string(&confirmed.file).map_err(|_| CHANGED)?)
                != confirmed.revision
        {
            return Err(CHANGED.into());
        }
        let outcome =
            Executor::execute_confirmed_removal(plan, password, &context, &config, &confirmed.file)
                .map_err(|e| e.to_string())?;
        if !outcome.state_verified {
            return Err("削除結果を検証できませんでした".into());
        }
        Ok(())
    })
}

fn checked_remove(
    confirmed: &Removal,
    current: Inventory,
    plan: ExecutionPlan,
    execute: impl FnOnce(ExecutionPlan) -> Result<(), String>,
) -> Result<(), String> {
    if current.error.is_some()
        || !current
            .apps
            .iter()
            .any(|app| app.removal.as_ref() == Some(confirmed))
        || !matches!(plan.action, Action::RemovePackage)
        || plan.target.name != confirmed.id
        || plan.dry_run
        || !plan.details.as_ref().is_some_and(|d| {
            d.strategy == "evaluated-provenance"
                && d.change_required
                && d.rebuild_required
                && d.affected_files == [confirmed.file.as_path()]
        })
    {
        return Err(CHANGED.into());
    }
    execute(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        nixos::provenance::OptionDefinition,
        planner::{PlanDetails, Planner},
        resolver::ResolvedTarget,
    };
    const OUTPUT: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-firefox-1";
    const OTHER: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-firefox-1";

    fn fixture(source: &str, values: &[&str], active: Option<&str>) -> App {
        let root = std::env::temp_dir().join(format!(
            "inventory-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("apps.nix");
        fs::write(&file, source).unwrap();
        let definitions = EvaluatedProvenance {
            option: "environment.systemPackages".into(),
            definitions: vec![OptionDefinition {
                file: file.clone(),
                value: serde_json::json!(values),
            }],
        };
        let local = LocalDeclarations::read(&root, &definitions).unwrap();
        let config = ConfigState::discover(&root).unwrap();
        let system = active.map(|output| PackageSystemSnapshot {
            packages: BTreeSet::from([output.into()]),
        });
        let binaries = [(
            PathBuf::from(OUTPUT).join("bin/firefox"),
            "/run/current-system/sw/bin/firefox".into(),
        )];
        let snapshot = Snapshot {
            root: &root,
            configuration: "demo",
            config: &config,
            local: &local,
            system: system.as_ref(),
            binaries: &binaries,
        };
        let app = snapshot.inspect(
            "firefox".into(),
            Some(PackageOutputs {
                declared: OUTPUT.into(),
                linked: vec![OUTPUT.into()],
            }),
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
        fs::remove_dir_all(root).unwrap();
        app
    }

    const SOURCE: &str = "{ environment.systemPackages = with pkgs; [ git firefox ]; }";

    #[test]
    fn discovery_errors_are_not_empty_inventory() {
        // Run with an isolated XDG directory and no executable search path.
        // Never mutate the environment of the parallel test runner.
        if std::env::var_os("NXC_INVENTORY_CHILD").is_none() {
            let root = std::env::temp_dir().join(format!("nxc-inventory-{}", std::process::id()));
            fs::create_dir(&root).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "nixos::installed::tests::discovery_errors_are_not_empty_inventory",
                ])
                .env_clear()
                .env("XDG_CONFIG_HOME", &root)
                .env("PATH", &root)
                .env("NXC_INVENTORY_CHILD", "1")
                .status()
                .unwrap();
            fs::remove_dir_all(root).unwrap();
            assert!(status.success());
            return;
        }
        let state = discovery::state_path().unwrap();
        let root = state.parent().unwrap().parent().unwrap().to_owned();
        assert!(list().unwrap().error.unwrap().contains("未設定"));
        fs::create_dir(state.parent().unwrap()).unwrap();
        fs::write(&state, "broken").unwrap();
        assert!(list().unwrap().error.unwrap().contains("読み込めません"));
        let flake_file = root.join("flake.nix");
        fs::write(&flake_file, "{}").unwrap();
        discovery::save_discovery(&discovery::DiscoveryResult {
            flake_root: root.clone(),
            flake_file,
            metadata: None,
            selection_method: discovery::SelectionMethod::ExplicitCli,
            selected_configuration: discovery::NixosConfiguration {
                name: "demo".into(),
                hostname: None,
                system: None,
                platform: None,
            },
        })
        .unwrap();
        let unavailable = list().unwrap();
        assert_eq!(unavailable.discovery, state);
        assert_eq!(unavailable.root, Some(root.clone()));
        assert_eq!(unavailable.configuration.as_deref(), Some("demo"));
        assert!(unavailable.error.unwrap().contains("状態"));
    }

    #[test]
    fn inventory_distinguishes_exact_outputs_and_unmanaged_packages() {
        let app = fixture(SOURCE, &[OUTPUT], Some(OUTPUT));
        assert_eq!((app.configured, app.active), (Some(true), Some(true)));
        assert_eq!(app.binaries.len(), 1);
        assert!(app.removal.is_some());
        let pending = fixture(SOURCE, &[OUTPUT], Some(OTHER));
        assert_eq!(
            (pending.configured, pending.active),
            (Some(true), Some(false))
        );
        assert!(pending.binaries.is_empty());
        let unmanaged = fixture(SOURCE, &[OTHER], Some(OUTPUT));
        assert_eq!(
            (unmanaged.configured, unmanaged.active),
            (Some(false), Some(true))
        );
        assert!(unmanaged.removal.is_none());
    }

    #[test]
    fn duplicate_unsafe_and_unknown_states_cannot_be_removed() {
        for app in [
            fixture(SOURCE, &[OUTPUT, OUTPUT], Some(OUTPUT)),
            fixture(
                "{ environment.systemPackages = [ pkgs.firefox pkgs.firefox ]; }",
                &[OUTPUT],
                Some(OUTPUT),
            ),
            fixture(
                "{ environment.systemPackages = [ pkgs.firefox ]; home.packages = []; }",
                &[OUTPUT],
                Some(OUTPUT),
            ),
            fixture(SOURCE, &[OUTPUT], None),
        ] {
            assert!(app.blocked.is_some() && app.removal.is_none());
            assert_eq!(app.files.len(), 1);
        }
    }

    #[test]
    fn only_a_fresh_single_file_plan_reaches_the_executor() {
        let app = fixture(SOURCE, &[OUTPUT], Some(OUTPUT));
        let target = app.removal.clone().unwrap();
        let mut plan = Planner::create(
            Action::RemovePackage,
            ResolvedTarget {
                name: target.id.clone(),
            },
        );
        plan.details = Some(PlanDetails {
            strategy: "evaluated-provenance".into(),
            affected_files: vec![target.file.clone()],
            change_required: true,
            rebuild_required: true,
            reason: String::new(),
        });
        let current = || Inventory {
            discovery: "discovery.json".into(),
            root: Some(target.root.clone()),
            configuration: Some(target.configuration.clone()),
            error: None,
            apps: vec![app.clone()],
        };
        let mut changed = target.clone();
        changed.revision = revision("new content");
        assert!(checked_remove(&changed, current(), plan.clone(), |_| panic!()).is_err());
        changed = target.clone();
        changed.configuration = "other".into();
        assert!(checked_remove(&changed, current(), plan.clone(), |_| panic!()).is_err());
        let mut failed = current();
        failed.error = Some("offline");
        assert!(checked_remove(&target, failed, plan.clone(), |_| panic!()).is_err());
        assert_eq!(
            checked_remove(&target, current(), plan.clone(), |_| Err(
                "mock failure".into()
            )),
            Err("mock failure".into())
        );
        checked_remove(&target, current(), plan.clone(), |_| Ok(())).unwrap();
        plan.details
            .as_mut()
            .unwrap()
            .affected_files
            .push("another.nix".into());
        assert!(checked_remove(&target, current(), plan, |_| panic!()).is_err());
    }
}
