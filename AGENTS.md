# Palace contributor instructions

## Commits and release notes

Use Conventional Commits for every commit and squash title. Write a short,
imperative subject in English using `type(scope): summary`. The scope is optional.
Describe the observable change so the subject works as a standalone release note.

- Use `feat` for new features, `fix` for bug fixes and `perf` for performance improvements.
- Use `docs`, `test`, `refactor`, `build`, `ci` or `chore` for supporting changes.
- Mark breaking changes with `!` before the colon and explain migration steps in
  a `BREAKING CHANGE:` footer.

Example: `fix(desktop): start Palace without a --bin argument`

Before a release, run `./scripts/release-notes.sh <previous-release-tag> HEAD`.
For the first release, omit both arguments. Use the previous release tag on the
current branch and skip backup tags. The script lists every subject verbatim.
Review the draft, remove internal-only entries and add any migration steps from
commit bodies before publishing. See [Maintainer release notes](README.md#maintainer-release-notes).
