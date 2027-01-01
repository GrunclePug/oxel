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
//!
//! The same for gravity, with the list in `data/gravity.txt`. It belongs to the place, see
//! [`oxel_systems::Ports::gravity`], and whoever takes it for a constant does not follow when it
//! changes.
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
    "crates/oxel-bodies",
    "crates/oxel-vehicle",
    "crates/oxel-bodies",
    "crates/oxel-coat",
    "crates/oxel-scene-render",
    "crates/oxel-ground",
    "crates/oxel-ground",
    "crates/oxel-ground",
    "crates/oxel-ground-render",
    "crates/oxel-hydro",
    "crates/oxel-soil",
    "crates/oxel-ground",
    "crates/oxel-space",
    "crates/oxel-plants",
    "crates/oxel-scene-render",
    "crates/oxel-bodies",
    "crates/oxel-scene-render",
    "crates/oxel-scene-render",
    "crates/oxel-hydro",
    "crates/oxel-sky",
    "crates/oxel-soil",
    "crates/oxel-space",
    "crates/oxel-scene-render",
    "crates/oxel-systems",
    "crates/oxel-vehicle",
    "crates/oxel-scene-render",
    "crates/oxel-walker",
    "crates/oxel-boat",
    "games/lab",
];

/// What to look for.
#[derive(Clone, Copy)]
struct Search {
    counts: fn(&[TokenTree], usize) -> bool,
    /// Also in what `params!` gives a name.
    named: bool,
}
const BARE: Search = Search {
    counts: number,
    named: false,
};
/// Gravity, in a source with this text.
fn pull(text: &str) -> Search {
    let typed = ["<G", "G>", ", G:"].iter().any(|t| text.contains(t));
    Search {
        counts: if typed { beside_a_type } else { constant },
        named: true,
    }
}

/// A literal without what says its type, in Rust and in WGSL.
fn plain(literal: &str) -> String {
    let bare = literal.replace('_', "");
    let ends = ["f64", "f32", "f"];
    let of = ends.iter().find_map(|end| bare.strip_suffix(end));
    of.filter(|_| !bare.starts_with("0x"))
        .unwrap_or(&bare)
        .to_owned()
}
/// Whether a literal is a number with a point or an exponent that says something.
fn magic(literal: &str) -> bool {
    let bare = plain(literal);
    let hex = bare.starts_with("0x") || bare.starts_with("0b");
    let real = bare.len() < literal.replace('_', "").len() || bare.contains(['.', 'e', 'E']);
    let Some(x) = bare.parse::<f64>().ok().filter(|_| real && !hex) else {
        return false;
    };
    let ten = x > 0. && format!("{x:e}").starts_with("1e");
    !(ten || [0., 2., 0.5, 0.25].contains(&x))
}
/// The number at a place in a source, if it counts.
fn number(all: &[TokenTree], i: usize) -> bool {
    let sign = |i: usize| matches!(all.get(i), Some(TokenTree::Punct(p)) if p.as_char() == '.');
    // `pair.1.0` looks like one, and `0..1.5` has one.
    matches!(&all[i], TokenTree::Literal(l) if magic(&l.to_string()))
        && !(i > 1 && sign(i - 1) && !sign(i - 2))
}
/// What of gravity gets into a formula as a number: 9.81 itself, its half and its double.
fn pulls(literal: &str) -> bool {
    let of = |x: f64| {
        [9.81, 9.807, 9.80665]
            .iter()
            .any(|g| x == *g || x == 0.5 * g || x == 2. * g)
    };
    plain(literal).parse().is_ok_and(of)
}
fn word(all: &[TokenTree], i: Option<usize>, name: &str) -> bool {
    matches!(i.and_then(|i| all.get(i)), Some(TokenTree::Ident(w)) if w == name)
}
/// Whether gravity stands here as a constant: by its name, as a number, or as a ground that does
/// not say what it has. What is counted in the gravity of Earth says so with the name
/// `STANDARD_GRAVITY`.
fn fixed(all: &[TokenTree], i: usize) -> bool {
    match &all[i] {
        // `const STANDARD_GRAVITY: f64 = 9.80665`
        TokenTree::Literal(l) => {
            pulls(&l.to_string()) && !word(all, i.checked_sub(4), "STANDARD_GRAVITY")
        }
        // Where it gets its name, the number behind that counts.
        TokenTree::Ident(w) if w == "GRAVITY" => !word(all, i.checked_sub(1), "const"),
        // `impl Ground for Sheet { .. }`
        TokenTree::Ident(w) if w == "Ground" && word(all, Some(i + 1), "for") => {
            let body = all[i..].iter().find_map(|t| match t {
                TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g.stream()),
                _ => None,
            });
            let says = |t: TokenTree| matches!(t, TokenTree::Ident(w) if w == "gravity");
            !body.is_some_and(|body| body.into_iter().any(says))
        }
        _ => false,
    }
}
/// The same where `G` is short for it, and no `Key::G`.
fn constant(all: &[TokenTree], i: usize) -> bool {
    let named = word(all, i.checked_sub(1), "const") || word(all, i.checked_sub(3), "Key");
    fixed(all, i) || word(all, Some(i), "G") && !named
}
/// The same where `G` is also a type, as in `impl<G: Ground>`. Then it counts in formulas.
fn beside_a_type(all: &[TokenTree], i: usize) -> bool {
    let sign = |i: Option<usize>, signs: &str| matches!(i.and_then(|i| all.get(i)), Some(TokenTree::Punct(p)) if signs.contains(p.as_char()));
    let counts = sign(i.checked_sub(1), "*/-+=") || sign(Some(i + 1), "*/-+.");
    fixed(all, i) || word(all, Some(i), "G") && counts
}
/// What counts in a piece of source, each with its line.
fn walk(source: TokenStream, search: Search, found: &mut Vec<(usize, String)>) {
    let all: Vec<_> = source.into_iter().collect();
    let word = |i: usize, name: &str| word(&all, Some(i), name);
    let sign =
        |i: usize, c: char| matches!(all.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let mut i = 0;
    while i < all.len() {
        // `params! { .. }`, also behind a path. A field without a name is no parameter.
        if let (true, Some(TokenTree::Group(g))) = (
            !search.named && word(i, "params") && sign(i + 1, '!'),
            all.get(i + 2),
        ) {
            let body = g.stream().into_iter().filter_map(|t| match t {
                TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g.stream()),
                _ => None,
            });
            for body in body {
                let fields: Vec<_> = body.into_iter().collect();
                let ends = |t: &TokenTree| matches!(t, TokenTree::Punct(p) if p.as_char() == ';');
                let named = |t: &TokenTree| matches!(t, TokenTree::Literal(l) if l.to_string().starts_with('"'));
                for field in fields.split(ends).filter(|field| !field.iter().any(named)) {
                    walk(field.iter().cloned().collect(), search, found);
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
        if let TokenTree::Group(g) = &all[i] {
            walk(g.stream(), search, found);
        } else if (search.counts)(&all, i) {
            found.push((all[i].span().start().line, all[i].to_string()));
        }
        i += 1;
    }
}

fn sources(at: &Path, all: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(at).expect("a folder of sources") {
        let path = entry.expect("read the folder of sources").path();
        if path.is_dir() {
            sources(&path, all);
        } else if path.extension().is_some_and(|e| e == "rs" || e == "wgsl") {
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

/// Compares what counts in each file with a list of how much of it may be there. `advice` is
/// for whoever has more.
fn compare(
    list: &str,
    kind: &str,
    search: fn(&str) -> Search,
    advice: &str,
    leave: fn(&str) -> bool,
) {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = home.join("../..").canonicalize().expect("the workspace");
    let list = home.join("data").join(list);
    let listed: BTreeMap<String, usize> = fs::read_to_string(&list)
        .expect("the list")
        .lines()
        .map(|line| {
            let (n, file) = line.trim().split_once(' ').expect("a count and a file");
            (file.to_owned(), n.parse().expect("a count"))
        })
        .collect();
    let mut all = vec![];
    for part in LAWS {
        sources(&root.join(part).join("src"), &mut all);
        let shaders = root.join(part).join("shaders");
        if shaders.exists() {
            sources(&shaders, &mut all);
        }
    }
    all.sort();
    let wish = std::env::var("NUMBERS").unwrap_or_default();
    let count = wish == "count";
    let (mut now, mut more) = (BTreeMap::new(), String::new());
    for path in &all {
        let file = path
            .strip_prefix(&root)
            .ok()
            .and_then(Path::to_str)
            .expect("a file of the workspace")
            .replace('\\', "/");
        if tests(&file) || leave(&file) {
            continue;
        }
        let text = fs::read_to_string(path).expect("a source");
        let mut found = vec![];
        let source: TokenStream = text.parse().unwrap_or_else(|e| panic!("{file}: {e}"));
        walk(source, search(&text), &mut found);
        let may = listed.get(&file).copied().unwrap_or(0);
        if found.len() > may {
            writeln!(
                more,
                "{file} has {}, and {may} are listed. All of them:",
                found.len()
            )
            .expect("room for text");
            for line in found.chunk_by(|a, b| a.0 == b.0) {
                let of: Vec<_> = line.iter().map(|(_, n)| n.as_str()).collect();
                writeln!(more, "  {}: {}", line[0].0, of.join(" ")).expect("room for text");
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
    println!("{sum} {kind} in {} files, {was} listed", now.len());
    if count || wish == "shorten" {
        let lines = now.iter().filter(|(_, n)| **n > 0);
        let text: String = lines.map(|(file, n)| format!("{n:4} {file}\n")).collect();
        fs::write(&list, text).expect("write the list");
    }
    assert!(
        count || more.is_empty(),
        "{advice} `git diff` shows which are new. What moved here from another file may take its \
         share of its line in {} along.\n{more}",
        list.display()
    );
}

#[test]
fn no_new_number_is_bare() {
    compare(
        "numbers.txt",
        "bare numbers",
        |_| BARE,
        "Make new numbers parameters, see `oxel_systems::params`.",
        |file| file.ends_with(".wgsl"),
    );
}
/// The place says how strongly it pulls. The crate that says how to ask is no part of it.
#[test]
fn nobody_new_takes_gravity_for_a_constant() {
    compare(
        "gravity.txt",
        "times gravity is a constant",
        pull,
        "Ask the place for its gravity, see `oxel_systems::Ports::gravity`. What is counted in \
         that of Earth, such as a load in g, takes `STANDARD_GRAVITY`. A `Ground` has to say \
         its `gravity()`.",
        |file| file.starts_with("crates/oxel-systems/"),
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
    assert_eq!(
        finds(source, BARE),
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
#[test]
fn it_finds_gravity_under_all_its_names() {
    let source = r##"
        use oxel_systems::GRAVITY as G;
        const G: f64 = 9.81; const STANDARD_GRAVITY: f64 = 9.80665;
        fn f(x: f64) -> f64 { hud.press(Key::G); let g = G; load / STANDARD_GRAVITY + chain.period(G) + x - 9.8 }
        fn h(x: f32) -> Rig { Rig { pull: 4.905_f32 * x - 19.62f, gravity: G } }
        params! { struct A { /// .
            pub b: f64 = 9.81, "b" [1.0..=9.]; } }
        impl Ground for Quiet { fn height(&self) -> f64 { 0. } }
        impl Ground for Honest { fn gravity(&self) -> f64 { self.0.gravity() } }
        #[test] fn t() { assert!(9.81 > 1.) }
    "##;
    let named = [(2, "GRAVITY"), (2, "G"), (3, "9.81"), (4, "G"), (4, "G")];
    let hidden = [
        (5, "4.905_f32"),
        (5, "19.62f"),
        (5, "G"),
        (7, "9.81"),
        (8, "Ground"),
    ];
    assert_eq!(finds(source, pull(source)), [named, hidden].concat());
    // Beside a type of that name.
    let source = "fn f<G: Ground>(g: &G) -> f64 { let g = G; (G * 3.).sqrt() + G.sqrt() }";
    assert_eq!(finds(source, pull(source)), [(1, "G"); 3]);
}
fn finds(source: &str, search: Search) -> Vec<(usize, &'static str)> {
    let mut found = vec![];
    walk(source.parse().expect("a source"), search, &mut found);
    found
        .into_iter()
        .map(|(line, n)| (line, &*n.leak()))
        .collect()
}
