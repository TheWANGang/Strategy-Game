# Contributing

## Before writing code

1. Find the crate the work belongs to in [ARCHITECTURE.md](ARCHITECTURE.md) and read
   its `README.md`.
2. Check the decision category for that crate (listed in the
   [decision index](docs/adr/README.md)). If the work depends on an open
   question, settle it first with an ADR. Exploratory code on a branch is fine, but
   it isn't merged until the decision is accepted.

## Workflow

- Branch from `main`. Prefer opening a pull request for review before merging;
  creating one is recommended, not required. CI must pass before merging.
- When merging a pull request, prefer squash merging to keep the target branch
  history concise. This is strongly recommended, not required; follow an
  explicit request or repository/platform constraint to use another method.
- Keep pull requests to one crate where possible.
- **Internal change** (inside one crate, within its contract): one review.
- **Boundary change** (a crate's public interface, its contract `README.md`, the
  dependency table in `Cargo.toml`, a `protocol` message, or an ADR): update the
  contract in the same pull request and get a review from the owner of every
  affected crate.

## Pull request titles and commit messages

Use the Conventional Commits format for pull request titles and every commit:

```text
<type>(<scope>): <short description>
```

Use the associated issue number as the scope when there is one, using the
`ISSUE-#<number>` template (for example, `fix(ISSUE-#123): handle empty world
files`). Otherwise, use the broad feature or subsystem the change belongs to,
such as `worldgen`, `simulation`,
or `gameplay`. Keep the description concise and specific; omit the final
period.

Allowed types:

- `feat`: add a capability or feature.
- `fix`: correct a bug.
- `inno`: explore or introduce a gameplay or system innovation.
- `docs`: change documentation.
- `style`: make formatting-only changes.
- `refactor`: restructure code without changing behavior.
- `perf`: improve performance.
- `test`: add or change tests.
- `build`: change build configuration or dependencies.
- `ci`: change continuous integration.
- `chore`: perform other maintenance.
- `revert`: revert an earlier change.

Examples:

```text
fix(ISSUE-#123): handle empty world files
feat(simulation): add seasonal crop yields
inno(gameplay): prototype village trade routes
docs(worldgen): explain terrain inputs
```

## Agent pull requests and merges

Agents should follow the same workflow. Prefer opening a pull request when the
change is ready and GitHub access is available. If a pull request is not created,
leave the work unmerged unless explicitly asked to merge directly, and report
that no pull request was opened. A user may explicitly override this and
authorize a direct push to `main`; do so only when repository permissions and
policies allow it, and prefer squashing the task's commits into one commit first.
If asked to merge a pull request, use squash merge when available unless the
user or repository requires otherwise.

## Checks

CI runs the following; run them locally before pushing:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --exclude native --exclude signaling-server -- -D warnings
cargo clippy -p crypto --no-default-features -- -D warnings
cargo test --workspace
./scripts/check-architecture.sh
```

CI also tests the transport crates in a browser. If your change reaches them, run
`./scripts/test-transport-rtc-web.sh` or `./scripts/test-transport-ws-web.sh`. The first
says what they need.
It runs the tests of [`crypto`](crates/networking/crypto/README.md#testing),
[`identity`](crates/networking/identity/README.md#testing),
[`mesh`](crates/networking/mesh/README.md#testing),
[`network`](crates/networking/network/README.md#testing) and
[`signaling`](crates/networking/signaling/README.md#testing) as wasm too; the commands are
in their READMEs.

The game is a workspace of its own. CI runs its tests too, so if your change
reaches it, run them in `apps/game`:

```bash
cargo test --release --locked
```

The architecture check needs `jq`.

## Adding a crate

Add it to `[workspace.metadata.architecture]` in the root `Cargo.toml` with the
crates it may depend on, give it a `README.md` contract, and add it to
`ARCHITECTURE.md`. This is a boundary change.
