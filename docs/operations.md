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
