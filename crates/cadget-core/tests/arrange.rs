//! Planar arrangement: segments in a plane → the regions they enclose.

use cadget_core::arrange::{Arrangement, arrange};
use cadget_core::triangulate::signed_area2;
use glam::DVec2;

type Seg = [DVec2; 2];

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Seg> {
    let c = [p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
    (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect()
}

fn area(ring: &[DVec2]) -> f64 {
    signed_area2(ring) / 2.0
}

/// Each region as (outer area, [hole areas]), sorted, plus the dangling length.
fn shape(a: &Arrangement) -> (Vec<(f64, Vec<f64>)>, f64) {
    let r = |x: f64| (x * 1e6).round() / 1e6;
    let mut regions: Vec<(f64, Vec<f64>)> = a
        .regions
        .iter()
        .map(|g| {
            let mut holes: Vec<f64> = g.holes.iter().map(|h| r(area(h))).collect();
            holes.sort_by(f64::total_cmp);
            (r(area(&g.outer)), holes)
        })
        .collect();
    regions.sort_by(|a, b| a.0.total_cmp(&b.0));
    let dangling = a.dangling.iter().map(|[a, b]| a.distance(*b)).sum();
    (regions, r(dangling))
}

fn cat(parts: &[Vec<Seg>]) -> Vec<Seg> {
    parts.concat()
}

/// Name, segments, regions as (area, hole areas), total dangling length.
type Case = (&'static str, Vec<Seg>, Vec<(f64, Vec<f64>)>, f64);

#[test]
fn arrangement_table() {
    let cases: Vec<Case> = vec![
        (
            "square",
            square(0.0, 0.0, 10.0, 10.0),
            vec![(100.0, vec![])],
            0.0,
        ),
        (
            "square given clockwise",
            square(0.0, 0.0, 10.0, 10.0)
                .into_iter()
                .map(|[a, b]| [b, a])
                .collect(),
            vec![(100.0, vec![])],
            0.0,
        ),
        (
            "split through the middle",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![[p(5.0, 0.0), p(5.0, 10.0)]],
            ]),
            vec![(50.0, vec![]), (50.0, vec![])],
            0.0,
        ),
        (
            "split by a line reaching past both sides",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![[p(5.0, -5.0), p(5.0, 15.0)]],
            ]),
            vec![(50.0, vec![]), (50.0, vec![])],
            10.0,
        ),
        (
            "two crossing lines make four quarters",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![[p(5.0, 0.0), p(5.0, 10.0)], [p(0.0, 5.0), p(10.0, 5.0)]],
            ]),
            vec![(25.0, vec![]); 4],
            0.0,
        ),
        (
            "overlapping squares",
            cat(&[square(0.0, 0.0, 10.0, 10.0), square(5.0, 5.0, 15.0, 15.0)]),
            vec![(25.0, vec![]), (75.0, vec![]), (75.0, vec![])],
            0.0,
        ),
        (
            "squares sharing an edge",
            cat(&[square(0.0, 0.0, 10.0, 10.0), square(10.0, 0.0, 20.0, 10.0)]),
            vec![(100.0, vec![]), (100.0, vec![])],
            0.0,
        ),
        (
            "an island becomes a hole",
            cat(&[square(0.0, 0.0, 10.0, 10.0), square(3.0, 3.0, 7.0, 7.0)]),
            vec![(16.0, vec![]), (100.0, vec![-16.0])],
            0.0,
        ),
        (
            "nested islands",
            cat(&[
                square(0.0, 0.0, 30.0, 30.0),
                square(10.0, 10.0, 20.0, 20.0),
                square(13.0, 13.0, 17.0, 17.0),
            ]),
            vec![(16.0, vec![]), (100.0, vec![-16.0]), (900.0, vec![-100.0])],
            0.0,
        ),
        (
            "an open polyline encloses nothing",
            vec![
                [p(0.0, 0.0), p(10.0, 0.0)],
                [p(10.0, 0.0), p(10.0, 10.0)],
                [p(10.0, 10.0), p(0.0, 10.0)],
            ],
            vec![],
            30.0,
        ),
        (
            "a spike into the square stays an edge",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![[p(0.0, 5.0), p(4.0, 5.0)]],
            ]),
            vec![(100.0, vec![])],
            4.0,
        ),
        (
            "a bridge to an island stays an edge",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                square(3.0, 3.0, 7.0, 7.0),
                vec![[p(0.0, 5.0), p(3.0, 5.0)]],
            ]),
            vec![(16.0, vec![]), (100.0, vec![-16.0])],
            3.0,
        ),
        (
            "duplicate and overlapping edges count once",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![[p(0.0, 0.0), p(6.0, 0.0)], [p(4.0, 0.0), p(10.0, 0.0)]],
                vec![[p(10.0, 10.0), p(10.0, 0.0)]],
            ]),
            vec![(100.0, vec![])],
            0.0,
        ),
        (
            "endpoints within the merge tolerance close the loop",
            vec![
                [p(0.0, 0.0), p(10.0, 0.0)],
                [p(10.0, 1e-7), p(10.0, 10.0)],
                [p(10.0, 10.0), p(0.0, 10.0)],
                [p(0.0, 10.0), p(-1e-7, 0.0)],
            ],
            vec![(100.0, vec![])],
            0.0,
        ),
        (
            "a triangle crossing a square edge",
            cat(&[
                square(0.0, 0.0, 10.0, 10.0),
                vec![
                    [p(8.0, 4.0), p(14.0, 4.0)],
                    [p(14.0, 4.0), p(8.0, 8.0)],
                    [p(8.0, 8.0), p(8.0, 4.0)],
                ],
            ]),
            // The triangle (area 12) is cut at x = 10 into 20/3 inside and 16/3 outside.
            vec![(5.333333, vec![]), (6.666667, vec![]), (93.333333, vec![])],
            0.0,
        ),
    ];
    for (name, segs, regions, dangling) in cases {
        let a = arrange(&segs);
        assert_eq!(shape(&a), (regions, dangling), "{name}");
        for g in &a.regions {
            assert!(
                area(&g.outer) > 0.0,
                "{name}: outer must run counter-clockwise"
            );
            assert!(
                g.holes.iter().all(|h| area(h) < 0.0),
                "{name}: holes run clockwise"
            );
        }
    }
}

#[test]
fn split_points_are_shared_by_both_regions() {
    let a = arrange(&cat(&[
        square(0.0, 0.0, 10.0, 10.0),
        vec![[p(5.0, 0.0), p(5.0, 10.0)]],
    ]));
    for g in &a.regions {
        assert_eq!(g.outer.len(), 4);
        assert!(g.outer.contains(&p(5.0, 0.0)) && g.outer.contains(&p(5.0, 10.0)));
    }
}

proptest::proptest! {
    /// Lines drawn inside a square only split it: the net areas still add up.
    #[test]
    fn lines_inside_a_square_keep_its_area(
        lines in proptest::collection::vec(
            ((0.0..10.0f64, 0.0..10.0f64), (0.0..10.0f64, 0.0..10.0f64)),
            0..8,
        )
    ) {
        let mut segs = square(0.0, 0.0, 10.0, 10.0);
        segs.extend(lines.iter().map(|((x0, y0), (x1, y1))| [p(*x0, *y0), p(*x1, *y1)]));
        let a = arrange(&segs);
        let net: f64 = a
            .regions
            .iter()
            .map(|g| area(&g.outer) + g.holes.iter().map(|h| area(h)).sum::<f64>())
            .sum();
        proptest::prop_assert!((net - 100.0).abs() < 1e-6, "net area {net}");
    }
}
