//! Holds docs/grammar/ to the parser. The GBNF is what inference servers run, so that is what is tested: it is
//! derived from tato.ebnf, and read back here by an engine that shares no code with the derivation.

mod support;

use std::collections::BTreeSet;
use std::fs;
use support::gbnf::Gbnf;
use support::{programs, root, token_texts, Rng};
use tato::grammar;
use tato::lexer::{KEYWORDS, PUNCT};
use tato::parser::parse;

fn repo_programs() -> Vec<(String, String)> {
    let mut v = programs("examples");
    v.extend(programs("tests"));
    assert!(v.len() >= 18);
    v
}

#[test]
fn exports_are_current() {
    let dir = root().join("docs/grammar");
    for (format, file) in [("gbnf", "tato.gbnf"), ("lark", "tato.lark"), ("structural-tag", "tato.structural-tag.json")] {
        let got = grammar::export(format).unwrap();
        if std::env::var("UPDATE_GOLDEN").is_ok() {
            fs::write(dir.join(file), &got).unwrap();
        }
        let want = fs::read_to_string(dir.join(file)).unwrap_or_default();
        assert!(got == want, "docs/grammar/{} is stale; regenerate with `tato grammar {}`", file, format);
    }
    assert_eq!(grammar::export("ebnf").unwrap(), fs::read_to_string(dir.join("tato.ebnf")).unwrap());
    assert!(grammar::export("yacc").is_none());
}

/// Nothing here can read Lark, so its syntax is held to that of the GBNF, whitespace included.
#[test]
fn lark_says_what_the_gbnf_says() {
    let rules = |format: &str, is: &str| -> Vec<(String, String)> {
        let text = grammar::export(format).unwrap().to_lowercase().replace('_', "-");
        let rule = |l: &str| l.split_once(is).map(|(name, body)| (name.to_string(), body.to_string()));
        text.lines().filter_map(rule).filter(|(_, body)| !body.contains(['[', '/'])).collect()
    };
    let (gbnf, mut lark) = (rules("gbnf", " ::= "), rules("lark", ": "));
    assert_eq!(lark[0].0, "start");
    lark[0].0 = "root".into();
    assert_eq!(gbnf, lark);
    assert!(gbnf.len() > 30);
}

/// A keyword or operator added to the lexer has to reach the grammar too.
#[test]
fn grammar_and_lexer_know_the_same_words() {
    let lexer: BTreeSet<String> = KEYWORDS.iter().chain(PUNCT).map(|s| s.to_string()).collect();
    assert_eq!(grammar::literals(), lexer);
}

#[test]
fn parser_and_grammar_agree_on_every_program_in_the_repo() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let mut rejected = 0;
    for (name, src) in repo_programs() {
        let (parser, grammar) = (parse(&src).err(), g.reject(&src));
        assert_eq!(parser.is_none(), grammar.is_none(), "{}: parser {:?}, grammar stops at {:?}", name, parser, grammar);
        rejected += parser.is_some() as usize;
    }
    assert!(rejected >= 2, "the syntax-error fixtures should be rejected by both");
}

#[test]
fn both_reject_syntax_errors() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let accepts = |g: &mut Gbnf, s: &str| (parse(s).is_ok(), g.reject(s).is_none());
    for bad in [
        "fn f() -> Text { \"abc }",
        "fn f() -> Text { \"a\\qb\" }",
        "fn f() -> Int { 1 @ 2 }",
        "fn f() -> Int { 99999999999999999999 }",
        "fn f() -> Int { 9223372036854775808 }",
        "fn badName() -> Int { 1 }",
        "type Bad_Name = A",
        "fn f() -> Int { 1 }\n/// dangling",
        "fn f() -> Int {\n  /// not here\n  1\n}",
        "// comment\nfn f() -> Int { 1 }",
        "fn f() -> Int { 1; }",
        "fn f() -> Int {}",
        "fn f() { 1 }",
        "fn f(,) -> Int { 1 }",
        "fn f() -> Int { g(,) }",
        "fn f() -> Int { if true { 1 } }",
        "fn f() -> Int { if P { x: 1 } == p { 1 } else { 2 } }",
        "fn f() -> Int { match x {} }",
        "fn f() -> Int { match x { 0 => 1, _ => 2 } }",
        "fn f() -> Int { letx = 1; x }",
        "fn f() -> Int { let x: List<Int>= []; 1 }",
        "fn fn() -> Int { 1 }",
        "fn f() -> Int { let match = 1; 1 }",
        "fn f() -> Int { x.type }",
        "type A = | B",
        "type R = {}",
        "machine M { states A initial A on go: A -> A }",
        "machine M { states A, , initial A final A }",
        "rule \"r\": forbid io in \"*\"",
        "let x = 1",
    ] {
        assert_eq!(accepts(&mut g, bad), (false, false), "(parser, grammar) accept {:?}", bad);
    }
    for good in [
        "fn f() -> Int { 9223372036854775807 }",
        "fn _f(__: Int) -> Int { 1 }",
        "fn f() -> Int { letx; matcher; types; i; inn; _fn }",
        "fn f() -> Int { if (P { x: 1 }) == p { 1 } else if a { 2 } else { 3 } }",
        "fn f() -> Int { --1 - -2 }",
        "fn f() -> Int { {g}(1)(2).a.B?? }",
        "fn f() -> Int requires match x { A => true, } { [1, 2,] }",
        "fn f() -> List<List<Int>> uses {} { [] }",
    ] {
        assert_eq!(accepts(&mut g, good), (true, true), "(parser, grammar) accept {:?}", good);
    }
}

/// Every comma list in the language takes a trailing comma, and none takes a lone one. One source holds them all.
#[test]
fn every_comma_list_takes_a_trailing_comma() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let src = |slots: [&str; 12]| {
        let [rec, var, ty, param, call, uses, states, fin, list, lit, arm, bind] = slots;
        format!(
            "type R = {{ a: Int{rec} }}\ntype V = A(Int, Int{var}) | B\n\
             fn f(a: Int, b: Int{param}) -> Result<Int, Text{ty}> uses {{io, net{uses}}} {{\n\
               let l = [1, 2{list}];\n  let r = R {{ a: 1{lit} }};\n  let v = f(1, 2{call});\n\
               match v {{ A(x, y{bind}) => x, B => 0{arm} }}\n}}\n\
             machine M {{ states S, T{states} initial S final T{fin} on go: S -> T }}"
        )
    };
    let plain = src([""; 12]);
    assert_eq!((parse(&plain).is_ok(), g.reject(&plain).is_none()), (true, true), "base program");
    for i in 0..12 {
        let mut slots = [""; 12];
        slots[i] = ",";
        let with = src(slots);
        assert_eq!((parse(&with).is_ok(), g.reject(&with).is_none()), (true, true), "trailing comma in slot {}", i);
    }
    // Every comma at once, and a lone comma in each list that has an empty form or a first element.
    let all = src([","; 12]);
    assert_eq!((parse(&all).is_ok(), g.reject(&all).is_none()), (true, true), "all slots");
    for bad in [
        "fn f(,) -> Int { 1 }",
        "fn f() -> Int { f(,) }",
        "fn f() -> Int { [,] }",
        "fn f() -> Int uses {,} { 1 }",
        "fn f() -> Result<,> { 1 }",
        "type V = A(,)",
        "type R = {,}",
        "fn f() -> Int { match x { , } }",
        "fn f() -> Int { match x { A(,) => 1 } }",
        "machine M { states , initial S final T }",
        "machine M { states S, , initial S final T }",
        "fn f(a: Int,,) -> Int { 1 }",
    ] {
        assert_eq!((parse(bad).is_ok(), g.reject(bad).is_none()), (false, false), "accepts {:?}", bad);
    }
}

fn vocabulary() -> Vec<String> {
    let words = KEYWORDS.iter().chain(PUNCT).copied();
    words.chain(["x", "Foo", "7", "\"s\"", "/// doc"]).map(String::from).collect()
}

/// Breaks real programs at the token level and asks both sides about the result.
#[test]
fn parser_and_grammar_agree_on_mutated_programs() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let bases: Vec<Vec<String>> = repo_programs().iter().filter(|(_, s)| s.len() < 2500 && parse(s).is_ok()).map(|(_, s)| token_texts(s)).collect();
    let (mut rng, pool) = (Rng(0x7a70), vocabulary());
    for _ in 0..3000 {
        let mut t = rng.pick(&bases).clone();
        for _ in 0..1 + rng.below(2) {
            let (i, j) = (rng.below(t.len()), rng.below(t.len()));
            match rng.below(5) {
                0 => drop(t.remove(i)),
                1 => t.insert(i, rng.pick(&pool).clone()),
                2 => t[i] = rng.pick(&pool).clone(),
                3 => t.swap(i, j),
                _ => t.insert(i, t[j].clone()),
            }
        }
        // A newline is a legal gap everywhere, and the only one after a doc line.
        let src = t.join("\n");
        let (parser, grammar) = (parse(&src).err(), g.reject(&src));
        assert_eq!(parser.is_none(), grammar.is_none(), "parser {:?}, grammar stops at {:?} in:\n{}", parser, grammar, src);
    }
}

/// Constrained decoding asks one question over and over: which tokens may come next? Walks random programs and
/// requires the parser and the grammar to give the same answer for every token at every step, so the grammar is
/// neither too loose (a constrained model could still fail to parse) nor too tight (it could not say something legal).
#[test]
fn parser_and_grammar_allow_the_same_next_token() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let (mut rng, pool) = (Rng(0x7a72), vocabulary());
    let (mut asked, mut complete) = (0, 0);
    for _ in 0..48 {
        let (mut src, mut state) = (String::new(), g.start());
        for _ in 0..40 {
            let mut next = vec![];
            for t in &pool {
                let longer = format!("{}{}\n", src, t);
                let parsed = parse(&longer);
                // The parser reports an error at the first token it cannot use: at the end means "go on".
                // A doc line has to wait for its item before anyone can say.
                let parser = parsed.as_ref().err().is_none_or(|d| match d.code {
                    "E0107" => parse(&format!("{}type A = A", longer)).is_ok(),
                    _ => d.span.start == longer.len(),
                });
                let after = format!("{}\n", t).chars().fold(state.clone(), |s, c| g.step(&s, c));
                assert_eq!(parser, !after.is_empty(), "may `{}` come next? parser {:?}, in:\n{}", t, parsed.err(), longer);
                assert_eq!(parsed.is_ok(), g.accepts(&after), "is this a whole program?\n{}", longer);
                complete += parsed.is_ok() as usize;
                asked += 1;
                if parser {
                    next.push((longer, after));
                }
            }
            (src, state) = next.swap_remove(rng.below(next.len()));
        }
    }
    assert!(asked > 90_000 && complete > 80, "asked {} times, saw {} whole programs", asked, complete);
}

/// What a server can emit under the grammar is a random walk through it, so the parser must take any of them.
/// llama.cpp keeps a stack for every way to read the text so far, and searches them one by one. If anything that nests
/// can be read in two ways, a few levels of it bring a server to a halt.
#[test]
fn there_are_few_ways_to_read_a_text() {
    let mut g = Gbnf::new(&grammar::gbnf());
    let nests = ["{ ", "{ a; ", "{ let a = ", "(", "[", "f(", "A(", "- ", "if a { ", "if a { 1 } else ", "match a { A => ", "A { a: ", "{ f([A { a: "];
    let nested: Vec<String> = nests.iter().map(|s| format!("fn f() -> Int {{ {}", s.repeat(30))).collect();
    let mut rng = Rng(3);
    let generated: Vec<String> = (0..300).map(|_| g.generate(&mut rng, 400)).collect();
    let mut read = |src: &str| {
        let mut state = g.start();
        for (i, c) in src.char_indices() {
            state = g.step(&state, c);
            assert!(state.len() < 64, "{} ways to read {}", state.len(), &src[..i]);
        }
        state.len()
    };
    for src in nested.iter().chain(&generated) {
        assert!(read(src) > 0, "not the beginning of a program: {}", src);
    }
    for (_, src) in repo_programs() {
        read(&src);
    }
}

#[test]
fn every_generated_program_parses() {
    let g = Gbnf::new(&grammar::gbnf());
    let mut rng = Rng(0x7a71);
    let (mut bytes, mut items) = (0, 0);
    for size in (20..420).cycle().take(5000) {
        let src = g.generate(&mut rng, size);
        match parse(&src) {
            Ok(v) => items += v.len(),
            Err(d) => panic!("{:?} in generated program:\n{}", d, src),
        }
        bytes += src.len();
    }
    assert!(items > 5000 && bytes > 200_000, "generated only {} items, {} bytes", items, bytes);
}
