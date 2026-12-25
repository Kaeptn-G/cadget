//! Undirected Edges of a mesh and what uses them, found by sorting.
//!
//! For meshes with millions of Edges a sorted list is several times faster
//! than a hash map of lists: one allocation, no hashing, and the uses of an
//! Edge sit next to each other.

use rayon::slice::ParallelSliceMut;

/// An undirected Edge as one sortable number: the lower vertex index in the
/// high half.
pub(crate) fn key(a: u32, b: u32) -> u64 {
    ((a.min(b) as u64) << 32) | a.max(b) as u64
}

/// The ends of an Edge `key`, lower index first.
pub(crate) fn ends(key: u64) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

/// Sorts `uses` (Edge key and whatever uses it) and yields every Edge once,
/// lower index first, with its uses in order.
pub(crate) fn by_edge<T: Copy + Ord + Send>(
    uses: &mut [(u64, T)],
) -> impl Iterator<Item = ((u32, u32), &[(u64, T)])> {
    uses.par_sort_unstable();
    uses.chunk_by(|x, y| x.0 == y.0)
        .map(|run| (ends(run[0].0), run))
}

/// The undirected Edges of a triangle mesh, each with the triangles using it.
/// The three Edges of a triangle stay the same when it is turned over, so
/// the table stays valid while triangles are reoriented.
pub(crate) struct TriEdges {
    /// (Edge key, slot) sorted by key; slot `3·t + k` is Edge `k` of triangle `t`.
    sorted: Vec<(u64, u32)>,
    /// Per slot: where its Edge's run starts in `sorted`, and its length.
    run: Vec<(u32, u32)>,
}

impl TriEdges {
    pub(crate) fn new(triangles: &[[u32; 3]]) -> Self {
        let mut sorted: Vec<(u64, u32)> = triangles
            .iter()
            .enumerate()
            .flat_map(|(t, tri)| {
                (0..3).map(move |k| (key(tri[k], tri[(k + 1) % 3]), (3 * t + k) as u32))
            })
            .collect();
        sorted.par_sort_unstable();
        let mut run = vec![(0, 0); sorted.len()];
        let mut start = 0;
        for r in sorted.chunk_by(|x, y| x.0 == y.0) {
            for &(_, slot) in r {
                run[slot as usize] = (start as u32, r.len() as u32);
            }
            start += r.len();
        }
        TriEdges { sorted, run }
    }

    /// The three Edges of triangle `t` (ends lower index first) and the
    /// triangles using each.
    pub(crate) fn of(&self, t: usize) -> impl Iterator<Item = ((u32, u32), Users<'_>)> {
        (3 * t..3 * t + 3).map(|slot| {
            let (s, n) = self.run[slot];
            let r = &self.sorted[s as usize..(s + n) as usize];
            (ends(r[0].0), Users(r))
        })
    }

    /// Every Edge once, in order, with the triangles using it.
    pub(crate) fn all(&self) -> impl Iterator<Item = ((u32, u32), Users<'_>)> {
        self.sorted
            .chunk_by(|x, y| x.0 == y.0)
            .map(|r| (ends(r[0].0), Users(r)))
    }
}

/// The triangles using one Edge.
#[derive(Clone, Copy)]
pub(crate) struct Users<'a>(&'a [(u64, u32)]);

impl Users<'_> {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The `i`-th triangle using the Edge.
    pub(crate) fn get(&self, i: usize) -> usize {
        self.0[i].1 as usize / 3
    }

    /// Which Edge of which triangle the `i`-th use is: `3·t + k`.
    pub(crate) fn slot(&self, i: usize) -> usize {
        self.0[i].1 as usize
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().map(|&(_, slot)| slot as usize / 3)
    }

    /// The other triangle of an Edge shared by exactly two.
    pub(crate) fn other(&self, t: usize) -> Option<usize> {
        (self.len() == 2).then(|| {
            if self.get(0) == t {
                self.get(1)
            } else {
                self.get(0)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_edges_list_their_users() {
        // Two triangles sharing 1–2, and a third hanging off 2–3.
        let e = TriEdges::new(&[[0, 1, 2], [2, 1, 3], [3, 4, 2]]);
        let of0: Vec<((u32, u32), Vec<usize>)> =
            e.of(0).map(|(k, u)| (k, u.iter().collect())).collect();
        assert_eq!(
            of0,
            vec![((0, 1), vec![0]), ((1, 2), vec![0, 1]), ((0, 2), vec![0])]
        );
        let shared = e.of(1).find(|(k, _)| *k == (2, 3)).unwrap().1;
        assert_eq!((shared.other(1), shared.other(2)), (Some(2), Some(1)));
        assert_eq!(e.all().count(), 7);
        let all: Vec<(u32, u32)> = e.all().map(|(k, _)| k).collect();
        assert!(all.is_sorted());
    }

    #[test]
    fn by_edge_groups_uses_of_either_direction() {
        let mut uses = vec![(key(5, 2), 'a'), (key(1, 2), 'b'), (key(2, 5), 'c')];
        let got: Vec<((u32, u32), Vec<char>)> = by_edge(&mut uses)
            .map(|(e, r)| (e, r.iter().map(|u| u.1).collect()))
            .collect();
        assert_eq!(got, vec![((1, 2), vec!['b']), ((2, 5), vec!['a', 'c'])]);
    }
}
