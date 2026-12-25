//! Builds the documentation site from `docs/site`: pages, tours (see
//! [`tour`]) whose models are made by the core itself, and assets. A tour
//! that no longer works with the core fails the build.
//!
//! The pages need no server: they also work opened from disk.

pub mod model;
pub mod tour;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cadget_agent::tools::{Session, call_tool, tool_defs};
use cadget_render::{Icon, TOOLS};
use pulldown_cmark::{Options, Parser, html};
use serde_json::{Value, json};
use tour::Tour;

/// The app's icon, for the browser's tab.
const APP_ICON: &str = include_str!("../../cadget-app/assets/cadget.svg");

/// Builds the site in `src` into `out` and returns how many pages it has.
/// Files in `out` that the site does not have are left alone.
///
/// Pages are the content of `<main>` as HTML. In them `<!-- tours -->`
/// becomes the list of tours, `<!-- tools -->` that of the tools (texts from
/// `tools.json`), `<!-- stage NAME -->` a tour playing by itself,
/// `<!-- agent example -->` what an agent does with a request
/// (`agent-example.json`) and `<!-- agent tools -->` all tools agents have.
pub fn build(src: &Path, out: &Path) -> Result<usize, String> {
    let mut tours = Vec::new();
    for path in files(&src.join("tours"), "md")? {
        let source = read(&path)?;
        let tour = tour::load(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        tours.push((name.into_owned(), tour));
    }
    let list = tour_list(&tours);
    let tools = tool_list(&src.join("tools.json"))?;
    let example = agent_example(&src.join("agent-example.json"))?;
    let agent_tools = agent_tools();
    let mut pages = 0;
    for path in files(src, "html")? {
        let mut body = read(&path)?
            .replace("<!-- tours -->", &list)
            .replace("<!-- tools -->", &tools)
            .replace("<!-- agent example -->", &example)
            .replace("<!-- agent tools -->", &agent_tools);
        let mut scripts = String::new();
        for (name, _) in &tours {
            let mark = format!("<!-- stage {name} -->");
            if body.contains(&mark) {
                body = body.replace(&mark, &stage("stage", name, ""));
                scripts = viewer_scripts("", name);
            }
        }
        let title = between(&body, "<h1>", "</h1>")
            .ok_or_else(|| format!("{}: no <h1>", path.display()))?;
        let name = path.file_name().unwrap_or_default();
        let title = if name == "index.html" {
            format!("Cadget: {title}")
        } else {
            format!("{title} · Cadget")
        };
        let body = format!("<main>\n{body}</main>\n");
        write(&out.join(name), page(&title, "", &body, &scripts))?;
        pages += 1;
    }
    for (name, t) in &tours {
        let page = tour_page(name, t);
        write(&out.join(format!("tours/{name}.html")), page)?;
        let data = serde_json::to_string(&model::model(t)).expect("model serializes");
        let script = format!("window.CADGET_TOUR = {data};\n");
        write(&out.join(format!("tours/{name}.js")), script)?;
        pages += 1;
    }
    let assets = src.join("assets");
    for entry in fs::read_dir(&assets).map_err(|e| format!("{}: {e}", assets.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap_or_default();
        write(&out.join("assets").join(name), &bytes)?;
    }
    write(&out.join("assets/cadget.svg"), APP_ICON)?;
    Ok(pages)
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(s.split_once(start)?.1.split_once(end)?.0)
}

fn tour_list(tours: &[(String, Tour)]) -> String {
    let items: String = tours
        .iter()
        .map(|(name, t)| {
            // The tools it uses, in the order of the toolbar.
            let uses = |name: &str| {
                let mut moves = t.steps.iter().flat_map(|s| &s.moves);
                moves.any(|m| m.tool.is_some_and(|t| t.name == name))
            };
            let icons: String = TOOLS
                .iter()
                .filter(|t| uses(t.name))
                .map(|t| svg(t.icon))
                .collect();
            format!(
                "<li><a href=\"tours/{name}.html\"><h3>{}</h3>{}<p class=\"uses\">{icons}<span>{} steps</span></p></a></li>\n",
                escape(&t.title),
                markdown(&t.intro),
                t.steps.len(),
            )
        })
        .collect();
    format!("<ul class=\"tours\">\n{items}</ul>")
}

/// Every tool with the text `path` has for it.
fn tool_list(path: &Path) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", path.display());
    let mut texts: BTreeMap<String, String> =
        serde_json::from_str(&read(path)?).map_err(|e| fail(e.to_string()))?;
    let mut items = String::new();
    for t in TOOLS {
        let text = (texts.remove(t.name)).ok_or_else(|| fail(format!("no text for {}", t.name)))?;
        items += &format!(
            "<li>{}<h3>{} <kbd>{}</kbd></h3><p>{}</p></li>\n",
            svg(t.icon),
            escape(t.name),
            t.key,
            escape(&text)
        );
    }
    match texts.keys().next() {
        Some(unknown) => Err(fail(format!("there is no tool {unknown}"))),
        None => Ok(format!("<ul class=\"tools\">\n{items}</ul>")),
    }
}

/// A request, the calls an agent makes for it and a picture of the result.
/// The calls are made here too, so they work.
fn agent_example(path: &Path) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", path.display());
    let example: Value = serde_json::from_str(&read(path)?).map_err(|e| fail(e.to_string()))?;
    let commands = &example["commands"];
    let mut session = Session::default();
    call_tool(
        &mut session,
        "run_commands",
        json!({ "commands": commands }),
    )
    .map_err(fail)?;
    let [body] = &session.doc.scene().bodies[..] else {
        return Err(fail("makes other than one body".into()));
    };
    let (lo, hi) = body.mesh.bounds();
    let size = hi - lo;
    let calls: String = (commands.as_array().into_iter().flatten())
        .map(|c| {
            let values: Vec<String> = (c.as_object().into_iter().flatten())
                .filter(|(k, _)| *k != "command")
                .map(|(k, v)| format!("{k} {v}"))
                .collect();
            let name = c["command"].as_str().unwrap_or_default();
            format!(
                "<li><code>{name}</code> <span>{}</span></li>\n",
                escape(&values.join(", ").replace('"', ""))
            )
        })
        .collect();
    Ok(format!(
        "<figure class=\"chat\">\n<p class=\"ask\">{}</p>\n<ol>\n{calls}</ol>\n<img src=\"assets/agent-example.png\" width=\"640\" height=\"360\" alt=\"The finished part in Cadget\">\n<figcaption>One closed body, {:.0} × {:.0} × {:.0} mm</figcaption>\n</figure>",
        escape(example["prompt"].as_str().unwrap_or_default()),
        size.x,
        size.y,
        size.z,
    ))
}

/// The tools agents have, each with its arguments, as the app describes them.
fn agent_tools() -> String {
    let items: String = tool_defs()
        .iter()
        .map(|t| {
            let schema = &t.input_schema;
            let required = |name: &String| {
                (schema["required"].as_array()).is_some_and(|r| r.iter().any(|v| v == name))
            };
            let arguments: String = (schema["properties"].as_object().into_iter().flatten())
                .map(|(name, p)| {
                    format!(
                        "<dt><code>{name}</code>{}</dt><dd>{}</dd>\n",
                        if required(name) { "" } else { " optional" },
                        escape(p["description"].as_str().unwrap_or_default())
                    )
                })
                .collect();
            format!(
                "<details><summary><code>{}</code></summary>\n<p>{}</p>\n<dl>{arguments}</dl></details>\n",
                t.name,
                escape(&t.description)
            )
        })
        .collect();
    format!("<div class=\"reference\">\n{items}</div>")
}

fn svg(icon: Icon) -> String {
    format!(
        "<svg class=\"icon\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"{}\"/></svg>",
        icon.path()
    )
}

/// The app's window as the viewer plays it: the model, the toolbar, the
/// measurement box. `controls` goes to the bottom left.
fn stage(class: &str, name: &str, controls: &str) -> String {
    let tools: String = TOOLS
        .iter()
        .map(|t| {
            format!(
                "{}<button type=\"button\" data-tool=\"{name}\" title=\"{name}  {key}\" aria-label=\"{name}\">{}<span>{key}</span></button>",
                if t.divide { "<i></i>" } else { "" },
                svg(t.icon),
                name = t.name,
                key = t.key,
            )
        })
        .collect();
    let cards: String = tour::CARDS
        .iter()
        .map(|(icon, buttons, on)| {
            let tool = TOOLS
                .iter()
                .find(|t| t.icon == *icon)
                .map_or("", |t| t.name);
            let buttons: String = buttons
                .iter()
                .map(|b| format!("<button type=\"button\" data-button=\"{b}\">{b}</button>"))
                .collect();
            format!(
                "<div class=\"card\" data-for=\"{tool}\" data-on=\"{on}\" hidden>{buttons}</div>\n"
            )
        })
        .collect();
    format!(
        r#"<div class="{class}">
<canvas role="img" aria-label="3D model"></canvas>
<div class="file">{} <b>Cadget</b> <span>{name}.cadget</span></div>
<div class="toolbar" role="toolbar" aria-label="Tools">{tools}</div>
{cards}<div class="snap" hidden><span></span></div>
<div class="cursor" hidden><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 2 L5 19 L9.5 15 L12.5 21.5 L15.5 20 L12.5 13.8 L18.5 13.8 Z"/></svg></div>
<button type="button" class="keycap" hidden></button>
<p class="hint" role="status" hidden></p>
<div class="bottom"><div class="controls">{controls}</div><button type="button" class="measure" aria-label="Measurement"><span>Value</span><output>—</output></button></div>
</div>
"#,
        svg(Icon::Body)
    )
}

fn viewer_scripts(root: &str, tour: &str) -> String {
    format!(
        "<script src=\"{root}tours/{tour}.js\"></script>\n<script src=\"{root}assets/three.min.js\"></script>\n<script src=\"{root}assets/viewer.js\"></script>\n"
    )
}

/// The files directly in `dir` with this extension, by name.
fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect();
    found.sort();
    Ok(found)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, content: impl AsRef<[u8]>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    fs::write(path, content).map_err(fail)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn markdown(source: &str) -> String {
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(source, Options::ENABLE_TABLES));
    out
}

/// A whole page; `root` leads from it to the site's top folder.
fn page(title: &str, root: &str, body: &str, scripts: &str) -> String {
    let title = escape(title);
    // Like the app's icon: the body with its top face in orange.
    let logo = svg(Icon::Body).replacen(
        "<path",
        "<path class=\"top-face\" d=\"M12 3 L20 7.5 L12 12 L4 7.5 Z\"/><path",
        1,
    );
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="icon" type="image/svg+xml" href="{root}assets/cadget.svg">
<link rel="stylesheet" href="{root}assets/style.css">
</head>
<body>
<header class="top"><a class="brand" href="{root}index.html">{logo}Cadget</a><nav><a href="{root}get-started.html">Get started</a><a href="{root}index.html#tours">Tours</a><a href="{root}tools.html">Tools</a><a href="{root}concepts.html">How it works</a><a href="{root}agents.html">AI agents</a><a href="https://github.com/Kaeptn-G/cadget">GitHub</a></nav></header>
{body}<footer class="foot"><p>Cadget runs on Linux and Windows, version 0.1.5 also on macOS*. It is open source: <a href="https://github.com/Kaeptn-G/cadget">code and downloads on GitHub</a>.</p><p>* Not tested on a Mac yet.</p></footer>
{scripts}</body>
</html>
"#
    )
}

fn tour_page(name: &str, t: &Tour) -> String {
    let count = t.steps.len();
    let steps: String = t
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let n = i + 1;
            let moves: String = s.moves.iter().enumerate().map(|(k, m)| move_item(k, m)).collect();
            format!(
                "<section class=\"step\" id=\"step-{n}\">\n<p class=\"count\">Step {n} of {count}</p>\n<h2>{}</h2>\n<ol class=\"moves\">\n{moves}</ol>\n{}</section>\n",
                escape(&s.title),
                markdown(&s.text)
            )
        })
        .collect();
    let controls = "<button type=\"button\" class=\"play\">Play again</button><button type=\"button\" class=\"try\" aria-pressed=\"false\">Try it yourself</button>";
    let body = format!(
        r#"<main>
<div class="tour">
<article>
<section class="intro">
<h1>{}</h1>
{}<p>Every step starts with the arrow in hand. In the app, press <kbd>Space</kbd> to get it.</p>
</section>
{steps}</article>
{}</div>
</main>
"#,
        escape(&t.title),
        markdown(&t.intro),
        stage("stage scrolled", name, controls)
    );
    let title = format!("{} · Cadget", t.title);
    page(&title, "../", &body, &viewer_scripts("../", name))
}

/// One line of a step's instructions: what to do, and the key for it.
fn move_item(index: usize, m: &tour::Done) -> String {
    let (icon, key) = match (m.tool, &m.what.key, &m.what.typed) {
        (Some(t), _, _) => (svg(t.icon), format!("<kbd>{}</kbd>", t.key)),
        (_, Some(key), _) => (
            glyph("M4 7 h16 v10 h-16 Z M8 13.8 h8 M7.5 10.5 h.1 M12 10.5 h.1 M16.5 10.5 h.1"),
            key.split('+')
                .map(|k| format!("<kbd>{}</kbd>", escape(k)))
                .collect(),
        ),
        (_, _, Some(_)) => (
            glyph("M3 8 h18 v8 h-18 Z M7 8 v3 M11 8 v3 M15 8 v3 M19 8 v0"),
            "<kbd>Enter</kbd>".into(),
        ),
        _ => (svg(Icon::Select), String::new()),
    };
    let text = match (&m.what.typed, &m.what.say) {
        (Some(v), None) => format!("Type <b>{}</b>", escape(v)),
        _ => escape(&model::say(m)),
    };
    format!(
        "<li><button type=\"button\" data-move=\"{index}\">{icon}<span>{text}</span>{key}</button></li>\n"
    )
}

/// An icon the app does not have.
fn glyph(path: &str) -> String {
    format!(
        "<svg class=\"icon\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"{path}\"/></svg>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds the real site: every tour must work with the core as it is.
    #[test]
    fn the_site_builds_and_its_links_lead_somewhere() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/site");
        let out = tempfile::tempdir().unwrap();
        assert!(build(&src, out.path()).unwrap() >= 2);
        for dir in [out.path().to_path_buf(), out.path().join("tours")] {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|e| e != "html") {
                    continue;
                }
                let html = fs::read_to_string(&path).unwrap();
                for attr in ["href=\"", "src=\""] {
                    for rest in html.split(attr).skip(1) {
                        let link = rest.split(['"', '#']).next().unwrap();
                        if link.is_empty() || link.starts_with("https://") {
                            continue;
                        }
                        assert!(dir.join(link).exists(), "{}: {link}", path.display());
                    }
                }
            }
        }
    }
}
