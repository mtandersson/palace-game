# Palace contributor instructions

## Commits and release notes

Use Conventional Commits for every commit and squash title. Write a short,
imperative subject in English using `type(scope): summary`. The scope is optional.

Choose the type based on who experiences the change.

- Use `feat`, `fix` and `perf` for features, fixes and performance improvements
  that change the game itself. Write the summary for players.
- Use `build` for Cargo, Flatpak, Nix and other packaging or installation changes.
  Use `ci` for workflows and release automation. A new distribution format
  stays out of game release notes even when players can download it.
- Use `build(web)`, `ci(web)` or `chore(web)` for browser-only changes.
  Reserve `feat`, `fix` and `perf` for changes affecting desktop players.
- Use `docs`, `test`, `refactor` or `chore` for other internal work.
- Mark breaking changes with `!` before the colon and explain migration steps in
  a `BREAKING CHANGE:` footer.

Examples

- `fix(input): prevent a double click from playing two cards`
- `build(linux): package Palace for Flatpak and Nix`
- `ci(release): attach packages to GitHub Releases`

Follow [Maintainer release notes](README.md#maintainer-release-notes) before releasing.

## GitHub Actions

Use full release tags in workflow files and commit the generated
`.github/workflows/actions.lock` with dependency changes. Install the
GitHub CLI extension with `gh extension install github/gh-actions-lock`.
Run `gh actions-lock` to update the lockfile, review the resolved commits,
then verify with `gh actions-lock --no-fix`. Never edit the lockfile by hand.
