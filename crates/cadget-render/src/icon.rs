//! The icons and the toolbar as data, shared by the app, which paints them,
//! and the documentation, which shows them.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Select,
    Line,
    Rectangle,
    Circle,
    Sphere,
    Thread,
    PushPull,
    Edges,
    Move,
    Rotate,
    Scale,
    Tape,
    Boolean,
    Drop,
    LayFlat,
    Section,
    Color,
    Templates,
    Group,
    Body,
    Eye,
    Snap,
    Touchpad,
    Chevron,
    Menu,
    Undo,
    Redo,
    Agent,
    Check,
    Warning,
    Sun,
    Moon,
}

impl Icon {
    pub const ALL: [Icon; 32] = [
        Icon::Select,
        Icon::Line,
        Icon::Rectangle,
        Icon::Circle,
        Icon::Sphere,
        Icon::Thread,
        Icon::PushPull,
        Icon::Edges,
        Icon::Move,
        Icon::Rotate,
        Icon::Scale,
        Icon::Tape,
        Icon::Boolean,
        Icon::Drop,
        Icon::LayFlat,
        Icon::Section,
        Icon::Color,
        Icon::Templates,
        Icon::Group,
        Icon::Body,
        Icon::Eye,
        Icon::Snap,
        Icon::Touchpad,
        Icon::Chevron,
        Icon::Menu,
        Icon::Undo,
        Icon::Redo,
        Icon::Agent,
        Icon::Check,
        Icon::Warning,
        Icon::Sun,
        Icon::Moon,
    ];

    /// An SVG path on a 24 × 24 grid, to be stroked, not filled.
    pub fn path(self) -> &'static str {
        match self {
            Icon::Select => "M6 3 L6 19 L10 15 L13 21 L15.5 20 L12.5 14 L18 14 Z",
            Icon::Line => {
                "M6 18 L18 6 M3.4 19 a1.6 1.6 0 1 0 3.2 0 a1.6 1.6 0 1 0 -3.2 0 \
                 M17.4 5 a1.6 1.6 0 1 0 3.2 0 a1.6 1.6 0 1 0 -3.2 0"
            }
            Icon::Rectangle => "M4 6 h16 v12 h-16 Z",
            Icon::Circle => "M4 12 a8 8 0 1 0 16 0 a8 8 0 1 0 -16 0",
            Icon::Sphere => {
                "M4 12 a8 8 0 1 0 16 0 a8 8 0 1 0 -16 0 M4 12 a8 3 0 0 0 16 0 \
                 M12 4 a3 8 0 0 0 0 16"
            }
            Icon::Thread => {
                "M9 3 H15 L17 5 L15 7.5 L17 10 L15 12.5 L17 15 L15 17.5 V21 H9 V20.5 L7 18 \
                 L9 15.5 L7 13 L9 10.5 L7 8 L9 5.5 Z M7 8 L17 5 M7 13 L17 10 M7 18 L17 15"
            }
            Icon::PushPull => "M4 15 L12 19 L20 15 L12 11 Z M12 15 V3 M8.5 6.5 L12 3 L15.5 6.5",
            // A square with a round corner, and where the corner was.
            Icon::Edges => {
                "M4 4 H11 A9 9 0 0 1 20 13 V20 H4 Z M15 4 h1.2 M18.8 4 H20 V5.2 M20 8 v1.2"
            }
            Icon::Move => {
                "M12 3 V21 M3 12 H21 M9 6 L12 3 L15 6 M9 18 L12 21 L15 18 \
                 M6 9 L3 12 L6 15 M18 9 L21 12 L18 15"
            }
            Icon::Rotate => "M19.5 12 A7.5 7.5 0 1 1 16.8 6.2 M17.5 2.5 V6.8 H13.2",
            Icon::Scale => "M4 11 h9 v9 h-9 Z M12 12 L20 4 M14.5 4 H20 V9.5",
            Icon::Tape => {
                "M3 9 a4 4 0 0 1 4 -4 h5 a4 4 0 0 1 4 4 v6 a4 4 0 0 1 -4 4 H7 \
                 a4 4 0 0 1 -4 -4 Z M7.0 12 a2.5 2.5 0 1 0 5.0 0 a2.5 2.5 0 1 0 -5.0 0 \
                 M16 16 H21 V13"
            }
            Icon::Boolean => "M3 3 h12 v12 h-12 Z M9 9 h12 v12 h-12 Z",
            Icon::Drop => "M12 3 V15 M7.5 10.5 L12 15 L16.5 10.5 M4 20 H20",
            Icon::LayFlat => {
                "M10 19 L16 13 L10 7 L4 13 Z M12.3 6.2 A13 13 0 0 1 21.3 12.5 \
                 M21.5 9.5 L21.3 12.5 L18.5 11.2 M2 19 H22"
            }
            // A square halved by a line, the hidden half dotted.
            Icon::Section => {
                "M4 13 V20.5 H20 V13 Z M3.4 3.5 h1.2 M8.73 3.5 h1.2 M14.07 3.5 h1.2 \
                 M19.4 3.5 h1.2 M3.4 8.2 h1.2 M19.4 8.2 h1.2"
            }
            // A painter's palette with three colors on it.
            Icon::Color => {
                "M12 3.5 A8.5 8.5 0 0 0 12 20.5 C13.6 20.5 14.2 19.2 13.6 18 \
                 C12.8 16.4 13.8 15 15.5 15 H17.5 A3 3 0 0 0 20.5 12 \
                 C20.5 7 16.7 3.5 12 3.5 Z M7 12.5 h1.2 M9 8 h1.2 M14 7.6 h1.2"
            }
            // A hexagon, a slot, a rounded rectangle and a drop.
            Icon::Templates => {
                "M4.8 3.5 H9.2 L11.4 7.3 L9.2 11 H4.8 L2.6 7.3 Z \
                 M16 3.5 a2 2 0 0 1 4 0 V9 a2 2 0 0 1 -4 0 Z \
                 M5 14 H9 a2 2 0 0 1 2 2 V19 a2 2 0 0 1 -2 2 H5 a2 2 0 0 1 -2 -2 V16 a2 2 0 0 1 2 -2 Z \
                 M18 13 L20.5 15.8 a3.4 3.4 0 1 1 -5 0 Z"
            }
            Icon::Group => {
                "M3 7 a2 2 0 0 1 2 -2 h4 l2 2 h8 a2 2 0 0 1 2 2 v8 a2 2 0 0 1 -2 2 H5 \
                 a2 2 0 0 1 -2 -2 Z"
            }
            Icon::Body => {
                "M12 3 L20 7.5 V16.5 L12 21 L4 16.5 V7.5 Z M4 7.5 L12 12 L20 7.5 M12 12 V21"
            }
            Icon::Eye => {
                "M2 12 C5 6 8.5 5 12 5 C15.5 5 19 6 22 12 C19 18 15.5 19 12 19 \
                 C8.5 19 5 18 2 12 Z M9 12 a3 3 0 1 0 6 0 a3 3 0 1 0 -6 0"
            }
            Icon::Snap => {
                "M6 4 V12 a6 6 0 0 0 12 0 V4 h-4 v8 a2 2 0 0 1 -4 0 V4 Z M6 8 h4 M14 8 h4"
            }
            Icon::Touchpad => {
                "M5 5 H19 a2 2 0 0 1 2 2 V17 a2 2 0 0 1 -2 2 H5 a2 2 0 0 1 -2 -2 V7 a2 2 0 0 1 2 -2 Z M3 14.5 H21 M12 14.5 V19"
            }
            Icon::Chevron => "M7 10 L12 15 L17 10",
            Icon::Menu => "M4 7 H20 M4 12 H20 M4 17 H20",
            Icon::Undo => "M9 14 L4 9 L9 4 M4 9 H14 a5 5 0 0 1 0 10 H11",
            Icon::Redo => "M15 14 L20 9 L15 4 M20 9 H10 a5 5 0 0 0 0 10 H13",
            Icon::Agent => "M9 3 V8 M15 3 V8 M6 8 H18 V11 a6 6 0 0 1 -12 0 Z M12 17 V21",
            Icon::Check => "M5 12.5 L10 17 L19 7",
            Icon::Warning => "M12 4 L21 19 H3 Z M12 10 V14 M12 16.8 V17",
            Icon::Sun => {
                "M8 12 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0 M12 2.5 V4.5 M12 19.5 V21.5 \
                 M2.5 12 H4.5 M19.5 12 H21.5 M5.3 5.3 L6.7 6.7 M17.3 17.3 L18.7 18.7 \
                 M5.3 18.7 L6.7 17.3 M17.3 6.7 L18.7 5.3"
            }
            Icon::Moon => "M20 14.5 A8.5 8.5 0 1 1 9.5 4 A6.8 6.8 0 0 0 20 14.5 Z",
        }
    }
}

/// A tool as the toolbar shows it.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub icon: Icon,
    pub name: &'static str,
    pub key: &'static str,
    /// Whether a divider comes before it.
    pub divide: bool,
}

const fn tool(icon: Icon, name: &'static str, key: &'static str, divide: bool) -> Tool {
    Tool {
        icon,
        name,
        key,
        divide,
    }
}

/// The tools in toolbar order.
pub const TOOLS: [Tool; 18] = [
    tool(Icon::Select, "Select", "Space", false),
    tool(Icon::Line, "Line", "L", true),
    tool(Icon::Rectangle, "Rectangle", "R", false),
    tool(Icon::Circle, "Circle", "C", false),
    tool(Icon::Sphere, "Sphere", "K", false),
    tool(Icon::Thread, "Thread", "H", false),
    tool(Icon::PushPull, "Push/Pull", "P", true),
    tool(Icon::Edges, "Edges", "U", false),
    tool(Icon::Move, "Move", "M", false),
    tool(Icon::Rotate, "Rotate", "Q", false),
    tool(Icon::Scale, "Scale", "S", false),
    tool(Icon::Drop, "Drop", "G", false),
    tool(Icon::LayFlat, "Lay flat", "D", false),
    tool(Icon::Tape, "Tape measure", "T", true),
    tool(Icon::Boolean, "Boolean", "B", false),
    tool(Icon::Section, "Section", "X", false),
    tool(Icon::Color, "Color", "I", false),
    tool(Icon::Templates, "Templates", "E", true),
];
