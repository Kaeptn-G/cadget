# Development

What Cadget does is in [PRD.md](PRD.md), its words in [GLOSSARY.md](../GLOSSARY.md), the
decisions behind it in [adr/](adr/). What it should become is in the
[issues](https://github.com/Kaeptn-G/cadget/issues); the PRD only lists the larger plans under "Planned".

## Build and run

The Rust toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first build. On Debian
and Ubuntu the build needs `pkg-config libwayland-dev libxkbcommon-dev`.

```sh
cargo run --release -p cadget-app -- part.cadget
cargo test --workspace
scripts/check.sh                             # fmt, clippy and all tests, as CI does
cargo run -p cadget-render --example render_project -- part.cadget out.png
```

On Windows `cadget` is a GUI program: the app opens no console window. Started from a terminal,
it writes `--help` and errors there; a startup error shows in a dialog too.

## What changes together

| Change | Also in the same commit |
| --- | --- |
| Something a user notices | a line in `CHANGELOG.md` and `docs/CHANGELOG.de.md` ([Making a release](#making-a-release)) |
| Behaviour of the app | `docs/PRD.md`, also its known limits; what was planned leaves "Planned" |
| A tool, a key or how a tool is used | `docs/site/tools.html` and the tours, and the same in `docs/site/de` ([Two languages](#two-languages)) |
| A text of the window or an error message | its German ([Texts of the window](#texts-of-the-window)) |
| An action with a key or a menu entry | `hotkeys.rs` and the words for the search ([Crates](#crates)) |
| A dependency | `packaging/licenses.sh` ([Licenses](#licenses-of-the-libraries)) |
| How Cadget is built, tested or released | this file |

Tests notice a missing German text, page or license, but not a missing line in the changelog, the PRD or `tools.html`.

## Decisions

- **Architecture:** an ADR in [adr/](adr/), if it is hard to reverse, surprising without its reason, and there were real
  alternatives. An ADR that no longer holds is superseded by a new one.
- **Behaviour of the app:** the PRD, with a short why.
- **The meaning of a word:** the glossary.

## Documentation site

The documentation site is built from `docs/site` and also works opened from disk:

```sh
cargo run -p cadget-docs                     # writes target/site/index.html
```

Tours (`docs/site/tours/*.md`) are Markdown with one `##` section per step; a `cadget` code block
in a step lists what the reader does (press the key of a tool, click a button of its card, press
another key, click, type a value; each step starts with Select in hand) and the
commands that come of it (`crates/cadget-docs/src/tour.rs`). They run through `cadget-core` when
the site is built, so a tour that no longer works, or whose tool or typed value does not match its
command, fails the tests.

### Two languages

Every page is there in English and in German. The English files are in `docs/site`, the German ones in
`docs/site/de` under the same names; `index.html` becomes `de/index.html`, `tours/bracket.html` becomes
`de/tours/bracket.html`. Ids stay the same, so `#thread` works in both. Change both languages together: the
build and the tests fail if a page, a tour, a step, the text of a tool or a version is missing in one, and if a
page or tour does not have the same tags, links and keys in both.

- **Names from the app:** write `{{Push/Pull}}` with the English name in German pages, tours and `tools.json`.
  It becomes what the German app says, from all files in `crates/cadget-app/src/lang/de`; an unknown name fails
  the build.
- **Tours:** a German tour has only texts. The `cadget` blocks stay in the English one, and a step whose moves
  have a `say` gets a block that translates each of them:

  ````
  ```say
  { "Click the circle": "Klicke auf den Kreis" }
  ```
  ````

- **Page templates and viewer:** texts in `crates/cadget-docs/src` and `docs/site/assets/viewer.js` are written
  in both languages where they are used (`lang.pick("Tours", "Touren")`, `inLanguage(…)`).
- The descriptions of the agent tools come from the schemas and stay English.

German here: short, plain sentences, "du", for people who print and do not know CAD.

`.github/workflows/pages.yml` publishes the site after a push to `main` that changes it;
GitHub Pages must be set to "GitHub Actions" in its settings.

## CI and releases

CI (`.github/workflows/ci.yml`) runs fmt, clippy with `-D warnings` and the tests on Linux and
Windows for each push to `main`, pull request and release tag. Before a push, run
`scripts/check.sh`, which does the same on your machine. Releases are built by [cargo-dist](https://github.com/axodotdev/cargo-dist)
(`dist-workspace.toml`, `.github/workflows/release.yml`): push a tag like `v0.1.0` and it
builds every package and publishes the release. `dist plan` shows what a release would hold;
after changing `dist-workspace.toml`, run `dist generate`. macOS is not built or tested for now: to
bring it back, add its targets there and `macos-latest` in `ci.yml`. The MSI is defined in
`crates/cadget-app/wix/main.wxs`; the Debian packages are made from the Linux archives by
`packaging/linux/build-deb.sh`. dist leaves them out of the table of downloads in the text of the release, so
`.github/workflows/release-debs.yml` adds them once it is published (`packaging/linux/list-debs.sh`).

The MSI can only be built and tried on Windows. It is one package for a single user and for all users; the comments
in `main.wxs` say how it decides. After a change there, try: a new installation of each kind, an update of each kind
from within the app and by opening the MSI, an update from 0.1.7, and uninstalling. Each time there must be one
Cadget under the installed programs and one entry in `PATH`. `msiexec /i cadget.msi /l*v log.txt` writes a log.
`.github/workflows/msi.yml` does that on Windows for each push that changes `main.wxs`
(`packaging/windows/test-msi.ps1`), but it cannot see the pages and Windows asking for an administrator; the two
MSIs it made are among the files of its run, to try them by hand. Without dialogs (`/qn`) it installs for the user; `ALLUSERS=1` installs for all, from a terminal of an administrator.

### Making a release

What is new for users is in [CHANGELOG.md](../CHANGELOG.md), in short words for people who print, not
for programmers. It is the page "What's new" of the site and the text of the release on GitHub.
[CHANGELOG.de.md](CHANGELOG.de.md) says the same in German, for the German page; the release on GitHub is in
English only. The German file must not lie beside the English one: dist may then take it for the release.

1. With every change a user notices, add a line to both files, under `## Unreleased` and
   `## Unveröffentlicht` (add the heading at the top if it is not there). The site does not show it yet. The
   tests fail if the two do not have the same versions, headings and number of entries.
2. For the release, rename both headings to `## 0.2.0 - 2030-12-31` and raise the version in
   `Cargo.toml`; `cargo update --workspace` takes it over into `Cargo.lock`.
3. Push to `main`, wait for CI, then push the tag `v0.2.0`.

The app finds new versions through the release on GitHub (`crates/cadget-app/src/updates.rs`): the tag
`vX.Y.Z` and the names of the `.msi` and `.deb` files must stay as they are, or older versions no longer
update. `cargo test -p cadget-app github_answers -- --ignored` tries it with the real release.

If the entry for the version is missing, the tests fail, and the release stops before anything is
published (`.github/release-notes.yml`).

## Crates

`cadget-core` (geometry, commands, undo — no UI/GPU/network), `cadget-io`
(STL, 3MF, `.cadget`), `cadget-render` (wgpu, also headless), `cadget-agent` (tool layer + MCP),
`cadget-app` (egui app, `cadget` binary), `cadget-docs` (builds the documentation site).

What the tools of the app do is in `crates/cadget-app/src/tools.rs`, which knows no window: a cursor,
clicks and typed values go in, a preview and a Command come out. `src/app/flows.rs` tests the whole
app with mouse and keys, also without a window.

Every action with a key or a menu entry is a line in the table in `src/hotkeys.rs` (id, name, default
keys or none); `CadgetApp::act` in `src/app/keys.rs` says what it does, and `self.item(ui, Action::…)`
in `src/app/chrome.rs` puts it into a menu. The search for a command (`src/app/palette.rs`) finds it by its
name and by the other words you give it in `words_of`. In hints, write `{id}` for its key and put what makes no
sense without one in brackets: `"[ · {scale} again: scale one face]"`.

### Texts of the window

The window speaks English and German (`src/lang.rs`). Write a text in English where it is used, inside
`tr!`, and its German into a file in `src/lang/de/`; a new part of the app gets a file of its own, listed in
`GERMAN`:

```rust
tr!("Undo")                          // &'static str
tr!("{n} copied", n = ids.len())     // String; every value is named
```

Do not put sentences together from pieces: other languages order them differently. For one and many write two
texts. `{id}` and `[…]` of hints work inside `tr!` as well; `Hotkeys::fill` comes after it. Names in a table, such as
those of the actions, go through `translate`. The tests fail if a text in `tr!` has no German, if a
translation lacks a value or key, and if nothing uses it any more. In tests the window is English unless
they call `lang::set`.

Errors of `cadget-core`, `cadget-io` and `cadget-agent` are English texts, as agents get them, and those crates
know nothing of languages. Where the window shows one, pass it through `lang::message`, which looks for it in
`src/lang/de/messages.json`:

```json
"cannot cut '{name}': {error}": "„{name}“ lässt sich nicht schneiden: {error}"
```

`{n}` and `{id}` take whole numbers, `{error}` and `{what}` messages that are translated themselves, any other
name takes any text. What has no pattern is shown in English. A test goes through the texts in the sources of these
crates and of the app: a new one with a space in it needs `tr!`, a pattern, or a line in `NOT_SHOWN`
(`src/lang/messages.rs`). It does not notice a text shown without `lang::message`, a single word without `tr!`,
or a new message of the system or a library.

German is longer. `src/app/german.rs` shows the cards in German and fails if texts leave the window or lie on
each other.

What agents, terminals, logs and files see stays English. `CADGET_LANGUAGE=de` picks the language for one run.

## Agents over MCP

**Live, in the running app:** the app serves MCP over HTTP on `http://127.0.0.1:7280/mcp`
(loopback only, bearer token from `~/.config/cadget/mcp-token`, created on first start).
*Agent → Copy Claude Code command* copies the setup command, which looks like:

```sh
claude mcp add --transport http cadget http://127.0.0.1:7280/mcp --header "Authorization: Bearer <token>"
```

You watch the agent work in the window; each agent call is one undo step.
`--mcp-port N` changes the port. *Agent → Let agents connect* turns the server on and off, `--no-mcp` keeps it
off for one run.

**Headless:** `cadget mcp --file part.cadget` serves MCP on stdio:

```sh
cargo build --release -p cadget-app
claude mcp add cadget -- "$PWD/target/release/cadget" mcp --file "$PWD/part.cadget"
```

Tools: one per command (`draw_rectangle`, `draw_circle`, `push_pull`, `boolean`, `delete`)
generated from the command schemas, plus `get_scene`, `run_commands` (one undo step; `"$N"` refers to ids created by
command N), `render_view` (PNG), `undo`, `redo`, `save`, `import_stl`, `import_3mf`, `export_stl`, `export_3mf`, `list_templates`.

## Licenses of the libraries

The licenses of the libraries are in `crates/cadget-app/assets/licenses.txt` (*Help → Licenses*,
`cadget --licenses`). After a change of dependencies run `packaging/licenses.sh`; a test fails while
the list is out of date.

## Pictures of the app

`docs/images/app-*.png` are made by the app itself:

```sh
CADGET_THEME=light CADGET_SCREENSHOT=docs/images/app-light.png cargo run --release -p cadget-app -- part.cadget
```

The moving pictures of the search for a command, `docs/site/assets/find-*.webp`, are put together from such pictures.
Make them again when the search or the toolbar looks different (needs Python with Pillow):

```sh
cargo build --release -p cadget-app
scripts/find-pictures.py part.cadget
```
