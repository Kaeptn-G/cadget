//! Tests of the whole app in German: a few flows as the user sees them, and
//! whether the longer texts have room.

use super::testing::Harness;
use super::*;
use crate::lang::Language;

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn german() -> Harness {
    lang::set(Language::German);
    Harness::new()
}

#[test]
fn draw_and_pull_with_german_hints_and_english_names() {
    let mut h = german();
    h.run(Vec::new());
    assert!(h.shows("Werte eintippen + Enter · Shift+S Einrasten"));
    h.key(Key::R);
    assert!(h.app.status.starts_with("Rechteck: erste Ecke"));
    h.click(DVec3::ZERO);
    assert!(h.shows("Größe") && h.shows("Breite;Tiefe eintippen"));
    h.enter("20;10");
    assert_eq!(h.app.status, "Rechteck ✔");
    h.key(Key::P);
    h.click(v(10.0, 5.0, 0.0));
    h.run(Vec::new());
    assert!(h.shows("Maus bewegen und klicken, oder Abstand eintippen"));
    h.enter("0");
    h.run(Vec::new());
    assert!(h.shows("Drücken/Ziehen: der Abstand darf nicht null sein"));
    h.click(v(10.0, 5.0, 0.0));
    h.enter("5");
    assert_eq!(h.app.status, "Drücken/Ziehen ✔");
    // What the project stores does not depend on the language.
    assert_eq!(h.scene().bodies[0].name, "Body 1");
    h.select(&[v(10.0, 5.0, 5.0)]);
    for text in [
        "Gliederung",
        "1 Körper",
        "Bearbeitbar · 6 Flächen",
        "Manifold",
    ] {
        assert!(h.shows(text), "{text}");
    }
    assert!(h.shows("1 ausgewählt · Delete löscht es"));
}

#[test]
fn wrong_values_and_files_say_why_in_german() {
    let mut h = german();
    h.click(DVec3::ZERO);
    h.enter("1;2;3");
    assert!(h.app.status.starts_with("tippe „Breite;Tiefe“"));
    h.app.open_path("/no/such.cadget".into());
    if cfg!(target_os = "linux") {
        let why = "Datei oder Ordner nicht gefunden (Systemfehler 2)";
        assert_eq!(h.app.status, format!("Öffnen fehlgeschlagen: {why}"));
    }
    h.app.export();
    let nothing = "Exportieren fehlgeschlagen: es gibt nichts zu exportieren";
    assert_eq!(h.app.status, nothing);
}

#[test]
fn a_key_that_moves_is_asked_about_in_german() {
    let mut h = german();
    h.app.open_hotkeys();
    for _ in 0..4 {
        h.run(Vec::new());
    }
    h.press("R");
    h.key(Key::C);
    h.run(Vec::new());
    assert!(h.shows("C gehört zu „Kreis“, dort bleibt dann keine Taste. Jetzt für „Rechteck“"));
    h.press("Verschieben");
    h.run(Vec::new());
    assert!(h.shows("Rechteck: C"));
}

/// The texts on screen that leave it or lie on another, in the cards.
fn crowded(h: &Harness) -> Vec<String> {
    let mut bad = Vec::new();
    let screen = Rect::from_min_size(Pos2::ZERO, h.size).expand(0.5);
    let texts: Vec<_> = h
        .texts
        .iter()
        .filter(|(t, _)| !t.trim().is_empty() && !t.contains("wgpu"))
        .collect();
    for (i, (a, at)) in texts.iter().enumerate() {
        if !screen.contains_rect(*at) {
            bad.push(format!("'{a}' leaves the screen: {at}"));
        }
        for (b, other) in &texts[i + 1..] {
            let both = at.intersect(*other);
            if both.width() > 1.0 && both.height() > 3.0 {
                bad.push(format!("'{a}' lies on '{b}'"));
            }
        }
    }
    bad
}

/// The app at `size` with every card and every hint that waits for a click.
fn crowded_anywhere(size: Vec2) -> Vec<String> {
    let mut h = Harness::new();
    h.size = size;
    let id = h.boxed(DVec3::ZERO, v(20.0, 20.0, 10.0));
    let mut bad = Vec::new();
    let mut look = |h: &mut Harness, what: &str| {
        // Cards take a frame or two to find their size.
        for _ in 0..4 {
            h.run(Vec::new());
        }
        bad.extend(crowded(h).into_iter().map(|b| format!("{what}: {b}")));
    };
    use ToolKind::*;
    for tool in [
        Select, Line, Rectangle, Circle, Sphere, Thread, PushPull, Edges, Move, Rotate, Scale,
        Tape, Boolean, Color, Drop, LayFlat, Templates,
    ] {
        h.app.selection.clear();
        h.app.set_tool(tool);
        look(&mut h, &format!("{tool:?}"));
        h.app.selection = vec![id];
        h.app.set_tool(tool);
        h.app.tools.axis_lock = Some(Axis::Y);
        look(&mut h, &format!("{tool:?} with a selection"));
        // With the mouse in the view the position shows, too.
        if size.x > 1000.0 {
            h.point(v(0.0, 40.0, 0.0));
            look(&mut h, &format!("{tool:?} with the mouse"));
            h.run(vec![egui::Event::PointerGone]);
        }
    }
    let other = h.boxed(v(40.0, 0.0, 0.0), v(20.0, 20.0, 10.0));
    let set = SetColor {
        ids: vec![other],
        color: Some(cadget_core::Color([0, 0, 0])),
    };
    h.app.execute(Command::SetColor(set));
    h.app.selection = vec![id, other];
    h.app.set_tool(Boolean);
    look(&mut h, "bodies in different colors");
    h.app.session().doc.undo();
    h.app.session().doc.undo();
    h.app.session().doc.undo();
    h.app.selection.clear();
    h.app.start_section();
    look(&mut h, "a section without a body");
    h.app.selection = vec![id];
    h.run(Vec::new());
    for mode in [SectionMode::Move, SectionMode::Tilt, SectionMode::Pins] {
        let step = h.app.tools.set_section_mode(mode);
        h.app.take(step);
        look(&mut h, &format!("{mode:?}"));
    }
    h.app.close_section();
    h.app.selection.clear();
    let group = Command::Group(MakeGroup {
        ids: vec![id],
        name: None,
    });
    let group = h.app.execute(group).unwrap().created[0];
    h.app.open(Some(group));
    look(&mut h, "an open group");
    bad
}

#[test]
fn german_texts_have_room_in_the_cards() {
    // The size the window starts with, and a narrow one, as on a small screen.
    for size in [Vec2::new(1280.0, 800.0), Vec2::new(760.0, 700.0)] {
        lang::set(Language::English);
        let english = crowded_anywhere(size);
        assert!(english.is_empty(), "{size}: {english:#?}");
        lang::set(Language::German);
        let german = crowded_anywhere(size);
        assert!(german.is_empty(), "{size}: {german:#?}");
    }
}

#[test]
fn nothing_lies_on_each_other_in_the_search_for_a_command() {
    for language in [Language::English, Language::German] {
        lang::set(language);
        let mut h = Harness::new();
        h.size = Vec2::from(MIN_WINDOW);
        h.app.set_tool(ToolKind::Select);
        let ctx = h.ctx.clone();
        h.app.open_palette(&ctx);
        // Every row once, as the list scrolls through them; and some results.
        let rows = 60;
        for i in 0..rows {
            if i > 0 {
                h.key(Key::ArrowDown);
            }
            for _ in 0..8 {
                h.run(Vec::new());
            }
            // What scrolls out at the edges is cut off there.
            let inside = |at: &Rect| at.top() > 125.0 && at.bottom() < 405.0;
            let middle = |at: &Rect| at.left() > 400.0 && at.right() < 880.0;
            h.texts.retain(|(_, at)| inside(at) && middle(at));
            assert!(h.texts.len() > 10);
            let bad = crowded(&h);
            assert!(bad.is_empty(), "{bad:#?}");
        }
        assert_eq!(h.app.palette.as_ref().unwrap().selected, rows - 1);
    }
}

#[test]
fn the_cards_at_the_top_have_room_in_the_narrowest_window() {
    for language in [Language::English, Language::German] {
        lang::set(language);
        for name in ["a.cadget", "a very long name of a part, version 12.cadget"] {
            for agent in [None, Some(Err("no port".to_string()))] {
                let mut h = Harness::new();
                h.size = Vec2::from(MIN_WINDOW);
                h.app.mcp.server = agent;
                h.app.session().path = Some(name.into());
                h.draw(0.0);
                for _ in 0..5 {
                    h.run(Vec::new());
                }
                let card = |id: &str| {
                    let rect = h.ctx.memory(|m| m.area_rect(egui::Id::unique(id)));
                    rect.expect("the card is there")
                };
                let (header, tools) = (card("cadget header"), card("cadget tools"));
                let agent = card("cadget agent");
                assert!(header.right() < tools.left(), "{name}: {header} {tools}");
                assert!(tools.right() < agent.left(), "{name}: {tools} {agent}");
            }
        }
    }
}

#[test]
fn german_names_have_room_in_the_window_for_the_hotkeys() {
    let mut h = german();
    h.app.open_hotkeys();
    h.size.y = 3000.0;
    for _ in 0..4 {
        h.run(Vec::new());
    }
    for action in Action::all() {
        let name = action.title();
        let at = h.texts.iter().rfind(|(t, _)| t == name).unwrap().1;
        assert!(at.width() <= 182.0, "{name}: {}", at.width());
    }
    h.press("R");
    let right = |text: &str| h.texts.iter().rfind(|(t, _)| t == text).unwrap().1.right();
    let window = 440.0;
    let left = h.texts.iter().rfind(|(t, _)| t == "Tastenkürzel").unwrap();
    assert!(right("Abbrechen") <= left.1.left() + window);
}
