//! Measured tables, read by the names of their columns.
use std::rc::Rc;

pub struct Row {
    head: Rc<Vec<String>>,
    cells: Vec<String>,
}
impl Row {
    pub fn text(&self, name: &str) -> &str {
        let at = self.head.iter().position(|h| h == name);
        at.map_or("", |i| &self.cells[i])
    }
    pub fn number(&self, name: &str) -> Option<f64> {
        self.text(name).parse().ok()
    }
    /// # Panics
    /// Where there is no number.
    pub fn need(&self, name: &str) -> f64 {
        self.number(name)
            .unwrap_or_else(|| panic!("no number in `{name}`"))
    }
}

/// Reads a CSV whose lines with `#` are notes. Quotes protect commas.
pub fn rows(text: &str) -> Vec<Row> {
    let split = |line: &str| {
        let mut cells = vec![String::new()];
        let mut quoted = false;
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => cells.push(String::new()),
                c => cells
                    .last_mut()
                    .expect("a line has at least one cell")
                    .push(c),
            }
        }
        cells
    };
    let mut lines = text.lines().filter(|l| !l.starts_with('#')).map(split);
    let head = Rc::new(lines.next().expect("a header"));
    lines
        .map(|cells| Row {
            head: head.clone(),
            cells,
        })
        .collect()
}

/// A table of the sky.
macro_rules! table {
    ($name:literal) => {
        crate::subjects::sky::table::rows(include_str!(concat!(
            "../../../../../oxel-sky/data/",
            $name
        )))
    };
}
pub(super) use table;
