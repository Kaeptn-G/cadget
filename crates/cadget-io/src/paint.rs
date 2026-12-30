//! What slicers write for a triangle painted with the brush: a tree of ever
//! smaller triangles, each with the number of a filament.

/// The filament that covers most of a triangle painted as `code` says, 0 for
/// what is not painted; and whether there are others. `None` if `code` makes
/// no sense.
///
/// The hexadecimal digits are read from the last to the first. The low two
/// bits of one say into how many triangles it is divided, less one; those
/// follow, the last one first. If it is whole, the high two bits are the
/// filament, or 3 if that is 3 or more: then the next digits add to it, on
/// and on while they are 15.
pub fn main_filament(code: &str) -> Option<(usize, bool)> {
    let mut digits = code.bytes().rev().map(|b| (b as char).to_digit(16));
    // How much each filament covers.
    let mut cover: Vec<(usize, f64)> = Vec::new();
    // What is left to read: the part of the whole triangle.
    let mut left = vec![1.0];
    while let Some(part) = left.pop() {
        let digit = digits.next()??;
        match digit & 3 {
            0 => {
                let mut filament = (digit >> 2) as usize;
                while filament >= 3 {
                    let more = digits.next()??;
                    filament += more as usize;
                    if more != 15 {
                        break;
                    }
                }
                match cover.iter_mut().find(|(f, _)| *f == filament) {
                    Some((_, sum)) => *sum += part,
                    None => cover.push((filament, part)),
                }
            }
            // Popped from the end, so the last triangle comes first.
            1 => left.extend([part / 2.0; 2]),
            2 => left.extend([part / 4.0, part / 4.0, part / 2.0]),
            _ => left.extend([part / 4.0; 4]),
        }
    }
    let most = cover.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((most.0, cover.len() > 1))
}

#[cfg(test)]
mod tests {
    use super::main_filament;

    #[test]
    fn whole_triangles_name_their_filament() {
        for (code, filament) in [
            ("4", 1),
            ("8", 2),
            ("0C", 3),
            ("1C", 4),
            ("EC", 17),
            ("0FC", 18),
        ] {
            assert_eq!(main_filament(code), Some((filament, false)), "{code}");
        }
    }

    #[test]
    fn of_a_divided_triangle_the_largest_part_counts() {
        // Four quarters: three of filament 2, one of 1.
        assert_eq!(main_filament("88843"), Some((2, true)));
        // Three parts; the first one read is the last, which is half of it.
        assert_eq!(main_filament("4882"), Some((2, true)));
        assert_eq!(main_filament("4442"), Some((1, false)));
        // One of two halves is divided once more.
        assert_eq!(main_filament("84811"), Some((2, true)));
        // From a real file.
        assert_eq!(main_filament("88498416"), Some((2, true)));
    }

    #[test]
    fn nonsense_is_not_read() {
        for code in ["", "C", "3", "x", "FFFFC"] {
            assert_eq!(main_filament(code), None, "{code}");
        }
    }
}
