# Fork workflow

## Remotes

The clone keeps the original project as `upstream`:

```sh
git remote -v
# upstream  https://github.com/shoman4eg/dowelcraft.git (fetch)
# upstream  https://github.com/shoman4eg/dowelcraft.git (push)
```

There is no `origin` yet. After creating the CabinetCraft repository:

```sh
git remote add origin git@github.com:<your-user>/CabinetCraft.git
git push -u origin main
```

Do not push to `upstream`; it is read-only for this project.

## Syncing with dowelcraft

```sh
git fetch upstream
git switch main
git merge upstream/main
```

Prefer merge commits on `main` for upstream syncs; use feature branches and rebase for local work:

```sh
git switch -c feat/sliding-doors
# work
git rebase main
```

Run the full checks after every sync:

```sh
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Resolve conflicts in favor of CabinetCraft modules, but keep upstream fixes to the core and shared infrastructure.

## Branching

- `main` — integration branch; should always build.
- `feat/<topic>` — product features (sliding doors, hardware, assemblies, rendering).
- `fix/<topic>` — bug fixes.
- `docs/<topic>` — documentation only.
- `chore/<topic>` — tooling, CI, packaging.

Keep changes focused. Do not mix a rename, a feature and a refactor in the same branch.

## Commits

Use conventional commits:

```
feat(sliding): add two-track sliding door layout
fix(cut): respect sheet grain for rotated parts
docs(mcp): document sliding_door_add
```

Never add AI attribution or `Co-Authored-By` lines.

## Releases

- Tag `vX.Y.Z` when a milestone is usable.
- Keep the upstream version in the release notes and credit dowelcraft.
- Do not publish binaries that include GPL Blender binaries unless the distribution is GPL-compatible and reviewed.
- See `docs/UPDATES.md` for publishing a release and how the in-app updater works.

## License and attribution

CabinetCraft is MIT, inherited from dowelcraft. Keep `LICENSE`, `NOTICE.md` and the upstream attribution in `README.upstream.md`.

`NOTICE.md` includes code borrowed from QuadFurn and other projects; those notices must stay in any redistribution.

Third-party catalogue textures are not covered by the MIT license. Obtain permission before redistributing them.
