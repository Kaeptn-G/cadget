//! The actions of the app and the keys that start them. The table of
//! [`Action`]s holds the default keys; what the user changed is kept in
//! `hotkeys.json` in the config directory.

use std::io::Write;
use std::path::{Path, PathBuf};

use cadget_render::{Icon, TOOLS, Tool};
use eframe::egui::{Key, Modifiers};
use serde_json::{Map, Value};

use crate::lang::{message, tr, translate};

/// The groups of the window that lists the actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Tools,
    View,
    File,
    Edit,
    Help,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Tools,
        Group::View,
        Group::File,
        Group::Edit,
        Group::Help,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Tools => "Tools",
            Group::View => "View",
            Group::File => "File",
            Group::Edit => "Edit",
            Group::Help => "Help",
        }
    }

    /// Its name in the language of the window.
    pub fn title(self) -> &'static str {
        translate(self.name())
    }
}

struct Info {
    action: Action,
    /// Names it in `hotkeys.json` and in hints ([`Hotkeys::fill`]).
    id: &'static str,
    name: &'static str,
    group: Group,
    /// The default keys, the one to show first; none is fine.
    keys: &'static [&'static str],
}

macro_rules! actions {
    ($($group:ident { $($action:ident $id:literal, $name:expr, [$($key:expr),*];)* })*) => {
        /// Something a key can start. What each does is in `CadgetApp::act`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Action {
            $($($action,)*)*
        }

        const TABLE: &[Info] = &[
            $($(Info {
                action: Action::$action,
                id: $id,
                name: $name,
                group: Group::$group,
                keys: &[$($key),*],
            },)*)*
        ];
    };
}

// To add an action, add a line here and say in `CadgetApp::act` what it does.
actions! {
    Tools {
        Select "select", of(Icon::Select).name, [of(Icon::Select).key];
        Line "line", of(Icon::Line).name, [of(Icon::Line).key];
        Rectangle "rectangle", of(Icon::Rectangle).name, [of(Icon::Rectangle).key];
        Circle "circle", of(Icon::Circle).name, [of(Icon::Circle).key];
        Sphere "sphere", of(Icon::Sphere).name, [of(Icon::Sphere).key];
        Thread "thread", of(Icon::Thread).name, [of(Icon::Thread).key];
        PushPull "push_pull", of(Icon::PushPull).name, [of(Icon::PushPull).key];
        Edges "edges", of(Icon::Edges).name, [of(Icon::Edges).key];
        Move "move", of(Icon::Move).name, [of(Icon::Move).key];
        Rotate "rotate", of(Icon::Rotate).name, [of(Icon::Rotate).key];
        Scale "scale", of(Icon::Scale).name, [of(Icon::Scale).key];
        Drop "drop", of(Icon::Drop).name, [of(Icon::Drop).key];
        LayFlat "lay_flat", of(Icon::LayFlat).name, [of(Icon::LayFlat).key];
        Tape "tape", of(Icon::Tape).name, [of(Icon::Tape).key];
        Boolean "boolean", of(Icon::Boolean).name, [of(Icon::Boolean).key];
        Section "section", of(Icon::Section).name, [of(Icon::Section).key];
        Color "color", of(Icon::Color).name, [of(Icon::Color).key];
        SectionFlip "section_flip", "Section: show the other side", [];
        SectionCut "section_cut", "Section: cut", [];
        Templates "templates", of(Icon::Templates).name, [of(Icon::Templates).key];
        Origin "origin", "Next point at the origin", ["O"];
    }
    View {
        Front "view_front", "Front", ["1"];
        Back "view_back", "Back", ["2"];
        Left "view_left", "Left", ["3"];
        Right "view_right", "Right", ["4"];
        Top "view_top", "Top", ["5"];
        Bottom "view_bottom", "Bottom", ["6"];
        Iso "view_iso", "Iso", ["7"];
        Orthographic "orthographic", "Orthographic", ["0"];
        ZoomAll "zoom_all", "Zoom to all", ["F"];
        Transparent "transparent", "Transparent bodies", ["V"];
        Snap "snap", "Auto-snap", ["Shift+S"];
        Touchpad "touchpad", "Touchpad", [];
        Theme "theme", "Next theme", [];
    }
    File {
        New "new", "New", ["Ctrl+N"];
        Open "open", "Open…", ["Ctrl+O"];
        Save "save", "Save", ["Ctrl+S"];
        SaveAs "save_as", "Save as…", ["Ctrl+Shift+S"];
        Import "import_stl", "Import…", ["Ctrl+I"];
        Export "export", "Export…", ["Ctrl+E"];
        Quit "quit", "Quit", ["Ctrl+Q"];
    }
    Edit {
        Undo "undo", "Undo", ["Ctrl+Z"];
        Redo "redo", "Redo", ["Ctrl+Shift+Z", "Ctrl+Y"];
        SelectAll "select_all", "Select all", ["Ctrl+A"];
        Delete "delete", "Delete", ["Delete"];
        Group "group", "Group", ["Ctrl+G"];
        Ungroup "ungroup", "Ungroup", ["Ctrl+Shift+G"];
        Separate "separate", "Separate into parts", [];
        SaveTemplate "save_template", "Save as template…", [];
        TemplateFolder "template_folder", "Open the template folder", [];
        DeleteGuides "delete_guides", "Delete all guides", [];
        Hotkeys "hotkeys", "Hotkeys…", [];
    }
    Help {
        FindCommand "find_command", "Find a command…", ["Ctrl+F"];
        CheckUpdates "check_updates", "Check for updates…", [];
        LookForUpdates "look_for_updates", "Look for updates daily", [];
    }
}

/// The toolbar's entry with `icon`, which has the tool's name and default key.
const fn of(icon: Icon) -> Tool {
    let mut i = 0;
    while TOOLS[i].icon as usize != icon as usize {
        i += 1;
    }
    TOOLS[i]
}

impl Action {
    /// Every action, in the order of the table.
    pub fn all() -> impl Iterator<Item = Action> {
        TABLE.iter().map(|i| i.action)
    }

    fn info(self) -> &'static Info {
        &TABLE[self as usize]
    }

    pub fn id(self) -> &'static str {
        self.info().id
    }

    pub fn name(self) -> &'static str {
        self.info().name
    }

    /// Its name in the language of the window.
    pub fn title(self) -> &'static str {
        translate(self.name())
    }

    pub fn group(self) -> Group {
        self.info().group
    }

    fn by_id(id: &str) -> Option<Action> {
        TABLE.iter().find(|i| i.id == id).map(|i| i.action)
    }

    fn defaults(self) -> Vec<Hotkey> {
        let parse = |k: &&str| Hotkey::parse(k).expect("the default keys are keys");
        self.info().keys.iter().map(parse).collect()
    }

    /// Whether it only runs while no operation is in progress.
    pub fn waits(self) -> bool {
        use Action::*;
        matches!(
            self,
            Front
                | Back
                | Left
                | Right
                | Top
                | Bottom
                | Iso
                | Orthographic
                | ZoomAll
                | Drop
                | Delete
        )
    }

    /// Whether it runs again and again while its key is held down.
    pub fn repeats(self) -> bool {
        matches!(self, Action::Undo | Action::Redo)
    }
}

/// Punctuation as it is shown and written. Which of these need Shift differs
/// between keyboards, so with them Shift does not count.
const PUNCTUATION: [(Key, &str); 17] = [
    (Key::Colon, ":"),
    (Key::Comma, ","),
    (Key::Minus, "-"),
    (Key::Period, "."),
    (Key::Plus, "+"),
    (Key::Equals, "="),
    (Key::Semicolon, ";"),
    (Key::OpenBracket, "["),
    (Key::CloseBracket, "]"),
    (Key::OpenCurlyBracket, "{"),
    (Key::CloseCurlyBracket, "}"),
    (Key::Backtick, "`"),
    (Key::Backslash, "\\"),
    (Key::Slash, "/"),
    (Key::Pipe, "|"),
    (Key::Questionmark, "?"),
    (Key::Exclamationmark, "!"),
];

/// A key with the modifiers held for it, such as `Ctrl+Shift+S`. It is the
/// key as labelled on the user's keyboard, not its place. Ctrl is Cmd on a Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: Key,
}

impl Hotkey {
    /// `None` for what no hotkey can be: Ctrl on a Mac.
    pub fn new(key: Key, m: Modifiers) -> Option<Self> {
        (m.command || !m.ctrl).then_some(Hotkey {
            ctrl: m.command,
            alt: m.alt,
            shift: m.shift && !PUNCTUATION.iter().any(|(k, _)| *k == key),
            key,
        })
    }

    /// Reads `Ctrl+Shift+S`, however it is capitalized.
    pub fn parse(text: &str) -> Option<Self> {
        let mut m = Modifiers::NONE;
        let mut rest = text.trim();
        // A `+` at the end is the key.
        while let Some((name, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty())
        {
            match name.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "cmd" => m.command = true,
                "shift" => m.shift = true,
                "alt" => m.alt = true,
                _ => return None,
            }
            rest = after.trim();
        }
        let key = Key::from_name(rest).or_else(|| {
            let same = |k: &&Key| k.name().eq_ignore_ascii_case(rest);
            Key::ALL.iter().find(same).copied()
        })?;
        Hotkey::new(key, m).filter(|_| !is_modifier(key))
    }

    /// Why the user cannot have it, if so.
    pub fn refused(self) -> Option<&'static str> {
        let Hotkey {
            ctrl,
            alt,
            shift,
            key,
        } = self;
        match key {
            Key::Escape => Some(tr!("Esc is fixed: it stops what you are doing")),
            Key::Enter => Some(tr!("Enter is fixed: it takes the typed values")),
            Key::Backspace => Some(tr!(
                "Backspace is fixed: it takes back what you type, or deletes"
            )),
            Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight => {
                Some(tr!("the arrow keys are fixed: they lock an axis"))
            }
            Key::Tab if !ctrl && !alt => Some(tr!("Tab is fixed: it goes to the next button")),
            Key::C | Key::V | Key::X if ctrl && !alt && !shift => Some(tr!(
                "Ctrl+C, Ctrl+V and Ctrl+X are fixed: they copy and paste"
            )),
            Key::Copy | Key::Cut | Key::Paste => {
                Some(tr!("this key is fixed: it copies or pastes"))
            }
            // Windows sends them as Ctrl+X, Ctrl+V and Ctrl+C.
            Key::Delete | Key::Insert if shift => Some(tr!("Windows uses it to cut or paste")),
            Key::Insert if ctrl => Some(tr!("Windows uses it to copy")),
            _ => None,
        }
    }

    /// Whether it belongs to the value of an operation in progress, going by
    /// the key alone; `typing` once the value has begun.
    pub fn is_value(self, typing: bool) -> bool {
        use Key::*;
        let digit = matches!(
            self.key,
            Num0 | Num1
                | Num2
                | Num3
                | Num4
                | Num5
                | Num6
                | Num7
                | Num8
                | Num9
                | Comma
                | Period
                | Semicolon
                | Minus
        );
        let unit = matches!(self.key, M | C | I | N | Quote | Space);
        !self.ctrl && !self.alt && (digit || typing && unit)
    }
}

impl std::fmt::Display for Hotkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            f.write_str(if held { name } else { "" })?;
        }
        let sign = PUNCTUATION.iter().find(|(k, _)| *k == self.key);
        f.write_str(sign.map_or(self.key.name(), |(_, sign)| sign))
    }
}

/// Whether `text` belongs to the value of an operation in progress; its unit
/// (`25mm`, `2in`) only once the value has begun (`typing`).
pub fn is_value(text: &str, typing: bool) -> bool {
    text.chars()
        .all(|c| c.is_ascii_digit() || ".,;-".contains(c) || (typing && "mMcCiInN\" ".contains(c)))
}

/// Whether `key` is itself a modifier key.
pub fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// The keys as they are now. No two actions share one.
pub struct Hotkeys {
    /// The keys of each [`Action`], in the order of the table.
    keys: Vec<Vec<Hotkey>>,
    /// Entries of the file that say nothing to this version; they stay in it.
    other: Map<String, Value>,
    /// `hotkeys.json`; `None` keeps the keys for this run only.
    path: Option<PathBuf>,
    /// What the file held when it was last read or written.
    text: Option<String>,
    /// The file could not be read, so it is set aside before it is written.
    broken: bool,
    /// What is wrong with the file, for the user.
    pub problems: Vec<String>,
}

impl Hotkeys {
    /// The default keys with the changes in the file `path`. Whatever is
    /// wrong with it ends up in `problems`.
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut h = Hotkeys {
            keys: Action::all().map(Action::defaults).collect(),
            other: Map::new(),
            path,
            text: None,
            broken: false,
            problems: Vec::new(),
        };
        let entries = match h.path.as_deref().map_or(Ok(None), read) {
            Ok(text) => {
                h.text = text;
                let text = h.text.as_deref().unwrap_or_default();
                let text = text.trim_start_matches('\u{feff}');
                match text.trim() {
                    "" => Ok(Map::new()),
                    text => serde_json::from_str(text).map_err(|e| e.to_string()),
                }
            }
            Err(e) => Err(e.to_string()),
        };
        match entries {
            Ok(entries) => h.take(entries),
            Err(e) => {
                h.broken = true;
                h.problems = vec![tr!(
                    "cannot be read, so all keys are the default: {error}",
                    error = message(e)
                )];
            }
        }
        h
    }

    /// Applies the `entries` of the file. A key two of them name goes to the
    /// action that comes first in the table, and a key from the file wins
    /// over a default the file says nothing about.
    fn take(&mut self, entries: Map<String, Value>) {
        let mut set: Vec<Action> = Vec::new();
        for (id, value) in entries {
            match Action::by_id(&id).map(|a| (a, keys_of(&value))) {
                Some((a, Ok(keys))) => {
                    self.keys[a as usize] = keys;
                    set.push(a);
                    continue;
                }
                Some((a, Err(why))) => self.problems.push(format!("{}: {why}", a.title())),
                None => self
                    .problems
                    .push(tr!("there is no action \"{id}\"", id = id)),
            }
            self.other.insert(id, value);
        }
        let mut order: Vec<Action> = Action::all().collect();
        order.sort_by_key(|a| !set.contains(a)); // stable
        for (i, &a) in order.iter().enumerate() {
            for key in self.keys[a as usize].clone() {
                let Some(first) = order[..i].iter().find(|b| self.keys(**b).contains(&key)) else {
                    continue;
                };
                self.keys[a as usize].retain(|k| *k != key);
                let (name, first) = (a.title(), first.title());
                let problem = match self.keys(a) {
                    [] => tr!(
                        "{key} is the key of {first}, so {name} has no key",
                        key = key,
                        first = first,
                        name = name
                    ),
                    [k, ..] => tr!(
                        "{key} is the key of {first}, so {name} only has {left}",
                        key = key,
                        first = first,
                        name = name,
                        left = k
                    ),
                };
                self.problems.push(problem);
            }
        }
    }

    /// Reads the file again if someone else changed it.
    pub fn refresh(&mut self) {
        let Some(path) = &self.path else { return };
        if read(path).ok().is_none_or(|text| text != self.text) {
            *self = Hotkeys::load(self.path.take());
        }
    }

    /// Writes the changed keys.
    pub fn save(&mut self) -> std::io::Result<()> {
        let no_folder = || std::io::Error::other("no config directory");
        let path = self.path.as_deref().ok_or_else(no_folder)?;
        std::fs::create_dir_all(path.parent().ok_or_else(no_folder)?)?;
        if self.broken && path.exists() {
            let names = (1..).map(|n| path.with_extension(format!("broken-{n}.json")));
            let aside = names.into_iter().find(|p| !p.exists());
            std::fs::copy(path, aside.expect("there is no end to the names"))?;
        }
        let mut entries = self.other.clone();
        for a in Action::all().filter(|a| self.changed(*a)) {
            let mut keys: Vec<Value> = self.keys(a).iter().map(|k| k.to_string().into()).collect();
            let value = match keys.len() {
                0 => Value::Null,
                1 => keys.remove(0),
                _ => keys.into(),
            };
            entries.insert(a.id().into(), value);
        }
        let text = serde_json::to_string_pretty(&entries)? + "\n";
        cadget_io::write_file(path, |w| w.write_all(text.as_bytes()))?;
        self.text = Some(text);
        self.broken = false;
        self.problems.clear();
        Ok(())
    }

    pub fn keys(&self, action: Action) -> &[Hotkey] {
        &self.keys[action as usize]
    }

    pub fn defaults(&self, action: Action) -> Vec<Hotkey> {
        action.defaults()
    }

    /// Whether `action` has other keys than by default.
    pub fn changed(&self, action: Action) -> bool {
        self.keys(action) != action.defaults()
    }

    /// The actions besides `action` that have one of `keys`.
    pub fn holders(&self, action: Action, keys: &[Hotkey]) -> Vec<Action> {
        let has = |a: &Action| self.keys(*a).iter().any(|k| keys.contains(k));
        Action::all().filter(|a| *a != action && has(a)).collect()
    }

    /// Gives `action` the `keys` and no others, taking them from whoever has them.
    pub fn set(&mut self, action: Action, keys: Vec<Hotkey>) {
        for held in &mut self.keys {
            held.retain(|k| !keys.contains(k));
        }
        self.keys[action as usize] = keys;
        self.other.remove(action.id());
    }

    pub fn reset_all(&mut self) {
        for a in Action::all() {
            self.set(a, a.defaults());
        }
    }

    /// What `key` with the modifiers `m` starts. Shift held for something
    /// else does not keep a plain key from working.
    pub fn find(&self, key: Key, m: Modifiers) -> Option<Action> {
        let hotkey = Hotkey::new(key, m)?;
        let holder = |k: Hotkey| Action::all().find(|a| self.keys(*a).contains(&k));
        holder(hotkey).or_else(|| {
            let plain = !hotkey.ctrl && !hotkey.alt && hotkey.shift;
            holder(Hotkey {
                shift: false,
                ..hotkey
            })
            .filter(|_| plain)
        })
    }

    /// The key to show for `action`, empty if it has none.
    pub fn text(&self, action: Action) -> String {
        let key = self.keys(action).first();
        key.map(Hotkey::to_string).unwrap_or_default()
    }

    /// `name` with the key of `action`, for menus and tooltips.
    pub fn label(&self, name: &str, action: Action) -> String {
        match self.keys(action).first() {
            Some(key) => format!("{name}  {key}"),
            None => name.into(),
        }
    }

    /// Puts the keys into a hint: `{move}` becomes the key of the action
    /// with that id. What stands in `[…]` around it is left out if there is
    /// no such key. `{!move}` is the key while an operation is in progress,
    /// when digits belong to the value.
    pub fn fill(&self, hint: &str) -> String {
        let mut out = String::new();
        let mut rest = hint;
        while let Some((before, after)) = rest.split_once('[') {
            let Some((group, after)) = after.split_once(']') else {
                break;
            };
            out += &self.put_keys(before).0;
            match self.put_keys(group) {
                (_, Some(false)) => {}
                (text, Some(true)) => out += &text,
                (text, None) => out += &format!("[{text}]"),
            }
            rest = after;
        }
        out + &self.put_keys(rest).0
    }

    /// `text` with its keys, and whether all of them exist; `None` if it names none.
    fn put_keys(&self, text: &str) -> (String, Option<bool>) {
        let mut out = String::new();
        let mut all = None;
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('{') {
            out += before;
            rest = after;
            let named = after.split_once('}').and_then(|(id, after)| {
                let action = Action::by_id(id.trim_start_matches('!'))?;
                Some((action, id.starts_with('!'), after))
            });
            let Some((action, busy, after)) = named else {
                out.push('{');
                continue;
            };
            let key = self
                .keys(action)
                .iter()
                .find(|k| !busy || !k.is_value(false));
            out += &key.map(Hotkey::to_string).unwrap_or_default();
            all = Some(all.unwrap_or(true) && key.is_some());
            rest = after;
        }
        (out + rest, all)
    }
}

/// The text of the file, `None` if there is none.
fn read(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The keys an entry of the file names: one, a list or `null`.
fn keys_of(value: &Value) -> Result<Vec<Hotkey>, String> {
    let names = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(names) => names.as_slice(),
        name => std::slice::from_ref(name),
    };
    let mut keys = Vec::new();
    for name in names {
        let key = name.as_str().and_then(Hotkey::parse);
        let key = key.ok_or_else(|| tr!("{name} is not a key", name = name))?;
        if let Some(why) = key.refused() {
            return Err(why.into());
        }
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    /// The keys with `text` as the file, and its folder.
    fn with_file(text: &str) -> (Hotkeys, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hotkeys.json");
        std::fs::write(&path, text).unwrap();
        (Hotkeys::load(Some(path)), dir)
    }

    fn file(dir: &tempfile::TempDir) -> String {
        std::fs::read_to_string(dir.path().join("hotkeys.json")).unwrap()
    }

    #[test]
    fn every_key_reads_as_it_is_written() {
        for &k in Key::ALL.iter().filter(|k| !is_modifier(**k)) {
            for m in 0..8 {
                let m = Modifiers {
                    command: m & 1 > 0,
                    alt: m & 2 > 0,
                    shift: m & 4 > 0,
                    ..Modifiers::NONE
                };
                let hotkey = Hotkey::new(k, m).unwrap();
                assert_eq!(Hotkey::parse(&hotkey.to_string()), Some(hotkey));
            }
        }
    }

    #[test]
    fn keys_read_whatever_their_spelling() {
        assert_eq!(key("ctrl+shift+s").to_string(), "Ctrl+Shift+S");
        assert_eq!(
            key(" Shift + Cmd + pageup ").to_string(),
            "Ctrl+Shift+PageUp"
        );
        assert_eq!(key("Ctrl++").to_string(), "Ctrl++");
        assert_eq!(key("Ctrl+Plus"), key("Ctrl++"));
        assert_eq!(key("+").to_string(), "+");
        assert_eq!(key("Shift+/"), key("/"), "Shift is part of the sign");
        for bad in ["", "Ctrl", "Ctrl+", "Hyper+A", "Foo", "ShiftLeft", "A+B"] {
            assert_eq!(Hotkey::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_table_is_in_order_and_its_defaults_are_free() {
        for (i, a) in Action::all().enumerate() {
            assert_eq!(a as usize, i);
            assert_eq!(Action::by_id(a.id()), Some(a), "the id is used once");
            for k in a.defaults() {
                assert_eq!(k.refused(), None, "{k}");
                let holders = Hotkeys::load(None).holders(a, &[k]);
                assert!(holders.is_empty(), "{k}: {holders:?}");
            }
        }
        for t in TOOLS {
            let a = Action::all().find(|a| a.name() == t.name).unwrap();
            assert_eq!(a.defaults(), [key(t.key)]);
        }
    }

    #[test]
    fn fixed_keys_are_refused() {
        for fixed in [
            "Esc",
            "Enter",
            "Backspace",
            "Ctrl+Up",
            "Tab",
            "Shift+Tab",
            "Ctrl+C",
            "Ctrl+V",
            "Ctrl+X",
            "Shift+Delete",
        ] {
            assert!(key(fixed).refused().is_some(), "{fixed}");
        }
        for free in ["Ctrl+Tab", "Ctrl+Shift+C", "C", "F5", "Alt+X", "5"] {
            assert_eq!(key(free).refused(), None, "{free}");
        }
    }

    #[test]
    fn the_file_changes_only_what_it_names() {
        let (h, _dir) = with_file(r#"{"save": "Ctrl+Shift+W", "line": null, "redo": ["F5","F6"]}"#);
        assert_eq!(h.problems, [""; 0]);
        assert_eq!(h.text(Action::Save), "Ctrl+Shift+W");
        assert_eq!(h.text(Action::Line), "");
        assert_eq!(h.keys(Action::Redo), [key("F5"), key("F6")]);
        assert_eq!(h.text(Action::Move), "M");
        assert_eq!(h.find(Key::S, Modifiers::COMMAND), None);
    }

    #[test]
    fn a_key_named_twice_goes_to_the_first_action() {
        let (h, _dir) = with_file(r#"{"circle": "W", "rectangle": "W"}"#);
        assert_eq!(h.text(Action::Rectangle), "W");
        assert_eq!(h.text(Action::Circle), "");
        assert_eq!(
            h.problems,
            ["W is the key of Rectangle, so Circle has no key"]
        );
        // A default the file says nothing about gives way.
        let (h, _dir) = with_file(r#"{"rectangle": "L", "save": "Ctrl+Y"}"#);
        assert_eq!(h.text(Action::Rectangle), "L");
        assert_eq!(h.keys(Action::Line), []);
        assert_eq!(h.keys(Action::Redo), [key("Ctrl+Shift+Z")]);
        assert_eq!(h.problems.len(), 2);
        assert!(h.problems[1].ends_with("Redo only has Ctrl+Shift+Z"));
        // Two that swap their keys are no conflict.
        let (h, _dir) = with_file(r#"{"rectangle": "L", "line": "R"}"#);
        assert!(h.problems.is_empty());
    }

    #[test]
    fn what_the_file_says_wrong_is_reported_and_kept() {
        let (mut h, dir) = with_file(r#"{"fly": "W", "move": "Esc", "line": "Foo", "circle": 5}"#);
        assert_eq!(h.problems.len(), 4, "{:?}", h.problems);
        assert_eq!(h.text(Action::Move), "M");
        h.set(Action::Line, vec![key("W")]);
        h.save().unwrap();
        let v: Value = serde_json::from_str(&file(&dir)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"fly": "W", "move": "Esc", "line": "W", "circle": 5})
        );
    }

    #[test]
    fn a_broken_file_gives_the_defaults_and_is_set_aside_only_to_write() {
        for text in ["{\"move\": ", "[]", "5"] {
            let (mut h, dir) = with_file(text);
            assert_eq!(h.problems.len(), 1, "{text}");
            assert!(!Action::all().any(|a| h.changed(a)));
            assert_eq!(file(&dir), text);
            h.set(Action::Move, vec![key("W")]);
            h.save().unwrap();
            assert_eq!(file(&dir), "{\n  \"move\": \"W\"\n}\n");
            let aside = dir.path().join("hotkeys.broken-1.json");
            assert_eq!(std::fs::read_to_string(aside).unwrap(), text);
            h.save().unwrap();
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        }
        let (h, _dir) = with_file("\u{feff} \n");
        assert!(h.problems.is_empty() && !h.broken);
    }

    #[test]
    fn a_moved_key_leaves_the_other_action_without_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("hotkeys.json");
        let mut h = Hotkeys::load(Some(path.clone()));
        assert!(h.problems.is_empty() && !path.exists());
        assert_eq!(h.holders(Action::Line, &[key("R")]), [Action::Rectangle]);
        h.set(Action::Line, vec![key("R")]);
        h.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "{\n  \"line\": \"R\",\n  \"rectangle\": null\n}\n");
        let mut h = Hotkeys::load(Some(path.clone()));
        assert!(h.problems.is_empty());
        assert_eq!(h.find(Key::R, Modifiers::NONE), Some(Action::Line));
        assert_eq!(h.find(Key::L, Modifiers::NONE), None);
        h.set(Action::Rectangle, h.defaults(Action::Rectangle));
        assert_eq!(
            (h.text(Action::Line), h.text(Action::Rectangle)),
            ("".into(), "R".into())
        );
        h.reset_all();
        h.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}\n");
    }

    #[test]
    fn a_file_changed_meanwhile_is_read_again() {
        let (mut h, dir) = with_file("{}");
        h.set(Action::Line, vec![key("W")]);
        h.refresh();
        assert_eq!(
            h.text(Action::Line),
            "W",
            "not saved, but the file is as it was"
        );
        std::fs::write(dir.path().join("hotkeys.json"), r#"{"line": "J"}"#).unwrap();
        h.refresh();
        assert_eq!(h.text(Action::Line), "J");
    }

    #[test]
    fn shift_counts_only_where_it_makes_a_difference() {
        let h = Hotkeys::load(None);
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(h.find(Key::S, Modifiers::SHIFT), Some(Action::Snap));
        assert_eq!(h.find(Key::M, Modifiers::SHIFT), Some(Action::Move));
        assert_eq!(h.find(Key::Z, ctrl_shift), Some(Action::Redo));
        assert_eq!(h.find(Key::O, ctrl_shift), None);
        assert_eq!(h.find(Key::M, Modifiers::ALT), None);
    }

    #[test]
    fn hints_name_the_keys_as_they_are() {
        let mut h = Hotkeys::load(None);
        let hint = "click[, {!move}] or Enter[ · {scale} again] [x] {y}";
        assert_eq!(h.fill(hint), "click, M or Enter · S again [x] {y}");
        h.set(Action::Move, vec![key("5")]);
        h.set(Action::Scale, Vec::new());
        assert_eq!(h.fill(hint), "click or Enter [x] {y}");
        assert_eq!(h.fill("{move} a ["), "5 a [");
        assert_eq!(h.label("Move", Action::Move), "Move  5");
        assert_eq!(h.label("Scale", Action::Scale), "Scale");
    }
}
