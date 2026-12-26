//! No new magic numbers. A number that shapes behaviour is a parameter: it has a name, a
//! range and a sentence, a player can turn it, and [`oxel_systems::params!`] declares it in one
//! line. This counts the numbers in the sources that are not, and compares them with the
//! list in `data/numbers.txt`, which may only get shorter.
//!
//! What `params!` gives a name does not count, and neither do whole numbers, those of tests,
//! the step of a law in `Step::within` and those that say nothing by themselves: 0, 1, 2, a
//! half, a quarter and powers of ten.
//!
//! A file with fewer numbers than listed is fine. This writes the shorter list:
//! ```sh
//! NUMBERS=shorten cargo test -p oxel-systems --test numbers
//! ```
//! `NUMBERS=count` also lets in what is new. That is for the points of a shape and tables of
//! measured values, and for nobody but who brings the work of several crates together.
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

/// Folders whose sources count. Those that compare with experiments hold what was
/// published, and the engine has an owner of its own.
const LAWS: &[&str] = &[
    "crates/oxel-bodies",
    "crates/oxel-boat",
    "crates/oxel-bolts",
    "crates/oxel-burn",
    "crates/oxel-cloth",
    "crates/oxel-coat",
    "crates/oxel-divide",
    "crates/oxel-drift",
    "crates/oxel-ground",
    "crates/oxel-ground-render",
    "crates/oxel-hydro",
    "crates/oxel-matter",
    "crates/oxel-planet",
    "crates/oxel-plants",
    "crates/oxel-sea",
    "crates/oxel-sky",
    "crates/oxel-soil",
    "crates/oxel-space",
    "crates/oxel-systems",
    "crates/oxel-vehicle",
    "crates/oxel-walker",
    "crates/oxel-whitewater",
    "games/lab",
];

/// Whether a literal is a number with a point or an exponent that says something.
fn magic(literal: &str) -> bool {
    let bare = literal.replace('_', "");
    let bare = bare.trim_end_matches("f64").trim_end_matches("f32");
    let hex = bare.starts_with("0x") || bare.starts_with("0b");
    let real = bare.len() < literal.replace('_', "").len() || bare.contains(['.', 'e', 'E']);
    let Some(x) = bare.parse::<f64>().ok().filter(|_| real && !hex) else {
        return false;
    };
    let ten = x > 0. && format!("{x:e}").starts_with("1e");
    !(ten || [0., 2., 0.5, 0.25].contains(&x))
}
/// The numbers in a piece of source, each with its line.
fn numbers(source: TokenStream, found: &mut Vec<(usize, String)>) {
    let all: Vec<_> = source.into_iter().collect();
    let word = |i: usize, name: &str| matches!(all.get(i), Some(TokenTree::Ident(w)) if w == name);
    let sign =
        |i: usize, c: char| matches!(all.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let mut i = 0;
    while i < all.len() {
        // `params! { .. }`, also behind a path. A field without a name is no parameter.
        if let (true, Some(TokenTree::Group(g))) =
            (word(i, "params") && sign(i + 1, '!'), all.get(i + 2))
        {
            let body = g.stream().into_iter().filter_map(|t| match t {
                TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g.stream()),
                _ => None,
            });
            for body in body {
                let fields: Vec<_> = body.into_iter().collect();
                let ends = |t: &TokenTree| matches!(t, TokenTree::Punct(p) if p.as_char() == ';');
                let named = |t: &TokenTree| matches!(t, TokenTree::Literal(l) if l.to_string().starts_with('"'));
                for field in fields.split(ends).filter(|field| !field.iter().any(named)) {
                    numbers(field.iter().cloned().collect(), found);
                }
            }
            i += 3;
            continue;
        }
        // `#[cfg(test)] mod tests { .. }`, and `#[test] fn ..`
        if let (true, Some(TokenTree::Group(g))) = (sign(i, '#'), all.get(i + 1)) {
            let what: String = g.stream().to_string().split_whitespace().collect();
            if ["cfg(test)", "test"].contains(&what.as_str()) {
                let ends = |t: &TokenTree| match t {
                    TokenTree::Group(g) => g.delimiter() == Delimiter::Brace,
                    TokenTree::Punct(p) => p.as_char() == ';',
                    _ => false,
                };
                let rest = all[i + 2..].iter().position(ends);
                i = rest.map_or(all.len(), |n| i + 3 + n);
                continue;
            }
        }
        // `Step::within(1. / 240.)`: up to where a law holds is for its author to say.
        if word(i, "Step") && word(i + 3, "within") {
            i += 5;
            continue;
        }
        match &all[i] {
            TokenTree::Group(g) => numbers(g.stream(), found),
            // `pair.1.0` looks like one, and `0..1.5` has one.
            TokenTree::Literal(l)
                if magic(&l.to_string()) && !(i > 1 && sign(i - 1, '.') && !sign(i - 2, '.')) =>
            {
                found.push((l.span().start().line, l.to_string()));
            }
            _ => {}
        }
        i += 1;
    }
}

fn sources(at: &Path, all: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(at).expect("a folder of sources") {
        let path = entry.expect("read the folder of sources").path();
        if path.is_dir() {
            sources(&path, all);
        } else if path.extension().is_some_and(|e| e == "rs") {
            all.push(path);
        }
    }
}
/// A file of its own for tests, `tests.rs`, `snow_tests.rs` or `bench.rs`.
fn tests(file: &str) -> bool {
    let name = file.trim_end_matches(".rs");
    ["test", "tests", "bench"]
        .iter()
        .any(|end| name.ends_with(end))
        || file.contains("/tests/")
}

#[test]
fn no_new_number_is_bare() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = home.join("../..").canonicalize().unwrap();
    let list = home.join("data/numbers.txt");
    let listed: BTreeMap<String, usize> = fs::read_to_string(&list)
        .unwrap()
        .lines()
        .map(|line| {
            let (n, file) = line.trim().split_once(' ').expect("a count and a file");
            (file.to_owned(), n.parse().expect("a count"))
        })
        .collect();
    let mut all = vec![];
    LAWS.iter()
        .for_each(|part| sources(&root.join(part).join("src"), &mut all));
    all.sort();
    let wish = std::env::var("NUMBERS").unwrap_or_default();
    let count = wish == "count";
    let (mut now, mut more) = (BTreeMap::new(), String::new());
    for path in &all {
        let file = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        if tests(&file) {
            continue;
        }
        let source = fs::read_to_string(path).unwrap();
        let mut found = vec![];
        let source: TokenStream = source.parse().unwrap_or_else(|e| panic!("{file}: {e}"));
        numbers(source, &mut found);
        let may = listed.get(&file).copied().unwrap_or(0);
        if found.len() > may {
            writeln!(
                more,
                "{file} has {}, and {may} are listed. All of them:",
                found.len()
            )
            .unwrap();
            for line in found.chunk_by(|a, b| a.0 == b.0) {
                let of: Vec<_> = line.iter().map(|(_, n)| n.as_str()).collect();
                writeln!(more, "  {}: {}", line[0].0, of.join(" ")).unwrap();
            }
        }
        now.insert(
            file,
            if count {
                found.len()
            } else {
                found.len().min(may)
            },
        );
    }
    let (sum, was) = (now.values().sum::<usize>(), listed.values().sum::<usize>());
    println!("{sum} bare numbers in {} files, {was} listed", now.len());
    if count || wish == "shorten" {
        let lines = now.iter().filter(|(_, n)| **n > 0);
        let text: String = lines.map(|(file, n)| format!("{n:4} {file}\n")).collect();
        fs::write(&list, text).unwrap();
    }
    assert!(
        count || more.is_empty(),
        "Make new numbers parameters, see `oxel_systems::params`. `git diff` shows which are new. Numbers \
         that moved here from another file may take their share of its line in {} along.\n{more}",
        list.display()
    );
}

#[test]
fn it_finds_the_ones_that_count() {
    let source = r##"
        //! 3.5 in words
        const OIL: f64 = 2.7;
        params! { pub struct A { /// 4.4
            pub b: f64 = 5.5, "b" [1.5..=9.5]; /// .
            pub c: f64 = 5.6; } }
        fn f(x: f64) -> f64 { 0.5 * x.clamp(0., 1e-9) + 3_f64 * x + 0.07e2 + 1. / 0x3f as f64 }
        const N: [usize; 2] = [12, 7]; const S: Step = Step::within(1. / 240.);
        #[cfg(test)] mod tests { const C: f64 = 6.6; }
        #[test] fn g() { assert!(7.7 > 1.) }
        const LAST: &str = "8.8"; const END: f64 = 9.9;
        fn h(p: ((u8, u8), u8)) -> bool { p.0.1 > 0 && (0.0..1.5).contains(&0.) }
    "##;
    let mut found = vec![];
    numbers(source.parse().unwrap(), &mut found);
    let found: Vec<_> = found.iter().map(|(line, n)| (*line, n.as_str())).collect();
    assert_eq!(
        found,
        [
            (3, "2.7"),
            (6, "5.6"),
            (7, "3_f64"),
            (7, "0.07e2"),
            (11, "9.9"),
            (12, "1.5")
        ]
    );
}
