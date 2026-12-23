//! Command replay: each tests/replay/*.json is a list of Commands; the
//! resulting scene summary is snapshot-tested. The same JSON shape is what
//! agents send, so these double as agent-API tests.

use cadget_core::{Command, Document};

#[test]
fn replay_fixtures() {
    insta::glob!("replay/*.json", |path| {
        let cmds: Vec<Command> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut doc = Document::new();
        for (i, c) in cmds.iter().enumerate() {
            doc.execute(c)
                .unwrap_or_else(|e| panic!("step {i} ({}) failed: {e}", c.name()));
        }
        insta::assert_json_snapshot!(doc.scene().summary());
    });
}
