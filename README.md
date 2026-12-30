# Cadget

**cad·get** /ˈkædʒɪt/: your easy-to-use CAD gadget for things you want to print.

Draw a flat shape, type its size, pull it into a solid. Sizes are exact to 0.01 mm, parts stay
separate until you join them, and what comes out is a 3MF or STL file that prints. If you like, an
AI agent does the modeling while you watch.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/app-dark.png">
<img src="docs/images/app-light.png" alt="The Cadget window with a shelf bracket: tools at the top, the list of bodies at the bottom left">
</picture>

**[Documentation](https://kaeptn-g.github.io/cadget/)** ·
[Get started](https://kaeptn-g.github.io/cadget/get-started.html) ·
[Tours to try in the browser](https://kaeptn-g.github.io/cadget/#tours) ·
[Tools and keys](https://kaeptn-g.github.io/cadget/tools.html)

## Status

Cadget is young. It is good for boxes, brackets, holders and other parts made of flat faces,
round holes, cones, chamfers and rounded edges, and for changing STL and 3MF files. There is no text yet.

## Install

- **Windows:** [the installer](https://github.com/Kaeptn-G/cadget/releases/latest/download/cadget-app-x86_64-pc-windows-msvc.msi).
  It is not signed yet, so Windows may warn you: choose “More info”, then “Run anyway”.
- **Ubuntu 22.04, Debian 12 or newer:** the package for
  [Intel and AMD](https://github.com/Kaeptn-G/cadget/releases/latest/download/cadget-amd64.deb) or for
  [ARM](https://github.com/Kaeptn-G/cadget/releases/latest/download/cadget-arm64.deb), then
  `sudo apt install ./cadget-amd64.deb`.
- **Other Linux systems:**

  ```sh
  curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Kaeptn-G/cadget/releases/latest/download/cadget-app-installer.sh | sh
  ```

**macOS:** nobody has tested Cadget on a Mac yet, so new versions are not built for it for now. The
last one with a Mac version is 0.1.5. If you try it, please
[tell us](https://github.com/Kaeptn-G/cadget/issues) how it goes:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Kaeptn-G/cadget/releases/download/v0.1.5/cadget-app-installer.sh | sh
```

All files are on the [releases page](https://github.com/Kaeptn-G/cadget/releases).

## Let an agent build it

Cadget speaks MCP, so agents such as Claude Code get the same tools as you. Start Cadget, choose
*Agent → Copy Claude Code command* and run it in a terminal. Then ask for a part and watch it grow
in the window; `Ctrl+Z` takes a step of the agent back like one of your own. The connection stays on
your computer. [More about agents](https://kaeptn-g.github.io/cadget/agents.html)

## Build it yourself

```sh
cargo run --release -p cadget-app
```

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) has the rest: what to install, tests, how the
code is laid out and how releases are made.

## License

[Apache-2.0](LICENSE). Whoever passes Cadget on, changed or not, keeps the [NOTICE](NOTICE). The
libraries in it have licenses of their own, listed under *Help → Licenses*.
