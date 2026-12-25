# Agent instructions

Follow the development and review workflow in [CONTRIBUTING.md](../CONTRIBUTING.md).
Use the Conventional Commit format specified there for pull request titles and
all commit messages. In particular, use an associated issue number as the scope
when available; otherwise use the broad feature or subsystem.

Prefer opening a pull request for ready changes, and prefer squash merging when
asked to merge a pull request. Both are recommendations, not absolute
requirements; respect explicit user instructions and repository constraints.
If no pull request is opened, leave the work unmerged unless explicitly asked to
merge directly, and report that no pull request was created. A user may
explicitly authorize a direct push to `main`; only do this when repository
permissions and policies allow it, and prefer squashing the task's commits into
one commit before pushing.

Before changing anything the world viewer draws (`worldgen/viewer`), read
[its rendering guide](../worldgen/viewer/RENDERING.md): what makes that code fast, and what to
measure and report in the pull request.
