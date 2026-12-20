# Change operations

Before #207 the CLI and install library each validated, resolved, prepared and
executed independently. Only the CLI set dry-run and displayed the plan. Only
the library forwarded a password and retained verification. Both now use
`NxcCore::prepare(Command, dry_run)` and `execute_with_outcome` (via
`execute` for the CLI). Validation and resolution precede discovery. Only
planner errors get the plan prefix. The older `plan` API keeps raw errors.
Preview prints the prepared plan and the executor returns unverified before
any mutation. Passwords are separate execution arguments.

Tauri checks byte limits and control characters before locking mutations.
Installation forwards the resolved name and verification through InstallOutcome.
A successful no-op need not be verified. Removal uses the same core planning
steps but requires a fresh inventory, plan, configuration, target and revision
match in installed::remove before execute_confirmed_removal. Never replace it
with generic execution. Verification failure here is an error. Recovery remains
in the executor. JSON parser output can be passed to prepare directly. There
is no production JSON listener.

## CLI ownership

Clap handles flags, help/version and parse errors (exit 2). cli::run reserves
read/discovery verbs and checks dry-run eligibility before change_command
interprets a single argument as installation. Keeping that ordering prevents
missing search arguments becoming installs. The pure conversion is tested
against JSON aliases. cli/output owns shared location, boolean, plan and
selection formatting used across branches. Command-specific queries and
printing stay together where partial errors affect the next line. main
reports application errors on stderr (exit 1). See tests/cli.rs.

## Configuration safety (#180)

- config::ConfigState::discover collects declarations and classifies write
  safety (including duplicate assignments). parse_relative_imports supplies
  graph edges. It cannot certify a specific editable imports list.
- module supplies code masks and balanced delimiters for declaration edits.
  dedicated::ensure_import additionally checks active literal paths, list
  scope and root ambiguity. Keep the different scanners separate. A path in
  a comment or conditional cannot justify skipping a necessary import.
- writer resolves symlinks and performs atomic writes. dedicated validates
  before mutation and owns FileBackup and rollback_changes. A backup must
  still point to its captured target. Ambiguity or retargeting stops writes.
- A staged blob may differ from both the backup and current worktree. The
  isolated dedicated/index module owns Git path handling and index entries.
  Rollback still attempts index, backups and new files in reverse order per
  group, collecting failures. See inline tests in config, module, writer and
  dedicated, especially rollback_unstages_new_module_and_continues_after_an_index_error.
  Concurrent external edits and live rebuild recovery require separate host checks.

## Catalog (#179)

Recommendation latency (#216) makes extra lookups costly. Primary/all ranking
(#223) must not cache the live
configuration filter (#162). catalog.rs retains source validation, invalidation,
ranking and query cache keys together. catalog/page.rs owns the bounded
availability batches and offset contract. An empty filtered batch consumes
offsets, unknown availability stays visible and icons load only for selected
rows. Tests cover resume after the batch budget. No change to hot-loop work
or cache lifetime is intended. Live Nix evaluation latency remains variable.
