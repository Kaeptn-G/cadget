use cadget_agent::{Session, call_tool, tool_defs};
use serde_json::{Value, json};

fn call(s: &mut Session, name: &str, args: Value) -> Value {
    call_tool(s, name, args)
        .unwrap_or_else(|e| panic!("{name} failed: {e}"))
        .json()
}

#[test]
fn every_tool_has_an_object_schema_and_description() {
    let defs = tool_defs();
    for name in [
        "draw_rectangle",
        "draw_circle",
        "draw_outline",
        "draw_sphere",
        "thread",
        "draw_line",
        "push_pull",
        "boolean",
        "delete",
        "move",
        "rotate",
        "scale",
        "chamfer_edges",
        "round_edges",
        "place_on_plane",
        "add_guide",
        "group",
        "ungroup",
        "set_group",
        "rename",
        "set_visible",
        "set_color",
        "import_mesh",
        "convert_body",
        "repair",
        "separate",
        "place_template",
        "list_templates",
        "import_stl",
        "import_3mf",
        "get_scene",
        "measure",
        "run_commands",
        "undo",
        "redo",
        "save",
        "export_stl",
        "export_3mf",
    ] {
        let t = defs
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        assert_eq!(t.input_schema["type"], "object", "{name}");
        assert!(!t.description.is_empty(), "{name}");
    }
}

#[test]
fn agent_flow_draw_pull_refine_export_save_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let sketch = call(
        &mut s,
        "draw_rectangle",
        json!({"corner": [0, 0, 0], "width": 30, "depth": 20}),
    )["created"][0]
        .clone();
    let body =
        call(&mut s, "push_pull", json!({"face": sketch, "distance": 10}))["created"][0].clone();

    let scene = call(&mut s, "get_scene", json!({}));
    let b = &scene["bodies"][0];
    assert_eq!(b["id"], body);
    assert_eq!(b["manifold"], true);
    let top = b["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2] == 1.0)
        .unwrap()["id"]
        .clone();
    call(&mut s, "push_pull", json!({"face": top, "distance": 0.01}));

    let stl = dir.path().join("part.stl");
    let r = call(&mut s, "export_stl", json!({"path": stl}));
    assert_eq!(r["triangles"], 12);
    let back = cadget_io::read_stl(std::fs::File::open(&stl).unwrap()).unwrap();
    assert!((back.volume() - 30.0 * 20.0 * 10.01).abs() < 1e-2);

    let proj = dir.path().join("part.cadget");
    call(&mut s, "save", json!({"path": proj}));
    let reopened = Session::open_or_new(proj).unwrap();
    assert_eq!(reopened.doc.scene(), s.doc.scene());
}

#[test]
fn run_commands_is_one_undo_step_and_atomic() {
    let mut s = Session::default();
    let r = call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 5, "depth": 5},
            {"command": "push_pull", "face": 1, "distance": 2}
        ]}),
    );
    assert_eq!(r["outcomes"].as_array().unwrap().len(), 2);
    assert_eq!(s.doc.scene().bodies.len(), 1);
    call(&mut s, "undo", json!({}));
    assert!(s.doc.scene().bodies.is_empty() && s.doc.scene().sketch.is_empty());

    let before = s.doc.scene().clone();
    let err = call_tool(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 5, "depth": 5},
            {"command": "push_pull", "face": 999, "distance": 2}
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("command 1"), "{err}");
    assert_eq!(s.doc.scene(), &before);
}

#[test]
fn errors_are_messages_not_panics() {
    let mut s = Session::default();
    assert!(
        call_tool(&mut s, "push_pull", json!({"face": 1, "distance": 1}))
            .unwrap_err()
            .contains("no entity")
    );
    assert!(
        call_tool(&mut s, "nope", json!({}))
            .unwrap_err()
            .contains("unknown command")
    );
    assert!(
        call_tool(&mut s, "export_stl", json!({"path": "/tmp/x.stl"}))
            .unwrap_err()
            .contains("nothing to export")
    );
}

#[test]
fn render_view_returns_a_png_or_a_clear_gpu_error() {
    let mut s = Session::default();
    call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 5, "depth": 5},
            {"command": "push_pull", "face": 1, "distance": 2}
        ]}),
    );
    match call_tool(
        &mut s,
        "render_view",
        json!({"view": "front", "width": 128, "height": 96}),
    ) {
        Ok(cadget_agent::ToolOutput::Png(png)) => assert_eq!(&png[1..4], b"PNG"),
        Ok(other) => panic!("expected png, got {other:?}"),
        Err(e) => assert!(
            e.contains("GPU") || e.contains("adapter"),
            "unexpected error: {e}"
        ),
    }
    assert!(
        call_tool(&mut s, "render_view", json!({"view": "sideways"}))
            .unwrap_err()
            .contains("unknown view")
    );
    assert!(
        call_tool(&mut s, "render_view", json!({"transparent": "yes"}))
            .unwrap_err()
            .contains("transparent")
    );
    for section in [
        json!({}),
        json!({"point": [0, 0]}),
        json!({"point": [0, 0, 5], "normal": [0, 0, 0]}),
    ] {
        assert!(
            call_tool(&mut s, "render_view", json!({ "section": section }))
                .unwrap_err()
                .contains("must"),
        );
    }
}

#[test]
fn run_commands_resolves_references_to_earlier_results() {
    let mut s = Session::default();
    call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 5, "depth": 5}
        ]}),
    );
    let r = call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [10, 0, 0], "width": 4, "depth": 4},
            {"command": "push_pull", "face": "$0", "distance": 3}
        ]}),
    );
    let body = r["outcomes"][1]["created"][0].as_u64().unwrap();
    let scene = call(&mut s, "get_scene", json!({}));
    assert_eq!(scene["bodies"][0]["id"], body);
    assert_eq!(scene["bodies"][0]["volume_mm3"], 48.0);

    let err = call_tool(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "push_pull", "face": "$3", "distance": 3}
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("not run yet"), "{err}");
}

/// A mounting plate: screw hole and pocket drawn on the top face, a second
/// body subtracted as a notch, all in one undo step.
#[test]
fn agent_draws_on_faces_and_uses_booleans_in_one_transaction() {
    let mut s = Session::default();
    let r = call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 40, "depth": 30},
            {"command": "push_pull", "face": "$0", "distance": 5},
            {"command": "draw_circle", "center": [8, 8, 5], "radius": 1.6, "normal": [0, 0, 1]},
            {"command": "push_pull", "face": "$2", "distance": -5},
            {"command": "draw_rectangle", "corner": [20, 10, 5], "width": 12, "depth": 10, "normal": [0, 0, 1]},
            {"command": "push_pull", "face": "$4", "distance": -2},
            {"command": "draw_rectangle", "corner": [-1, 25, 0], "width": 42, "depth": 6},
            {"command": "push_pull", "face": "$6", "distance": 3},
            {"command": "boolean", "op": "subtract", "target": "$1", "tool": "$7"}
        ]}),
    );
    assert_eq!(r["outcomes"].as_array().unwrap().len(), 9);
    let scene = call(&mut s, "get_scene", json!({}));
    let bodies = scene["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["manifold"], true);
    let v = bodies[0]["volume_mm3"].as_f64().unwrap();
    // 40×30×5 − hole − pocket 12×10×2 − notch 40×5×3
    let n = cadget_core::draw::default_circle_segments(1.6) as f64;
    let hole = 5.0 * 0.5 * n * 1.6 * 1.6 * (std::f64::consts::TAU / n).sin();
    let expected = 6000.0 - 240.0 - 600.0 - hole;
    assert!((v - expected).abs() < 1e-3, "volume {v} vs {expected}");
    assert!(
        bodies[0]["faces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["holes"].as_array().is_some_and(|h| !h.is_empty())),
        "top face has holes"
    );
    let png = call_tool(&mut s, "render_view", json!({"view": "iso"})).unwrap();
    if let (cadget_agent::ToolOutput::Png(bytes), Ok(dir)) =
        (png, std::env::var("CADGET_RENDER_DIR"))
    {
        std::fs::write(std::path::Path::new(&dir).join("plate.png"), bytes).unwrap();
    }
    assert_eq!(call(&mut s, "undo", json!({}))["undone"], true);
    assert_eq!(call(&mut s, "get_scene", json!({}))["bodies"], json!([]));
}

#[test]
fn measure_gives_distance_and_delta_and_changes_nothing() {
    let mut s = Session::default();
    let r = call(
        &mut s,
        "measure",
        json!({"from": [1, 2, 3], "to": [4, 6, 3]}),
    );
    assert_eq!(r["distance"], 5.0);
    assert_eq!(r["delta"], json!([3.0, 4.0, 0.0]));
    assert!(!s.doc.can_undo());
    for bad in [
        json!({"from": [0, 0, 0]}),
        json!({"from": [0, 0], "to": [1, 1, 1]}),
    ] {
        assert!(call_tool(&mut s, "measure", bad).is_err());
    }
}

#[test]
fn guides_are_added_and_listed_for_agents() {
    let mut s = Session::default();
    let id = call(
        &mut s,
        "add_guide",
        json!({"point": [0, 10, 0], "direction": [2, 0, 0]}),
    )["created"][0]
        .clone();
    let scene = call(&mut s, "get_scene", json!({}));
    assert_eq!(scene["guides"][0]["id"], id);
    assert_eq!(scene["guides"][0]["direction"], json!([1.0, 0.0, 0.0]));
}

#[test]
fn agents_group_with_references_and_see_the_tree() {
    let mut s = Session::default();
    let r = call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 10, "depth": 10},
            {"command": "push_pull", "face": "$0", "distance": 5},
            {"command": "group", "ids": ["$1"], "name": "Base"},
            {"command": "set_visible", "ids": ["$2"], "visible": false}
        ]}),
    );
    let group = r["outcomes"][2]["created"][0].clone();
    let scene = call(&mut s, "get_scene", json!({}));
    assert_eq!(scene["groups"][0]["id"], group);
    assert_eq!(scene["groups"][0]["name"], "Base");
    assert_eq!(scene["groups"][0]["hidden"], true);
    assert_eq!(scene["bodies"][0]["group"], group);
}

#[test]
fn agents_import_stl_files_and_export_non_manifold_bodies_only_with_force() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    let sketch = call(
        &mut s,
        "draw_rectangle",
        json!({"corner": [0, 0, 0], "width": 10, "depth": 10}),
    )["created"][0]
        .clone();
    call(&mut s, "push_pull", json!({"face": sketch, "distance": 10}));
    let stl = dir.path().join("cube.stl");
    call(&mut s, "export_stl", json!({"path": stl}));

    let r = call(&mut s, "import_stl", json!({"path": stl}));
    let id = r["created"][0].clone();
    let scene = call(&mut s, "get_scene", json!({}));
    let body = scene["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(body["name"], "cube");
    assert_eq!(body["bounds"]["min"], json!([-5.0, -5.0, 0.0]));
    assert!(body.get("kind").is_none(), "a cube is Editable");

    let r = call(
        &mut s,
        "import_stl",
        json!({"path": stl, "kind": "mesh", "keep_position": true, "name": "raw"}),
    );
    let raw = r["created"][0].clone();
    // Break the mesh: a lone triangle body is open.
    call(
        &mut s,
        "import_mesh",
        json!({"vertices": [[0, 0, 0], [1, 0, 0], [0, 1, 0]], "triangles": [[0, 1, 2]], "name": "flap"}),
    );
    let out = dir.path().join("all.stl");
    let err = call_tool(&mut s, "export_stl", json!({"path": out})).unwrap_err();
    assert!(err.contains("flap") && err.contains("force"), "{err}");
    let r = call(&mut s, "export_stl", json!({"path": out, "force": true}));
    assert_eq!(r["warnings"][0]["body"], "flap");
    let out = dir.path().join("all.3mf");
    let err = call_tool(&mut s, "export_3mf", json!({"path": out})).unwrap_err();
    assert!(err.contains("flap") && !out.exists(), "{err}");
    let r = call(&mut s, "export_3mf", json!({"path": out, "force": true}));
    assert_eq!(r["warnings"][0]["body"], "flap");
    assert_eq!((&r["objects"], &r["triangles"]), (&json!(4), &json!(37)));
    assert!(
        (r["volume_mm3"].as_f64().unwrap() - 3000.0).abs() < 1e-6,
        "{r}"
    );
    assert!(std::fs::read(&out).unwrap().starts_with(b"PK"));
    let scene = call(&mut s, "get_scene", json!({}));
    assert!(
        scene["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["id"] == raw && b["kind"] == "mesh")
    );
}

fn rectangle(s: &mut Session, x: f64) -> Value {
    call(
        s,
        "draw_rectangle",
        json!({ "corner": [x, 0.0, 0.0], "width": 10.0, "depth": 10.0 }),
    )
}

#[test]
fn detached_calls_work_on_a_copy_and_install_it() {
    let session = std::sync::Mutex::new(Session::default());
    let out = cadget_agent::run_detached(&session, |s| {
        let face = rectangle(s, 0.0)["created"][0].clone();
        call(s, "push_pull", json!({ "face": face, "distance": 5.0 }))
    })
    .unwrap();
    let s = session.lock().unwrap();
    let body = out["created"][0].as_u64().unwrap();
    let b = s.doc.scene().body(cadget_core::EntityId(body)).unwrap();
    assert!(b.cached().is_warm(), "new meshes come warm");
    // The history came along: rectangle and push/pull.
    let mut d = s.doc.clone();
    assert!(d.undo() && d.undo() && !d.undo());
}

#[test]
fn a_detached_call_runs_again_if_the_session_changed_meanwhile() {
    let session = std::sync::Mutex::new(Session::default());
    let mut calls = 0;
    run_and_interfere(&session, &mut calls);
    assert_eq!(calls, 2, "the first result was stale");
    let s = session.lock().unwrap();
    assert_eq!(s.doc.scene().sketch.len(), 2, "both changes are kept");
}

fn run_and_interfere(session: &std::sync::Mutex<Session>, calls: &mut usize) {
    cadget_agent::run_detached(session, |s| {
        *calls += 1;
        if *calls == 1 {
            // Someone else changes the session while this call works on its copy.
            rectangle(&mut session.lock().unwrap(), 50.0);
        }
        rectangle(s, 0.0)
    })
    .unwrap();
}

#[test]
fn a_detached_call_does_not_reach_a_file_opened_meanwhile() {
    let session = std::sync::Mutex::new(Session::default());
    let mut calls = 0;
    let out = cadget_agent::run_detached(&session, |s| {
        calls += 1;
        // As new and as unnamed as the one before, but another one.
        *session.lock().unwrap() = Session::default();
        rectangle(s, 0.0)
    });
    assert!(out.unwrap_err().contains("another project"));
    assert_eq!(calls, 1);
    assert!(session.lock().unwrap().doc.scene().sketch.is_empty());
}

#[test]
fn work_started_in_another_project_does_not_run() {
    let session = std::sync::Mutex::new(Session::default());
    let id = session.lock().unwrap().id();
    let count = |s: &mut Session| s.doc.scene().sketch.len();
    assert_eq!(cadget_agent::run_detached_in(&session, id, count), Ok(0));
    *session.lock().unwrap() = Session::default();
    let out = cadget_agent::run_detached_in(&session, id, |_| panic!("runs"));
    let why: Result<(), String> = out;
    assert!(why.unwrap_err().contains("another project"));
}

#[test]
fn detached_calls_take_turns() {
    // A client sends a change and then a read without waiting in between:
    // the read must see the change, as it did when calls held the lock.
    let session = std::sync::Arc::new(std::sync::Mutex::new(Session::default()));
    let (started, wait) = std::sync::mpsc::channel();
    let s2 = session.clone();
    let writer = std::thread::spawn(move || {
        cadget_agent::run_detached(&s2, |s| {
            started.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(100));
            rectangle(s, 0.0)
        })
    });
    wait.recv().unwrap();
    let seen = cadget_agent::run_detached(&session, |s| s.doc.scene().sketch.len()).unwrap();
    writer.join().unwrap().unwrap();
    assert_eq!(seen, 1);
}

/// Writing to `/dev/full` fails as on a full disk.
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_is_reported_by_export_and_save() {
    let mut s = Session::default();
    call(
        &mut s,
        "run_commands",
        json!({"commands": [
            {"command": "draw_rectangle", "corner": [0, 0, 0], "width": 5, "depth": 5},
            {"command": "push_pull", "face": "$0", "distance": 2}
        ]}),
    );
    for ascii in [false, true] {
        let args = json!({"path": "/dev/full", "ascii": ascii});
        assert!(call_tool(&mut s, "export_stl", args).is_err());
    }
    let e = call_tool(&mut s, "export_3mf", json!({"path": "/dev/full"})).unwrap_err();
    assert!(e.contains("No space left"), "{e}");
    assert!(call_tool(&mut s, "save", json!({"path": "/dev/full"})).is_err());
    assert!(s.is_dirty() && s.path.is_none());
}

#[test]
fn an_stl_file_with_two_parts_is_separated_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let stl = dir.path().join("pair.stl");
    let mut s = Session::default();
    for x in [0.0, 10.0] {
        let face = rectangle(&mut s, x)["created"][0].clone();
        call(
            &mut s,
            "push_pull",
            json!({ "face": face, "distance": 5.0 }),
        );
    }
    call(&mut s, "export_stl", json!({ "path": stl }));

    let mut s = Session::default();
    let one = call(&mut s, "import_stl", json!({ "path": stl }));
    assert_eq!(one["created"].as_array().unwrap().len(), 1, "as before");
    call(&mut s, "undo", json!({}));
    let r = call(
        &mut s,
        "import_stl",
        json!({ "path": stl, "separate": true }),
    );
    let made = r["created"].as_array().unwrap().clone();
    let scene = call(&mut s, "get_scene", json!({}));
    assert_eq!(scene["groups"][0]["name"], "pair");
    assert_eq!(scene["groups"][0]["id"], made[0]);
    let bodies = scene["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 2);
    for b in bodies {
        assert_eq!(b["volume_mm3"], 500.0);
        assert_eq!(b["manifold"], true);
        assert!(made.contains(&b["id"]));
    }
}

#[test]
fn agents_import_3mf_files_with_groups_and_colors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pair.3mf");
    let mut s = Session::default();
    let mut ids = Vec::new();
    for x in [30.0, 50.0] {
        let face = rectangle(&mut s, x)["created"][0].clone();
        let pull = json!({ "face": face, "distance": 5.0 });
        ids.push(call(&mut s, "push_pull", pull)["created"][0].clone());
    }
    call(&mut s, "group", json!({ "ids": ids, "name": "Pair" }));
    let red = json!({ "ids": [ids[0]], "color": "#D92B2B" });
    call(&mut s, "set_color", red);
    let before = call(&mut s, "get_scene", json!({}));
    call(&mut s, "export_3mf", json!({ "path": path }));

    for keep in [true, false] {
        let mut s = Session::default();
        let args = json!({ "path": path, "keep_position": keep });
        let r = call(&mut s, "import_3mf", args);
        let scene = call(&mut s, "get_scene", json!({}));
        assert_eq!(r, json!({ "created": [scene["groups"][0]["id"]] }));
        assert_eq!(scene["groups"][0]["name"], "Pair");
        assert_eq!(scene["bodies"][0]["color"], "#D92B2B");
        assert_eq!(scene["bodies"].as_array().unwrap().len(), 2);
        let same = scene["bodies"][0]["bounds"] == before["bodies"][0]["bounds"];
        assert_eq!(same, keep);
        assert_eq!(call(&mut s, "undo", json!({}))["undone"], true);
        assert_eq!(call(&mut s, "undo", json!({}))["undone"], false);
    }
    std::fs::write(&path, "no").unwrap();
    let error = call_tool(&mut s, "import_3mf", json!({ "path": path })).unwrap_err();
    assert!(error.contains("invalid file"), "{error}");
}

#[test]
fn templates_can_be_listed_and_placed_but_not_saved() {
    use cadget_io::TemplateFolder;
    let dir = tempfile::tempdir().unwrap();
    let folder = TemplateFolder::new(dir.path().join("templates"));
    // The only test here with templates: the folder is that of the process.
    cadget_agent::set_template_folder(folder.clone());
    let mut s = Session::default();
    let ids = call(
        &mut s,
        "run_commands",
        json!({ "commands": [
            { "command": "draw_outline", "outline": { "shape": "hexagon", "across_flats": 10 }, "center": [40, 0, 0] },
            { "command": "push_pull", "face": "$0", "distance": 5 },
        ] }),
    );
    let body: cadget_core::EntityId =
        serde_json::from_value(ids["outcomes"][1]["created"][0].clone()).unwrap();
    let nut = cadget_core::template_of(s.doc.scene(), &[body]).unwrap();
    folder.save("Nut", &nut).unwrap();
    std::fs::write(folder.path().join("bad.cadget"), "").unwrap();

    let list = call(&mut s, "list_templates", json!({}));
    assert_eq!(list["come_with_cadget"].as_array().unwrap().len(), 6);
    assert_eq!(list["come_with_cadget"][0]["outline"]["shape"], "hexagon");
    let saved = &list["saved_by_user"];
    assert!(saved[0]["name"] == "bad" && saved[0]["error"].is_string());
    assert_eq!(saved[1]["name"], "Nut");
    assert!((saved[1]["size"][2].as_f64().unwrap() - 5.0).abs() < 1e-9);

    let made = call(
        &mut s,
        "place_template",
        json!({ "name": "nut", "point": [0, 0, 5] }),
    );
    assert_eq!(made["created"].as_array().unwrap().len(), 1);
    call(
        &mut s,
        "run_commands",
        json!({ "commands": [
            { "command": "place_template", "name": "Nut", "point": [0, 30, 0] },
            { "command": "move", "ids": ["$0"], "offset": [0, 0, 7] },
        ] }),
    );
    let scene = call(&mut s, "get_scene", json!({}));
    assert_eq!(scene["bodies"].as_array().unwrap().len(), 3);
    assert_eq!(scene["bodies"][2]["bounds"]["min"][2], 7.0);
    for (name, why) in [("bad", "invalid file"), ("../Nut", "no template")] {
        let e = call_tool(&mut s, "place_template", json!({ "name": name })).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let defs = tool_defs();
    let place = defs.iter().find(|t| t.name == "place_template").unwrap();
    assert!(place.input_schema["properties"].get("content").is_none());
    for name in ["save_template", "delete_template", "rename_template"] {
        assert!(defs.iter().all(|t| t.name != name));
    }
}

#[test]
fn an_agent_chamfers_by_point_and_rounds_by_face() {
    let mut s = Session::default();
    let sketch = json!({ "corner": [0, 0, 0], "width": 20, "depth": 20 });
    let face = call(&mut s, "draw_rectangle", sketch)["created"][0].clone();
    let pull = json!({ "face": face, "distance": 10 });
    let body = call(&mut s, "push_pull", pull)["created"][0].clone();
    let edge = json!({ "body": body, "size": 2, "points": [[10, 0, 10]] });
    call(&mut s, "chamfer_edges", edge);
    let volume = |s: &Session| s.doc.scene().bodies[0].mesh.volume();
    assert!((volume(&s) - 3960.0).abs() < 1e-9);
    let mesh = s.doc.scene().bodies[0].mesh.clone();
    let floor = mesh.faces.iter().find(|f| mesh.face_normal(f).z < -0.9);
    let around = json!({ "body": body, "size": 1, "faces": [floor.unwrap().id] });
    call(&mut s, "round_edges", around);
    assert!(volume(&s) < 3960.0);
    // Too much is refused, and it says so.
    let much = json!({ "body": body, "size": 19, "points": [[10, 20, 10]] });
    let e = call_tool(&mut s, "round_edges", much).unwrap_err();
    assert!(e.to_string().contains("too large"), "{e}");
}
