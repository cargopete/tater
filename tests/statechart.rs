//! Statecharts: nested and parallel states, guards, and the deadlock check across parallel regions.

use std::fmt::Write;
use std::time::Instant;
use tato::check_source;

fn diags(src: &str) -> Vec<(&'static str, String)> {
    check_source(src).1.iter().map(|d| (d.code, d.message.clone())).collect()
}

fn codes(src: &str) -> Vec<&'static str> {
    diags(src).into_iter().map(|d| d.0).collect()
}

const HANDSHAKE: &str = "statechart Handshake {
  initial Run
  parallel Run {
    state Client {
      initial Idle
      state Idle
      state Waiting
      state Done final
      on hello: Idle -> Waiting
      on ack: Waiting -> Done
    }
    state Server {
      initial Listening
      state Listening
      state Answered final
      on hello: Listening -> Answered
    }
  }
}
";

#[test]
fn nested_and_parallel_states_check_clean() {
    assert!(codes(HANDSHAKE).is_empty(), "{:?}", diags(HANDSHAKE));
    let nested = "statechart Door {
  initial Closed
  state Closed
  state Open {
    initial Still
    state Still
    state Moving
    on push: Still -> Moving
    on stop: Moving -> Still
  }
  state Gone final
  on open: Closed -> Open
  on close: Open -> Closed
  on break: Open -> Gone
}
";
    assert!(codes(nested).is_empty(), "{:?}", diags(nested));
}

#[test]
fn deadlock_across_regions_has_a_trace() {
    let src = HANDSHAKE.replace("on hello: Listening -> Answered", "on hello: Listening -> Answered\n      on ack: Listening -> Listening");
    let d = diags(&src);
    let dead: Vec<_> = d.iter().filter(|d| d.0 == "E0507").collect();
    assert_eq!(dead.len(), 1, "{:?}", d);
    assert!(dead[0].1.contains("[Idle, Listening] --hello--> [Waiting, Answered]"), "{}", dead[0].1);
    // `ack` is mentioned by both regions, so it is the server that holds the client up.
    let diag = &check_source(&src).1[0];
    assert!(diag.notes.iter().any(|n| n.0.contains("`ack` is blocked: region `Server`")));
}

#[test]
fn shared_events_fire_together() {
    let src = "statechart S {
  initial P
  parallel P {
    state A { initial A1 state A1 state A2 final on go: A1 -> A2 }
    state B { initial B1 state B1 state B2 final on go: B1 -> B2 }
  }
}
";
    assert!(codes(src).is_empty(), "{:?}", diags(src));
    // Without B's `go`, A moves alone.
    let alone = src.replace(" on go: B1 -> B2", "");
    assert_eq!(codes(&alone), vec!["E0507", "E0501"], "{:?}", diags(&alone));
}

#[test]
fn a_transition_out_of_a_nested_state_applies_to_its_substates() {
    let src = "statechart S {
  initial On
  state On { initial A state A state B on next: A -> B }
  state Off final
  on off: On -> Off
}
";
    assert!(codes(src).is_empty(), "{:?}", diags(src));
}

#[test]
fn guards_are_possibly_true() {
    let src = "statechart S {
  initial A
  state A
  state B final
  on go: A -> B when ready
  on go: A -> A when retry
}
";
    assert!(codes(src).is_empty(), "{:?}", diags(src));
    // The same line twice with the same guard is still a duplicate.
    let twice = src.replace("when retry", "when ready");
    assert_eq!(codes(&twice), vec!["E0504"]);
}

#[test]
fn machine_diagnostics_keep_their_meaning() {
    let src = "statechart S {
  initial A
  state A
  state B final
  state C
  state D
  on go: A -> B
  on again: B -> A
  on go: A -> B
  on lost: A -> Nowhere
  never A ~> B
}
";
    let c = codes(src);
    for want in ["E0501", "E0503", "E0504", "E0506"] {
        assert!(c.contains(&want), "{} in {:?}", want, c);
    }
    let never = "statechart S {
  initial A
  state A
  state B
  state C final
  on go: A -> B
  on end: B -> C
  never A ~> C
}
";
    let d = diags(never);
    assert_eq!(d.len(), 1, "{:?}", d);
    assert_eq!(d[0].0, "E0505");
    assert!(d[0].1.contains("[A] --go--> [B] --end--> [C]"), "{}", d[0].1);
}

#[test]
fn structure_errors() {
    let no_initial = "statechart S { initial A state A { state B } }";
    assert_eq!(codes(no_initial), vec!["E0508"]);
    let across = "statechart S {
  initial P
  parallel P { state A { initial A1 state A1 } state B { initial B1 state B1 } }
  on x: A1 -> B1
}
";
    assert!(codes(across).contains(&"E0509"));
    let outside = "statechart S { initial A state A state B { initial A state A2 } }";
    assert!(codes(outside).contains(&"E0506"));
}

#[test]
fn fixes_apply() {
    let src = HANDSHAKE.replace("on hello: Listening -> Answered", "on hello: Listening -> Answered\n      on ack: Listening -> Listening");
    // Every diagnostic's first fix, applied alone, leaves a chart that checks.
    let d = check_source(&src).1;
    assert!(!d.is_empty());
    for d in d.iter().filter(|d| !d.fixes.is_empty()) {
        let fixed = tato::fix::apply(&src, &[&d.fixes[0]]).0;
        assert!(check_source(&fixed).1.iter().all(|x| x.code != d.code), "{}: {}", d.code, fixed);
    }
}

/// A chart of about `n` states: groups of ten in one compound state, a chain through all of them, then a parallel pair.
fn generated(n: usize) -> String {
    let mut s = String::from("statechart Big {\n  initial Chain\n  state Chain {\n    initial G0\n");
    for g in 0..n / 10 {
        let _ = writeln!(s, "    state G{} {{\n      initial L{}X0", g, g);
        for i in 0..10 {
            let _ = writeln!(s, "      state L{}X{}", g, i);
        }
        s.push_str("    }\n");
    }
    for g in 0..n / 10 {
        for i in 0..10 {
            let next = if i == 9 { format!("G{}", (g + 1) % (n / 10)) } else { format!("L{}X{}", g, i + 1) };
            let _ = writeln!(s, "    on e{}_{}: L{}X{} -> {}", g, i, g, i, next);
        }
    }
    s.push_str("  }\n  state Pair final\n  on finish: Chain -> Pair\n}\n");
    s
}

#[test]
fn generated_charts_check() {
    for n in [1_000, 10_000] {
        let src = generated(n);
        let d = diags(&src);
        assert!(d.is_empty(), "{} states: {:?}", n, &d[..d.len().min(3)]);
    }
}

/// `cargo test --release --test statechart -- --ignored --nocapture`
#[test]
#[ignore]
fn measure() {
    for n in [1_000, 10_000] {
        let src = generated(n);
        let t = Instant::now();
        let d = check_source(&src).1;
        eprintln!("{} states: checked in {:?} ({} diagnostics)", n, t.elapsed(), d.len());
    }
}
