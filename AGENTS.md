# Cadget

A direct-modeling CAD app for 3D printing, in Rust. The repository is public: everything pushed is visible at once.

## Where things are

- [docs/PRD.md](docs/PRD.md): what Cadget does and why, its known limits. Read the part you are about to change.
- [GLOSSARY.md](GLOSSARY.md): the words. Use them in code, docs and the window.
- [docs/adr/](docs/adr/): the architecture decisions.
- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): building, tests, crates, texts of the window, the site, releases.

## Working on it

- Before a push, run `scripts/check.sh`.
- Before a commit, go through ["What changes together"](docs/DEVELOPMENT.md#what-changes-together): a change a user
  notices needs its docs, changelog and German in the same commit.
- Decisions go where ["Decisions"](docs/DEVELOPMENT.md#decisions) says.
- A release follows ["Making a release"](docs/DEVELOPMENT.md#making-a-release).
- Code, commits and docs are in English; the window, the site and the changelog are also in German.
