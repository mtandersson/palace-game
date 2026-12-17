# Palace contributor instructions

## Commits and release notes

Use Conventional Commits for every commit and squash title. Write a short,
imperative subject in English using `type(scope): summary`. The scope is optional.

Choose the type based on who experiences the change.

- Use `feat`, `fix` and `perf` for features, fixes and performance improvements
  that players notice in the distributed game. Write the summary for players.
- Use `build` for Cargo, packaging and local build changes. Use `docs`, `test`,
  `refactor`, `ci` or `chore` for other internal work. These types stay out of
  player release notes.
- Mark breaking changes with `!` before the colon and explain migration steps in
  a `BREAKING CHANGE:` footer.

Examples

- `fix(input): prevent a double click from playing two cards`
- `build(cargo): default to the palace binary for local runs`

Follow [Maintainer release notes](README.md#maintainer-release-notes) before releasing.
