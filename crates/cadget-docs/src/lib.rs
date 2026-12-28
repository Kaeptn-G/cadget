//! Builds the documentation site from `docs/site`: pages, tours (see
//! [`tour`]) whose models are made by the core itself, and assets. A tour
//! that no longer works with the core fails the build.
//!
//! Every page is there in English and, below `de/`, in German.
//!
//! The pages need no server: they also work opened from disk.

pub mod lang;
pub mod model;
pub mod tour;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cadget_agent::tools::{Session, call_tool, tool_defs};
use cadget_render::{Icon, TOOLS};
use lang::Lang;
use pulldown_cmark::{Options, Parser, html};
use serde_json::{Value, json};
use tour::Tour;

/// The version of Cadget the site describes.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where the site is published. Only for search engines, which want to know
/// the same page in the other language by its whole address.
const ADDRESS: &str = "https://kaeptn-g.github.io/cadget/";

/// The tour to begin with: first in the list, whatever its name.
const FIRST_TOUR: &str = "long-nut";

/// The app's icon, for the browser's tab.
const APP_ICON: &str = include_str!("../../cadget-app/assets/cadget.svg");

/// Builds the site in `src` into `out` and returns how many pages it has.
/// Files in `out` that the site does not have are left alone.
///
/// Pages are the content of `<main>` as HTML. In them `<!-- tours -->`
/// becomes the list of tours, `<!-- tools -->` that of the tools (texts from
/// `tools.json`), `<!-- stage NAME -->` a tour playing by itself,
/// `<!-- agent example -->` what an agent does with a request
/// (`agent-example.json`), `<!-- agent tools -->` all tools agents have,
/// `<!-- find picture -->` a moving picture of the search for a command and
/// `<!-- releases -->` what is new in each version, from `CHANGELOG.md` in the
/// top folder of the repository. Without an entry there for the version being
/// built the site does not build.
///
/// The German site has the same files in `src/de` and `docs/CHANGELOG.de.md`. If
/// one of them, or a part of it, is missing, the site does not build. In its
/// pages, tours and tools `{{Push/Pull}}` becomes what the app calls that in
/// German.
pub fn build(src: &Path, out: &Path) -> Result<usize, String> {
    let german = src.join("de");
    let repository = src.join("../..");
    let app = repository.join("crates/cadget-app/src/lang/de");
    let mut tours = Vec::new();
    for path in files(&src.join("tours"), "md")? {
        let tour = tour::load(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        tours.push((name.into_owned(), tour));
    }
    tours.sort_by_key(|(name, _)| name != FIRST_TOUR);
    same_files(src, &german, "html")?;
    same_files(&src.join("tours"), &german.join("tours"), "md")?;
    let changelog = [
        repository.join("CHANGELOG.md"),
        repository.join("docs/CHANGELOG.de.md"),
    ];
    let logs = [read(&changelog[0])?, read(&changelog[1])?];
    let in_log = |i: usize| {
        let path = changelog[i].display();
        move |e: String| format!("{path}: {e}")
    };
    same_releases(&logs[0], &logs[1]).map_err(in_log(1))?;

    let english = Lang::english();
    let releases = release_list(&logs[0], VERSION, &english).map_err(in_log(0))?;
    let mut pages = build_language(src, src, out, &tours, &releases, &english)?;

    let lang = Lang::german(&app)?;
    for (name, tour) in &mut tours {
        let path = german.join(format!("tours/{name}.md"));
        let fail = |e: String| format!("{}: {e}", path.display());
        let source = lang.fill(&read(&path)?).map_err(fail)?;
        tour::translate(tour, &source, &lang).map_err(fail)?;
    }
    let releases = release_list(&logs[1], VERSION, &lang).map_err(in_log(1))?;
    pages += build_language(src, &german, &out.join("de"), &tours, &releases, &lang)?;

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

/// Builds the pages of one language: those in `texts` into `out`. `src` has
/// what the languages share.
fn build_language(
    src: &Path,
    texts: &Path,
    out: &Path,
    tours: &[(String, Tour)],
    releases: &str,
    lang: &Lang,
) -> Result<usize, String> {
    let list = tour_list(tours, lang);
    let tools = tool_list(&texts.join("tools.json"), lang)?;
    let example = agent_example(
        &src.join("agent-example.json"),
        &texts.join("agent-example.json"),
        lang,
    )?;
    let agent_tools = agent_tools(lang);
    let mut pages = 0;
    for path in files(texts, "html")? {
        let mut body = (lang.fill(&read(&path)?))
            .map_err(|e| format!("{}: {e}", path.display()))?
            .replace("<!-- tours -->", &list)
            .replace("<!-- tools -->", &tools)
            .replace("<!-- agent example -->", &example)
            .replace("<!-- agent tools -->", &agent_tools)
            .replace("<!-- find picture -->", &find_picture(lang))
            .replace("<!-- releases -->", releases);
        let mut scripts = String::new();
        for (name, _) in tours {
            let mark = format!("<!-- stage {name} -->");
            if body.contains(&mark) {
                body = body.replace(&mark, &stage("stage", name, "", lang)?);
                scripts = viewer_scripts(name, "", lang);
            }
        }
        let title = between(&body, "<h1>", "</h1>")
            .ok_or_else(|| format!("{}: no <h1>", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let title = if name == "index.html" {
            format!("Cadget: {title}")
        } else {
            format!("{title} · Cadget")
        };
        let body = format!("<main>\n{body}</main>\n");
        write(
            &out.join(&*name),
            page(&title, &name, &body, &scripts, lang),
        )?;
        pages += 1;
    }
    for (name, t) in tours {
        let page = tour_page(name, t, lang)?;
        write(&out.join(format!("tours/{name}.html")), page)?;
        let data = serde_json::to_string(&model::model(t)).expect("model serializes");
        let script = format!("window.CADGET_TOUR = {data};\n");
        write(&out.join(format!("tours/{name}.js")), script)?;
        pages += 1;
    }
    Ok(pages)
}

/// Both languages must have the same files with this extension.
fn same_files(english: &Path, german: &Path, extension: &str) -> Result<(), String> {
    for (here, there) in [(english, german), (german, english)] {
        for path in files(here, extension)? {
            let other = there.join(path.file_name().unwrap_or_default());
            if !other.exists() {
                let (path, other) = (path.display(), other.display());
                return Err(format!("{other} is missing: {path} needs it"));
            }
        }
    }
    Ok(())
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(s.split_once(start)?.1.split_once(end)?.0)
}

/// Both changelogs must have the same versions, and each version the same
/// headings and as many entries, also what is not released yet.
fn same_releases(english: &str, german: &str) -> Result<(), String> {
    // For each version its heading and the first letters of what is under it.
    let outline = |log: &str, lang: Lang| -> Vec<(String, String)> {
        let mut versions = Vec::new();
        for line in log.lines() {
            if let Some(heading) = line.strip_prefix("## ") {
                let heading = match heading.trim() {
                    h if h == unreleased(&lang) => "Unreleased",
                    h => h,
                };
                versions.push((heading.to_string(), String::new()));
            } else if let Some((_, parts)) = versions.last_mut() {
                match line.split_once(' ') {
                    Some(("###", _)) => parts.push('#'),
                    Some(("-", _)) => parts.push('-'),
                    _ => {}
                }
            }
        }
        versions
    };
    let english = outline(english, Lang::english());
    let german = outline(german, Lang::with(Default::default()));
    for (i, (heading, parts)) in english.iter().enumerate() {
        match german.get(i) {
            Some((h, _)) if h != heading => {
                return Err(format!("has \"{h}\" where CHANGELOG.md has \"{heading}\""));
            }
            None => return Err(format!("\"{heading}\" is missing")),
            Some((_, p)) if p != parts => {
                return Err(format!(
                    "\"{heading}\" does not have the same headings and entries as in CHANGELOG.md"
                ));
            }
            _ => {}
        }
    }
    match german.get(english.len()) {
        Some((heading, _)) => Err(format!("CHANGELOG.md has no \"{heading}\"")),
        None => Ok(()),
    }
}

/// The heading in a changelog of what is in no version yet.
fn unreleased(lang: &Lang) -> &'static str {
    lang.pick("Unreleased", "Unveröffentlicht")
}

/// The versions in `changelog`, the newest first. A version starts with
/// `## 1.2.3 - 2030-12-31`; what is not released yet is left out. The
/// newest must be `current`.
fn release_list(changelog: &str, current: &str, lang: &Lang) -> Result<String, String> {
    let mut out = String::new();
    let mut newest = None;
    let changelog = format!("\n{changelog}");
    for section in changelog.split("\n## ").skip(1) {
        let (heading, text) = section.split_once('\n').unwrap_or((section, ""));
        let heading = heading.trim();
        if heading == unreleased(lang) {
            match newest {
                None => continue,
                Some(_) => return Err(format!("{heading} must come first")),
            }
        }
        let is_date = |d: &str| {
            let parts: Vec<&str> = d.split('-').collect();
            parts.iter().map(|p| p.len()).eq([4, 2, 2])
                && parts.concat().bytes().all(|b| b.is_ascii_digit())
        };
        let (version, date) = (heading.split_once(" - "))
            .filter(|(_, date)| is_date(date))
            .ok_or_else(|| format!("\"## {heading}\" is not like \"## 1.2.3 - 2030-12-31\""))?;
        if text.trim().is_empty() {
            return Err(format!("nothing is said about {version}"));
        }
        newest.get_or_insert(version);
        let version = escape(version);
        let day = match date.split('-').collect::<Vec<_>>()[..] {
            [y, m, d] if lang.is_german() => format!("{d}.{m}.{y}"),
            _ => date.to_string(),
        };
        out += &format!(
            "<section id=\"v{version}\">\n<h2>{version}</h2>\n<p class=\"note\"><time datetime=\"{date}\">{day}</time> · <a href=\"https://github.com/Kaeptn-G/cadget/releases/tag/v{version}\">Downloads</a></p>\n{}</section>\n",
            markdown(text)
        );
    }
    if newest != Some(current) {
        return Err(format!(
            "the newest version is {}, but this is {current}: say what is new in it under \"## {current} - DATE\"",
            newest.unwrap_or("missing")
        ));
    }
    Ok(out)
}

fn tour_list(tours: &[(String, Tour)], lang: &Lang) -> String {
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
                "<li><a href=\"tours/{name}.html\"><h3>{}</h3>{}<p class=\"uses\">{icons}<span>{} {}</span></p></a></li>\n",
                escape(&t.title),
                markdown(&t.intro),
                t.steps.len(),
                lang.pick("steps", "Schritte"),
            )
        })
        .collect();
    format!("<ul class=\"tours\">\n{items}</ul>")
}

/// Every tool with the text `path` has for it.
fn tool_list(path: &Path, lang: &Lang) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", path.display());
    let mut texts: BTreeMap<String, String> =
        serde_json::from_str(&read(path)?).map_err(|e| fail(e.to_string()))?;
    let mut items = String::new();
    for t in TOOLS {
        let text = (texts.remove(t.name)).ok_or_else(|| fail(format!("no text for {}", t.name)))?;
        items += &format!(
            "<li>{}<h3>{} <kbd>{}</kbd></h3><p>{}</p></li>\n",
            svg(t.icon),
            escape(&lang.name(t.name).map_err(fail)?),
            t.key,
            escape(&lang.fill(&text).map_err(fail)?)
        );
    }
    match texts.keys().next() {
        Some(unknown) => Err(fail(format!("there is no tool {unknown}"))),
        None => Ok(format!("<ul class=\"tools\">\n{items}</ul>")),
    }
}

/// A request, the calls an agent makes for it and a picture of the result.
/// The calls are made here too, so they work. They are in the file `path`,
/// the request is in `texts`.
fn agent_example(path: &Path, texts: &Path, lang: &Lang) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", path.display());
    let json = |path: &Path| -> Result<Value, String> {
        serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
    };
    let example = json(path)?;
    let texts_of = json(texts)?;
    let prompt =
        (texts_of["prompt"].as_str()).ok_or_else(|| format!("{}: no prompt", texts.display()))?;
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
        "<figure class=\"chat\">\n<p class=\"ask\">{}</p>\n<ol>\n{calls}</ol>\n<img src=\"{}assets/agent-example.png\" width=\"640\" height=\"360\" alt=\"{}\">\n<figcaption>{}, {:.0} × {:.0} × {:.0} mm</figcaption>\n</figure>",
        escape(prompt),
        lang.pick("", "../"),
        lang.pick("The finished part in Cadget", "Das fertige Teil in Cadget"),
        lang.pick("One closed body", "Ein geschlossener Körper"),
        size.x,
        size.y,
        size.z,
    ))
}

/// The search for a command at work, in the language and theme of the reader.
/// It stands still for those who want nothing to move. The files are made by
/// `scripts/find-pictures.py`.
fn find_picture(lang: &Lang) -> String {
    let file = |rest: &str| {
        let (root, code) = lang.pick(("", "en"), ("../", "de"));
        format!("{root}assets/find-{code}-{rest}.webp")
    };
    let source = |media: &str, rest: &str| {
        let file = file(rest);
        format!("<source media=\"{media}\" srcset=\"{file}\">\n")
    };
    let (dark, still) = (
        "(prefers-color-scheme: dark)",
        "(prefers-reduced-motion: reduce)",
    );
    format!(
        "<figure class=\"find\">\n<picture>\n{}{}{}<img src=\"{}\" width=\"780\" height=\"480\" alt=\"{}\">\n</picture>\n<figcaption>{}</figcaption>\n</figure>",
        source(&format!("{still} and {dark}"), "dark-still"),
        source(still, "light-still"),
        source(dark, "dark"),
        file("light"),
        lang.pick(
            "The search for a command in Cadget: “round off” is typed and finds Rounding",
            "Die Befehlssuche in Cadget: „verrunden“ wird eingetippt und findet Rundung"
        ),
        lang.pick(
            "<kbd>Ctrl</kbd>+<kbd>F</kbd>, type <b>round off</b>, <kbd>Enter</kbd>: the tool is in your hand, set to rounding.",
            "<kbd>Ctrl</kbd>+<kbd>F</kbd>, <b>verrunden</b> tippen, <kbd>Enter</kbd>: Du hast das Werkzeug in der Hand, auf Rundung gestellt."
        ),
    )
}

/// The tools agents have, each with its arguments, as the app describes them:
/// in English, whatever the language of the page.
fn agent_tools(lang: &Lang) -> String {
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
    let foreign = lang.pick("", " lang=\"en\"");
    format!("<div class=\"reference\"{foreign}>\n{items}</div>")
}

fn svg(icon: Icon) -> String {
    format!(
        "<svg class=\"icon\" viewBox=\"0 0 24 24\" aria-hidden=\"true\"><path d=\"{}\"/></svg>",
        icon.path()
    )
}

/// The app's window as the viewer plays it: the model, the toolbar, the
/// measurement box. `controls` goes to the bottom left.
fn stage(class: &str, name: &str, controls: &str, lang: &Lang) -> Result<String, String> {
    let tools = TOOLS
        .iter()
        .map(|t| {
            Ok(format!(
                "{}<button type=\"button\" data-tool=\"{}\" data-value=\"{}\" title=\"{name}  {key}\" aria-label=\"{name}\">{}<span>{key}</span></button>",
                if t.divide { "<i></i>" } else { "" },
                t.name,
                lang.name(value_of(t.icon))?,
                svg(t.icon),
                name = lang.name(t.name)?,
                key = t.key,
            ))
        })
        .collect::<Result<String, String>>()?;
    let cards = tour::CARDS
        .iter()
        .map(|(icon, buttons, on)| {
            let tool = TOOLS
                .iter()
                .find(|t| t.icon == *icon)
                .map_or("", |t| t.name);
            let buttons = buttons
                .iter()
                .map(|b| {
                    let label = lang.name(b)?;
                    Ok(format!(
                        "<button type=\"button\" data-button=\"{b}\">{label}</button>"
                    ))
                })
                .collect::<Result<String, String>>()?;
            Ok(format!(
                "<div class=\"card\" data-for=\"{tool}\" data-on=\"{on}\" hidden>{buttons}</div>\n"
            ))
        })
        .collect::<Result<String, String>>()?;
    Ok(format!(
        r#"<div class="{class}">
<canvas role="img" aria-label="{model}"></canvas>
<div class="file">{} <b>Cadget</b> <span>{name}.cadget</span></div>
<div class="toolbar" role="toolbar" aria-label="{toolbar}">{tools}</div>
{cards}<div class="snap" hidden><span></span></div>
<div class="cursor" hidden><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 2 L5 19 L9.5 15 L12.5 21.5 L15.5 20 L12.5 13.8 L18.5 13.8 Z"/></svg></div>
<button type="button" class="keycap" hidden></button>
<p class="hint" role="status" hidden></p>
<div class="bottom"><div class="controls">{controls}</div><button type="button" class="measure" aria-label="{measurement}"><span>{value}</span><output>—</output></button></div>
</div>
"#,
        svg(Icon::Body),
        model = lang.pick("3D model", "3D-Modell"),
        toolbar = lang.name("Tools")?,
        measurement = lang.pick("Measurement", "Maßeingabe"),
        value = lang.pick("Value", "Wert"),
    ))
}

/// What the measurement box says a value is for with this tool.
fn value_of(icon: Icon) -> &'static str {
    match icon {
        Icon::Circle | Icon::Sphere => "Radius",
        Icon::Rectangle | Icon::Templates | Icon::Edges => "Size",
        Icon::Line | Icon::Thread => "Length",
        Icon::Rotate => "Angle",
        Icon::Scale => "Scale",
        _ => "Distance",
    }
}

/// `home` leads from the page to the top folder of its language.
fn viewer_scripts(tour: &str, home: &str, lang: &Lang) -> String {
    let root = root(home, lang);
    format!(
        "<script src=\"{home}tours/{tour}.js\"></script>\n<script src=\"{root}assets/three.min.js\"></script>\n<script src=\"{root}assets/viewer.js\"></script>\n"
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

/// The way to the site's top folder, where the assets are, from a page whose
/// language has its top folder at `home`.
fn root(home: &str, lang: &Lang) -> String {
    format!("{home}{}", lang.pick("", "../"))
}

/// A whole page; `path` is where it is in the folder of its language.
fn page(title: &str, path: &str, body: &str, scripts: &str, lang: &Lang) -> String {
    let title = escape(title);
    // Like the app's icon: the body with its top face in orange.
    let logo = svg(Icon::Body).replacen(
        "<path",
        "<path class=\"top-face\" d=\"M12 3 L20 7.5 L12 12 L4 7.5 Z\"/><path",
        1,
    );
    let home = "../".repeat(path.matches('/').count());
    let root = root(&home, lang);
    let code = lang.code();
    let address = path.strip_suffix("index.html").unwrap_or(path);
    let nav: String = [
        ("get-started.html", "Get started", "Erste Schritte"),
        ("index.html#tours", "Tours", "Touren"),
        ("tools.html", "Tools", "Werkzeuge"),
        ("concepts.html", "How it works", "So funktioniert’s"),
        ("agents.html", "AI agents", "KI-Agenten"),
        ("releases.html", "What’s new", "Neuigkeiten"),
    ]
    .iter()
    .map(|(to, en, de)| format!("<a href=\"{home}{to}\">{}</a>", lang.pick(en, de)))
    .collect();
    // The same page in the other language, named in that language.
    let switch = lang.pick(
        format!("<a class=\"language\" href=\"{root}de/{path}\" lang=\"de\" hreflang=\"de\" aria-label=\"Deutsch\"><span>Deutsch</span></a>"),
        format!("<a class=\"language\" href=\"{root}{path}\" lang=\"en\" hreflang=\"en\" aria-label=\"English\"><span>English</span></a>"),
    );
    let foot = lang.pick(
        format!(
            r#"<p><a href="{home}releases.html">Cadget {VERSION}</a> runs on Linux and Windows. It is open source: <a href="https://github.com/Kaeptn-G/cadget">code and downloads on GitHub</a>.</p><p>For Macs there is only an <a href="{home}get-started.html#mac">older version</a>, which nobody has tested yet.</p>"#
        ),
        format!(
            r#"<p><a href="{home}releases.html">Cadget {VERSION}</a> läuft unter Linux und Windows. Der Quellcode ist offen: <a href="https://github.com/Kaeptn-G/cadget">Code und Downloads auf GitHub</a>.</p><p>Für Macs gibt es nur eine <a href="{home}get-started.html#mac">ältere Version</a>, die noch niemand getestet hat.</p>"#
        ),
    );
    format!(
        r#"<!doctype html>
<html lang="{code}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="alternate" hreflang="en" href="{ADDRESS}{address}">
<link rel="alternate" hreflang="de" href="{ADDRESS}de/{address}">
<link rel="alternate" hreflang="x-default" href="{ADDRESS}{address}">
<link rel="icon" type="image/svg+xml" href="{root}assets/cadget.svg">
<link rel="stylesheet" href="{root}assets/style.css">
</head>
<body>
<header class="top"><a class="brand" href="{home}index.html">{logo}Cadget</a><nav>{nav}<a href="https://github.com/Kaeptn-G/cadget">GitHub</a></nav>{switch}</header>
{body}<footer class="foot">{foot}</footer>
{scripts}</body>
</html>
"#
    )
}

fn tour_page(name: &str, t: &Tour, lang: &Lang) -> Result<String, String> {
    let count = t.steps.len();
    let steps: String = t
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let n = i + 1;
            let moves: String = s.moves.iter().enumerate().map(|(k, m)| move_item(k, m, lang)).collect();
            let place = lang.pick(
                format!("Step {n} of {count}"),
                format!("Schritt {n} von {count}"),
            );
            format!(
                "<section class=\"step\" id=\"step-{n}\">\n<p class=\"count\">{place}</p>\n<h2>{}</h2>\n<ol class=\"moves\">\n{moves}</ol>\n{}</section>\n",
                escape(&s.title),
                markdown(&s.text)
            )
        })
        .collect();
    let controls = format!(
        "<button type=\"button\" class=\"play\">{}</button><button type=\"button\" class=\"try\" aria-pressed=\"false\">{}</button>",
        lang.pick("Play again", "Nochmal"),
        lang.pick("Try it yourself", "Selbst machen"),
    );
    let hand = lang.pick(
        "Every step starts with the arrow in hand. In the app, press <kbd>Space</kbd> to get it.",
        "Jeder Schritt beginnt mit dem Pfeil in der Hand. In der App bekommst du ihn mit der Leertaste, <kbd>Space</kbd>.",
    );
    let body = format!(
        r#"<main>
<div class="tour">
<article>
<section class="intro">
<h1>{}</h1>
{}<p>{hand}</p>
</section>
{steps}</article>
{}</div>
</main>
"#,
        escape(&t.title),
        markdown(&t.intro),
        stage("stage scrolled", name, &controls, lang)?
    );
    let title = format!("{} · Cadget", t.title);
    Ok(page(
        &title,
        &format!("tours/{name}.html"),
        &body,
        &viewer_scripts(name, "../", lang),
        lang,
    ))
}

/// One line of a step's instructions: what to do, and the key for it.
fn move_item(index: usize, m: &tour::Done, lang: &Lang) -> String {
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
        (Some(v), None) => {
            let v = escape(v);
            lang.pick(format!("Type <b>{v}</b>"), format!("Tippe <b>{v}</b> ein"))
        }
        _ => escape(&m.say),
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

    #[test]
    fn every_version_says_what_is_new() {
        let list = |log: &str| release_list(log, "0.2.0", &Lang::english());
        let old = "## 0.1.9 - 2027-01-01\n\n- Old\n";
        let new = "# What's new\n\n## Unreleased\n\n- Later\n\n## 0.2.0 - 2027-02-03\n\n- New\n\n";
        let html = list(&format!("{new}{old}")).unwrap();
        assert!(html.find("New").unwrap() < html.find("Old").unwrap());
        assert!(html.contains("id=\"v0.2.0\"") && !html.contains("Later"));

        let fails = |log: &str, why: &str| {
            let e = list(log).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        fails(old, "the newest version is 0.1.9, but this is 0.2.0");
        fails("## Unreleased\n\n- Later\n", "missing");
        fails("## 0.2.0 - soon\n\n- New\n", "is not like");
        fails("## 0.2.0 - 2027-02-03\n\n", "nothing is said");
        fails(&format!("{old}## Unreleased\n"), "must come first");
    }

    #[test]
    fn both_changelogs_have_the_same_versions_and_entries() {
        let english = "# What's new\n\n## Unreleased\n\n### New\n\n- A\n  b\n\n## 0.2.0 - 2027-02-03\n\n- C\n- D\n";
        let german = "# Neuigkeiten\n\n## Unveröffentlicht\n\n### Neu\n\n- A\n\n## 0.2.0 - 2027-02-03\n\n- C\n- D\n";
        same_releases(english, german).unwrap();
        let lang = Lang::with(Default::default());
        let html = release_list(german, "0.2.0", &lang).unwrap();
        assert!(html.contains("<time datetime=\"2027-02-03\">03.02.2027</time>"));
        assert!(!html.contains("Neu"), "not released yet");
        for (old, new, reason) in [
            (
                "\n## 0.2.0 - 2027-02-03\n\n- C\n- D\n",
                "",
                "\"0.2.0 - 2027-02-03\" is missing",
            ),
            ("02-03", "02-04", "where CHANGELOG.md has"),
            ("- D\n", "", "\"0.2.0 - 2027-02-03\" does not have the same"),
            ("- A\n", "", "\"Unreleased\" does not have the same"),
            (
                "- D\n",
                "- D\n\n## 0.1.0 - 2027-01-01\n",
                "CHANGELOG.md has no",
            ),
        ] {
            assert!(german.contains(old), "{old}");
            let e = same_releases(english, &german.replace(old, new)).unwrap_err();
            assert!(e.contains(reason), "{e}");
        }
    }

    #[test]
    fn a_missing_page_or_tool_text_stops_the_build() {
        let dir = tempfile::tempdir().unwrap();
        let (en, de) = (dir.path().join("en"), dir.path().join("de"));
        write(&en.join("a.html"), "").unwrap();
        write(&de.join("a.html"), "").unwrap();
        same_files(&en, &de, "html").unwrap();
        write(&en.join("b.html"), "").unwrap();
        let e = same_files(&en, &de, "html").unwrap_err();
        assert!(e.contains("b.html is missing"), "{e}");
        fs::rename(en.join("b.html"), de.join("b.html")).unwrap();
        assert!(same_files(&en, &de, "html").is_err());

        let texts = site().join("de/tools.json");
        let app = site().join("../../crates/cadget-app/src/lang/de");
        let lang = Lang::german(&app).unwrap();
        let list = tool_list(&texts, &lang).unwrap();
        assert!(list.contains("<h3>Drücken/Ziehen <kbd>P</kbd></h3>"));
        let less = dir.path().join("tools.json");
        write(&less, read(&texts).unwrap().replace("\"Drop\"", "\"Fall\"")).unwrap();
        assert!(
            tool_list(&less, &lang)
                .unwrap_err()
                .contains("no text for Drop")
        );
    }

    fn site() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/site")
    }

    /// What is changed in a page in one language must not be forgotten in the
    /// other: both have the same tags, with the same links, and the same keys.
    #[test]
    fn pages_and_tours_have_the_same_parts_in_both_languages() {
        let parts = |path: &Path| {
            let html = read(path).unwrap();
            let mut parts: Vec<String> = (html.split('<').skip(1))
                .map(|tag| {
                    let (tag, text) = tag.split_once('>').unwrap();
                    match tag {
                        "kbd" => format!("kbd {text}"),
                        _ => tag.replace(char::is_whitespace, " "),
                    }
                })
                .collect();
            parts.sort();
            parts
        };
        for (dir, extension) in [("", "html"), ("tours", "md")] {
            for path in files(&site().join(dir), extension).unwrap() {
                let german = site().join("de").join(dir).join(path.file_name().unwrap());
                let (mut only_german, mut only_english) = (parts(&german), Vec::new());
                for part in parts(&path) {
                    match only_german.iter().position(|p| *p == part) {
                        Some(i) => drop(only_german.remove(i)),
                        None => only_english.push(part),
                    }
                }
                assert!(
                    only_german.is_empty() && only_english.is_empty(),
                    "{}: only in English {only_english:?}, only in German {only_german:?}",
                    path.display()
                );
            }
        }
    }

    /// Builds the real site: every tour must work with the core as it is.
    #[test]
    fn the_site_builds_and_its_links_lead_somewhere() {
        let out = tempfile::tempdir().unwrap();
        assert!(build(&site(), out.path()).unwrap() >= 2);
        for folder in ["", "tours/", "de/", "de/tours/"] {
            let dir = out.path().join(folder);
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|e| e != "html") {
                    continue;
                }
                let html = fs::read_to_string(&path).unwrap();
                let name = path.file_name().unwrap().to_string_lossy();
                assert!(
                    !html.contains("{{") && !html.contains("<!-- "),
                    "{folder}{name}"
                );
                // The same page in the other language, and both for search engines.
                let page = format!("{}{name}", folder.trim_start_matches("de/"));
                let german = folder.starts_with("de/");
                let code = if german { "de" } else { "en" };
                assert!(html.contains(&format!("<html lang=\"{code}\">")));
                let (_, link) = html.split_once("<a class=\"language\" href=\"").unwrap();
                let other = dir.join(link.split_once('"').unwrap().0);
                let expected = out.path().join(if german { "" } else { "de" }).join(&page);
                assert_eq!(
                    other.canonicalize().unwrap(),
                    expected.canonicalize().unwrap()
                );
                let address = page.replace("index.html", "");
                for (code, at) in [("en", ""), ("de", "de/")] {
                    let link = format!("hreflang=\"{code}\" href=\"{ADDRESS}{at}{address}\"");
                    assert!(html.contains(&link), "{folder}{name}: {link}");
                }
                for attr in ["href=\"", "src=\"", "srcset=\""] {
                    for rest in html.split(attr).skip(1) {
                        let link = rest.split('"').next().unwrap();
                        if link.starts_with("https://") {
                            continue;
                        }
                        let (file, id) = link.split_once('#').unwrap_or((link, ""));
                        let to = if file.is_empty() {
                            path.clone()
                        } else {
                            dir.join(file)
                        };
                        assert!(to.exists(), "{}: {link}", path.display());
                        if !id.is_empty() {
                            let to = fs::read_to_string(to).unwrap();
                            let id = format!("id=\"{id}\"");
                            assert!(to.contains(&id), "{}: {link}", path.display());
                        }
                    }
                }
            }
        }
    }
}
