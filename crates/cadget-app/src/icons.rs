//! Paints the stroke icons of `cadget_render::Icon`: their SVG paths, flattened to polylines and painted with
//! egui strokes in the current colour, so they follow the theme and stay
//! sharp at any scale.

use std::collections::HashMap;
use std::sync::OnceLock;

pub use cadget_render::Icon;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};

/// Painting of the shared icons.
pub trait PaintIcon {
    /// The icon as polylines on the 24 × 24 grid.
    fn polylines(self) -> &'static [Polyline];
    /// Paints the icon into `rect` (scaled from the 24 × 24 grid), with a
    /// stroke `weight` grid units wide.
    fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32, weight: f32);
}

impl PaintIcon for Icon {
    fn polylines(self) -> &'static [Polyline] {
        static CACHE: OnceLock<HashMap<Icon, Vec<Polyline>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| {
            Icon::ALL
                .iter()
                .map(|&i| (i, parse(i.path()).expect("icon paths are valid")))
                .collect()
        });
        &cache[&self]
    }

    fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32, weight: f32) {
        let scale = rect.width().min(rect.height()) / 24.0;
        let origin = rect.center() - Vec2::splat(12.0 * scale);
        let stroke = Stroke::new(weight * scale, color);
        for line in self.polylines() {
            let pts: Vec<Pos2> = line
                .points
                .iter()
                .map(|p| origin + Vec2::new(p[0], p[1]) * scale)
                .collect();
            if line.closed {
                painter.add(egui::Shape::closed_line(pts, stroke));
            } else {
                painter.add(egui::Shape::line(pts, stroke));
            }
        }
    }
}

/// A square button `side` points wide showing `icon` at `icon_size`, with
/// `bg` behind it (e.g. for the active tool) and a hover fill otherwise.
pub fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    side: f32,
    icon_size: f32,
    color: Color32,
    bg: Option<Color32>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = bg.or_else(|| {
            (response.hovered() && response.enabled()).then(|| ui.visuals().widgets.hovered.bg_fill)
        });
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, side * 0.2, fill);
        }
        let color = if response.enabled() {
            color
        } else {
            color.gamma_multiply(0.45)
        };
        icon.paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(icon_size)),
            color,
            1.7,
        );
    }
    response
}

/// One subpath, flattened.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
}

/// Flattens an SVG path with the commands M L H V A C Z (absolute and
/// relative) into polylines. Curves and arcs become short straight pieces.
pub fn parse(d: &str) -> Result<Vec<Polyline>, String> {
    let mut out: Vec<Polyline> = Vec::new();
    let mut tokens = Tokens::new(d);
    let mut cur = [0.0f32; 2];
    let mut start = cur;
    let mut cmd = None;
    while let Some(c) = tokens.command_or_repeat(&mut cmd)? {
        let rel = c.is_ascii_lowercase();
        let base = if rel { cur } else { [0.0, 0.0] };
        match c.to_ascii_uppercase() {
            'M' => {
                let p = tokens.point(base)?;
                out.push(Polyline {
                    points: vec![p],
                    closed: false,
                });
                cur = p;
                start = p;
                // Further pairs after a moveto are linetos.
                cmd = Some(if rel { 'l' } else { 'L' });
            }
            'L' => {
                let p = tokens.point(base)?;
                push(&mut out, cur, p);
                cur = p;
            }
            'H' => {
                let x = tokens.number()? + base[0];
                let p = [x, cur[1]];
                push(&mut out, cur, p);
                cur = p;
            }
            'V' => {
                let y = tokens.number()? + base[1];
                let p = [cur[0], y];
                push(&mut out, cur, p);
                cur = p;
            }
            'C' => {
                let c1 = tokens.point(base)?;
                let c2 = tokens.point(base)?;
                let p = tokens.point(base)?;
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    let q = [
                        w[0] * cur[0] + w[1] * c1[0] + w[2] * c2[0] + w[3] * p[0],
                        w[0] * cur[1] + w[1] * c1[1] + w[2] * c2[1] + w[3] * p[1],
                    ];
                    push(&mut out, cur, q);
                }
                cur = p;
            }
            'A' => {
                let rx = tokens.number()?;
                let ry = tokens.number()?;
                let _rotation = tokens.number()?;
                let large = tokens.number()? != 0.0;
                let sweep = tokens.number()? != 0.0;
                let p = tokens.point(base)?;
                for q in arc(cur, p, rx, ry, large, sweep) {
                    push(&mut out, cur, q);
                }
                cur = p;
            }
            'Z' => {
                if let Some(l) = out.last_mut() {
                    // A closing point on top of the first adds nothing.
                    if l.points.len() > 1 && l.points.last() == l.points.first() {
                        l.points.pop();
                    }
                    l.closed = true;
                }
                cur = start;
                cmd = None;
            }
            other => return Err(format!("unsupported path command {other}")),
        }
    }
    out.retain(|l| l.points.len() > 1);
    Ok(out)
}

/// Adds `p` to the open polyline, or starts one at `cur` after a closed one.
fn push(out: &mut Vec<Polyline>, cur: [f32; 2], p: [f32; 2]) {
    match out.last_mut() {
        Some(l) if !l.closed => l.points.push(p),
        _ => out.push(Polyline {
            points: vec![cur, p],
            closed: false,
        }),
    }
}

/// Points along an elliptical arc (no rotation) from `a` to `b`, ending at `b`.
fn arc(a: [f32; 2], b: [f32; 2], rx: f32, ry: f32, large: bool, sweep: bool) -> Vec<[f32; 2]> {
    // SVG's endpoint to centre conversion (implementation notes, F.6.5),
    // with the x-axis rotation left out: no icon uses it.
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || a == b {
        return vec![b];
    }
    let (x1, y1) = ((a[0] - b[0]) / 2.0, (a[1] - b[1]) / 2.0);
    let lambda = (x1 / rx).powi(2) + (y1 / ry).powi(2);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cx1 + (a[0] + b[0]) / 2.0, cy1 + (a[1] + b[1]) / 2.0);
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let t1 = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - t1;
    let tau = std::f32::consts::TAU;
    if sweep && dt < 0.0 {
        dt += tau;
    } else if !sweep && dt > 0.0 {
        dt -= tau;
    }
    let n = ((dt.abs() / tau) * 48.0).ceil().max(2.0) as usize;
    (1..=n)
        .map(|i| {
            if i == n {
                return b;
            }
            let t = t1 + dt * i as f32 / n as f32;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        })
        .collect()
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Tokens<'a> {
    fn new(s: &'a str) -> Self {
        Tokens {
            s: s.as_bytes(),
            i: 0,
        }
    }

    fn skip(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',')
        {
            self.i += 1;
        }
    }

    /// The next command letter, or `last` again if a number follows.
    fn command_or_repeat(&mut self, last: &mut Option<char>) -> Result<Option<char>, String> {
        self.skip();
        let Some(&c) = self.s.get(self.i) else {
            return Ok(None);
        };
        if c.is_ascii_alphabetic() {
            self.i += 1;
            *last = Some(c as char);
            return Ok(Some(c as char));
        }
        last.map(Some)
            .ok_or_else(|| format!("number without a command at {}", self.i))
    }

    fn number(&mut self) -> Result<f32, String> {
        self.skip();
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        while matches!(self.s.get(self.i), Some(c) if c.is_ascii_digit() || *c == b'.') {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| format!("expected a number at {start}"))
    }

    fn point(&mut self, base: [f32; 2]) -> Result<[f32; 2], String> {
        Ok([self.number()? + base[0], self.number()? + base[1]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn lines_and_relative_steps_make_closed_and_open_polylines() {
        let p = parse("M4 6 h16 v12 h-16 Z M12 15 V3").unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0].points,
            vec![[4.0, 6.0], [20.0, 6.0], [20.0, 18.0], [4.0, 18.0]]
        );
        assert!(p[0].closed);
        assert_eq!(p[1].points, vec![[12.0, 15.0], [12.0, 3.0]]);
        assert!(!p[1].closed);
    }

    #[test]
    fn a_full_circle_from_two_arcs_stays_on_its_radius_and_closes() {
        let p = parse("M4 12 a8 8 0 1 0 16 0 a8 8 0 1 0 -16 0").unwrap();
        assert_eq!(p.len(), 1);
        let pts = &p[0].points;
        assert!(pts.len() > 40);
        for q in pts {
            let r = ((q[0] - 12.0).powi(2) + (q[1] - 12.0).powi(2)).sqrt();
            assert!((r - 8.0).abs() < 1e-3, "{q:?} is {r} from the centre");
        }
        assert!(near(*pts.last().unwrap(), [4.0, 12.0]));
        // Sweep flag 0 from the left point goes through the bottom (+y) first.
        assert!(pts[pts.len() / 4][1] > 12.0);
    }

    #[test]
    fn a_quarter_arc_turns_the_short_way_unless_large_is_set() {
        let short = parse("M0 0 A10 10 0 0 1 10 10").unwrap();
        let long = parse("M0 0 A10 10 0 1 1 10 10").unwrap();
        let len = |p: &Vec<Polyline>| p[0].points.len();
        assert!(len(&long) > 2 * len(&short));
        assert!(near(*short[0].points.last().unwrap(), [10.0, 10.0]));
        assert!(near(*long[0].points.last().unwrap(), [10.0, 10.0]));
    }

    #[test]
    fn cubic_curves_end_at_their_end_point() {
        let p = parse("M2 12 C5 6 8.5 5 12 5").unwrap();
        assert!(near(*p[0].points.last().unwrap(), [12.0, 5.0]));
        assert!(p[0].points.len() > 10);
    }

    #[test]
    fn every_icon_parses_and_stays_on_the_grid() {
        for icon in Icon::ALL {
            let lines = icon.polylines();
            assert!(!lines.is_empty(), "{icon:?}");
            for q in lines.iter().flat_map(|l| &l.points) {
                assert!(
                    (0.0..=24.0).contains(&q[0]) && (0.0..=24.0).contains(&q[1]),
                    "{icon:?} {q:?}"
                );
            }
        }
    }

    #[test]
    fn bad_paths_are_errors() {
        assert!(parse("M0 0 Q1 1 2 2").is_err());
        assert!(parse("3 4").is_err());
        assert!(parse("M0").is_err());
    }
}
