//! A 3x5 pixel font for labels on preview sheets.

use oxel_render::Image;

/// Glyphs as five rows of three cells; `#` is ink.
const GLYPHS: &[(char, [&str; 5])] = &[
    ('A', [".#.", "#.#", "###", "#.#", "#.#"]),
    ('B', ["##.", "#.#", "##.", "#.#", "##."]),
    ('C', [".##", "#..", "#..", "#..", ".##"]),
    ('D', ["##.", "#.#", "#.#", "#.#", "##."]),
    ('E', ["###", "#..", "##.", "#..", "###"]),
    ('F', ["###", "#..", "##.", "#..", "#.."]),
    ('G', [".##", "#..", "#.#", "#.#", ".##"]),
    ('H', ["#.#", "#.#", "###", "#.#", "#.#"]),
    ('I', ["###", ".#.", ".#.", ".#.", "###"]),
    ('J', ["..#", "..#", "..#", "#.#", ".#."]),
    ('K', ["#.#", "#.#", "##.", "#.#", "#.#"]),
    ('L', ["#..", "#..", "#..", "#..", "###"]),
    ('M', ["#.#", "###", "###", "#.#", "#.#"]),
    ('N', ["##.", "#.#", "#.#", "#.#", "#.#"]),
    ('O', [".#.", "#.#", "#.#", "#.#", ".#."]),
    ('P', ["##.", "#.#", "##.", "#..", "#.."]),
    ('Q', [".#.", "#.#", "#.#", "##.", ".##"]),
    ('R', ["##.", "#.#", "##.", "#.#", "#.#"]),
    ('S', [".##", "#..", ".#.", "..#", "##."]),
    ('T', ["###", ".#.", ".#.", ".#.", ".#."]),
    ('U', ["#.#", "#.#", "#.#", "#.#", "###"]),
    ('V', ["#.#", "#.#", "#.#", "#.#", ".#."]),
    ('W', ["#.#", "#.#", "###", "###", "#.#"]),
    ('X', ["#.#", "#.#", ".#.", "#.#", "#.#"]),
    ('Y', ["#.#", "#.#", ".#.", ".#.", ".#."]),
    ('Z', ["###", "..#", ".#.", "#..", "###"]),
    ('0', [".#.", "#.#", "#.#", "#.#", ".#."]),
    ('1', [".#.", "##.", ".#.", ".#.", "###"]),
    ('2', ["##.", "..#", ".#.", "#..", "###"]),
    ('3', ["##.", "..#", ".#.", "..#", "##."]),
    ('4', ["#.#", "#.#", "###", "..#", "..#"]),
    ('5', ["###", "#..", "##.", "..#", "##."]),
    ('6', [".##", "#..", "##.", "#.#", ".#."]),
    ('7', ["###", "..#", ".#.", ".#.", ".#."]),
    ('8', [".#.", "#.#", ".#.", "#.#", ".#."]),
    ('9', [".#.", "#.#", ".##", "..#", "##."]),
    (' ', ["...", "...", "...", "...", "..."]),
    ('.', ["...", "...", "...", "...", ".#."]),
    (':', ["...", ".#.", "...", ".#.", "..."]),
    ('-', ["...", "...", "###", "...", "..."]),
    ('_', ["...", "...", "...", "...", "###"]),
    ('/', ["..#", "..#", ".#.", "#..", "#.."]),
    ('<', ["..#", ".#.", "#..", ".#.", "..#"]),
    ('>', ["#..", ".#.", "..#", ".#.", "#.."]),
    ('(', [".#.", "#..", "#..", "#..", ".#."]),
    (')', [".#.", "..#", "..#", "..#", ".#."]),
    ('?', ["##.", "..#", ".#.", "...", ".#."]),
];

/// Width of a character cell, including one column of spacing.
pub const ADVANCE: u32 = 4;
/// Height of a line, including one row of spacing.
pub const LINE: u32 = 6;

/// Draws `text` (upper-cased; unknown characters as `?`) at `(x, y)` in
/// `color`, each font pixel `scale` image pixels. Clips at the image edge.
pub fn draw(img: &mut Image, x: u32, y: u32, scale: u32, color: [u8; 4], text: &str) {
    for (i, ch) in (0u32..).zip(text.chars()) {
        let ch = ch.to_ascii_uppercase();
        let rows = GLYPHS
            .iter()
            .find(|(c, _)| *c == ch)
            .or_else(|| GLYPHS.iter().find(|(c, _)| *c == '?'))
            .map(|(_, r)| r)
            .expect("the font has '?'");
        for (gy, row) in (0u32..).zip(rows) {
            for (gx, cell) in (0u32..).zip(row.chars()) {
                if cell != '#' {
                    continue;
                }
                for sy in 0..scale {
                    for sx in 0..scale {
                        let px = x + (i * ADVANCE + gx) * scale + sx;
                        let py = y + gy * scale + sy;
                        if px < img.width && py < img.height {
                            img.set(px, py, color);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_are_three_by_five_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for (c, rows) in GLYPHS {
            assert!(seen.insert(*c), "{c:?} twice");
            for row in rows {
                assert_eq!(row.len(), 3, "{c:?}");
                assert!(row.chars().all(|ch| ch == '#' || ch == '.'), "{c:?}");
            }
        }
    }

    #[test]
    fn draws_ink_where_the_glyph_says() {
        let mut img = Image::new(8, 6, [0, 0, 0, 255]);
        draw(&mut img, 0, 0, 1, [255; 4], "L1");
        // L: left column and bottom row.
        assert_eq!(img.get(0, 0), [255; 4]);
        assert_eq!(img.get(1, 0), [0, 0, 0, 255]);
        assert_eq!(img.get(2, 4), [255; 4]);
        // 1 starts at column 4: its top middle cell.
        assert_eq!(img.get(5, 0), [255; 4]);
    }
}
