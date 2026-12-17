//! Statecharts: nested and parallel states, checked by exploring every configuration they can be in.
//!
//! A configuration is the set of active leaf states. An event fires the innermost transition on it from each active
//! leaf. Regions of a parallel state that mention an event somewhere in their subtree must all take it at once; if one
//! cannot, the event is blocked. A reachable configuration where nothing is enabled and some leaf is not final is a
//! deadlock, and the shortest trace to it is printed. Guards are opaque and taken as possibly true.

use crate::ast::*;
use crate::diag::{Diag, Edit, Fix, Span};
use std::collections::{HashMap, HashSet, VecDeque};

/// Past this many configurations the search stops and says so.
const LIMIT: usize = 250_000;
/// Deadlocks reported per chart.
const MAX_DEADLOCKS: usize = 3;

type Config = Vec<u32>;

struct Node<'a> {
    name: &'a str,
    span: Span,
    decl: Span,
    open: usize,
    kind: SKind,
    parent: usize,
    children: Vec<usize>,
    initial: Option<usize>,
    is_final: bool,
}

struct Flat<'a> {
    nodes: Vec<Node<'a>>,
    /// Resolved transitions: (source, target, event index, source text)
    trans: Vec<(usize, usize, usize, &'a STrans)>,
    events: Vec<&'a str>,
    /// `declares[n]`: events with a transition whose source is inside `n`.
    declares: Vec<HashSet<usize>>,
    /// `by_src[n][e]`: indexes into `trans` of the transitions on `e` from `n`.
    by_src: Vec<HashMap<usize, Vec<usize>>>,
}

impl<'a> Flat<'a> {
    fn is_anc(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            if b == 0 {
                return false;
            }
            b = self.nodes[b].parent;
        }
    }
    /// The child of `p` that is `n` or above it.
    fn child_toward(&self, p: usize, mut n: usize) -> usize {
        while self.nodes[n].parent != p {
            n = self.nodes[n].parent;
        }
        n
    }
    fn lca(&self, a: usize, b: usize) -> usize {
        let mut l = self.nodes[a].parent;
        while !self.is_anc(l, b) || l == b {
            l = self.nodes[l].parent;
        }
        l
    }
    fn enter(&self, s: usize, toward: Option<usize>, out: &mut Vec<u32>) {
        let n = &self.nodes[s];
        let toward = toward.filter(|t| self.is_anc(s, *t));
        match n.kind {
            SKind::Simple => out.push(s as u32),
            SKind::Compound => {
                let c = match toward {
                    Some(t) if t != s => self.child_toward(s, t),
                    _ => n.initial.unwrap_or(n.children[0]),
                };
                self.enter(c, toward, out);
            }
            SKind::Parallel => {
                for &c in &n.children {
                    self.enter(c, toward, out);
                }
            }
        }
    }
    /// The events some active leaf, or a state above it, has a transition on.
    fn candidates(&self, cfg: &[u32]) -> Vec<usize> {
        let mut v = vec![];
        for &l in cfg {
            let mut n = l as usize;
            loop {
                v.extend(self.by_src[n].keys());
                if n == 0 {
                    break;
                }
                n = self.nodes[n].parent;
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
    fn active(&self, cfg: &[u32], s: usize) -> bool {
        cfg.iter().any(|l| self.is_anc(s, *l as usize))
    }
    fn terminal(&self, cfg: &[u32]) -> bool {
        cfg.iter().all(|l| {
            let mut n = *l as usize;
            loop {
                if self.nodes[n].is_final {
                    return true;
                }
                if n == 0 {
                    return false;
                }
                n = self.nodes[n].parent;
            }
        })
    }
    fn apply(&self, cfg: &mut Config, t: usize) {
        let (from, to, _, _) = self.trans[t];
        let l = self.lca(from, to);
        let (cx, cy) = (self.child_toward(l, from), self.child_toward(l, to));
        cfg.retain(|x| !self.is_anc(cx, *x as usize));
        self.enter(cy, Some(to), cfg);
        cfg.sort_unstable();
    }
    fn label(&self, cfg: &[u32]) -> String {
        let v: Vec<&str> = cfg.iter().map(|l| self.nodes[*l as usize].name).collect();
        format!("[{}]", v.join(", "))
    }
    /// Successors of `cfg` on event `e`: `Ok` with the configurations, `Err` with what holds it up.
    fn step(&self, cfg: &Config, e: usize) -> Result<Vec<Config>, Option<usize>> {
        // The innermost state above each active leaf that handles `e`.
        let mut groups: Vec<usize> = vec![];
        let mut has: Vec<(usize, bool)> = vec![]; // (leaf, handled)
        for &l in cfg {
            let mut n = l as usize;
            let mut found = None;
            loop {
                if self.by_src[n].contains_key(&e) {
                    found = Some(n);
                    break;
                }
                if n == 0 {
                    break;
                }
                n = self.nodes[n].parent;
            }
            if let Some(n) = found {
                if !groups.contains(&n) {
                    groups.push(n);
                }
            }
            has.push((l as usize, found.is_some()));
        }
        if groups.is_empty() {
            return Err(None);
        }
        // Every region of an active parallel state that mentions `e` must be ready for it.
        for p in 0..self.nodes.len() {
            if self.nodes[p].kind != SKind::Parallel || !self.active(cfg, p) {
                continue;
            }
            for &r in &self.nodes[p].children {
                if self.declares[r].contains(&e) && !has.iter().any(|(l, h)| *h && self.is_anc(r, *l)) {
                    return Err(Some(r));
                }
            }
        }
        // Several guarded lines from one state are alternatives.
        let mut out = vec![cfg.clone()];
        for g in groups {
            let opts = &self.by_src[g][&e];
            let mut next = vec![];
            for base in &out {
                for &t in opts {
                    let mut c = base.clone();
                    if self.active(cfg, self.trans[t].0) {
                        self.apply(&mut c, t);
                    }
                    next.push(c);
                }
            }
            out = next;
        }
        Ok(out)
    }
}

fn cut(title: &str, span: Span) -> Vec<Fix> {
    vec![Fix::suggested(title, vec![Edit::delete(span)])]
}

/// The diagnostics for one statechart, and a measure of the work done.
pub fn check(src: &str, sc: &Statechart) -> (Vec<Diag>, usize) {
    let mut diags = vec![];
    let mut nodes = vec![Node {
        name: &sc.name,
        span: sc.name_span,
        decl: sc.name_span,
        open: sc.open,
        kind: SKind::Compound,
        parent: 0,
        children: vec![],
        initial: None,
        is_final: false,
    }];
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut structural = false;
    // Breadth-first, so a state's id is bigger than its parent's.
    let mut pending: Vec<(usize, &SState)> = sc.states.iter().map(|s| (0, s)).collect();
    let mut inits: Vec<(usize, &Option<(String, Span)>)> = vec![(0, &sc.initial)];
    let mut i = 0;
    while i < pending.len() {
        let (parent, s) = pending[i];
        i += 1;
        let id = nodes.len();
        nodes.push(Node {
            name: &s.name,
            span: s.span,
            decl: s.decl,
            open: s.open,
            kind: s.kind,
            parent,
            children: vec![],
            initial: None,
            is_final: s.is_final,
        });
        nodes[parent].children.push(id);
        inits.push((id, &s.initial));
        if ids.insert(&s.name, id).is_some() {
            diags.push(Diag::error(
                "E0207",
                s.span,
                format!("state `{}` is defined more than once in statechart `{}`", s.name, sc.name),
                cut("remove the second declaration", s.decl),
            ));
            structural = true;
        }
        pending.extend(s.children.iter().map(|c| (id, c)));
    }
    if sc.states.is_empty() {
        diags.push(Diag::error(
            "E0508",
            sc.name_span,
            format!("statechart `{}` has no states", sc.name),
            vec![Fix::suggested("add a state", vec![Edit::insert(sc.open, " initial Start state Start final ")])],
        ));
        return (diags, 1);
    }
    // Initial states.
    let resolve_initial = |nodes: &mut Vec<Node<'_>>, at: usize, init: &Option<(String, Span)>, diags: &mut Vec<Diag>| -> bool {
        let n = &nodes[at];
        if n.kind != SKind::Compound || n.children.is_empty() {
            if let Some((x, sp)) = init {
                let msg = format!("`initial {}` is in `{}`, which is not a compound state", x, n.name);
                diags.push(Diag::error("E0508", *sp, msg, cut("remove the `initial` line", *sp)));
                return false;
            }
            return true;
        }
        match init {
            None => {
                let msg = format!("`{}` has substates but no `initial` line", n.name);
                let first = nodes[n.children[0]].name;
                let fix = Fix::suggested(
                    format!("start in `{}`", first),
                    vec![Edit::insert(n.open, format!(" initial {}{}", first, if src[n.open..].starts_with(['\n', '\r']) { "" } else { " " }))],
                );
                diags.push(Diag::error("E0508", n.span, msg, vec![fix]));
                false
            }
            Some((x, sp)) => match ids.get(x.as_str()).filter(|c| nodes[**c].parent == at) {
                Some(c) => {
                    let c = *c;
                    nodes[at].initial = Some(c);
                    true
                }
                None => {
                    let msg = format!("`{}` is not a substate of `{}`, so it cannot be its initial state", x, n.name);
                    let first = nodes[n.children[0]].name;
                    let fix = Fix::suggested(format!("start in `{}`", first), vec![Edit::replace(*sp, format!("initial {}", first))]);
                    diags.push(Diag::error("E0506", *sp, msg, vec![fix]));
                    false
                }
            },
        }
    };
    for (at, init) in inits {
        if !resolve_initial(&mut nodes, at, init, &mut diags) {
            structural = true;
        }
    }
    // Transitions.
    let mut events: Vec<&str> = vec![];
    let mut ev_id: HashMap<&str, usize> = HashMap::new();
    let mut trans = vec![];
    let mut seen: HashMap<(&str, &str, Option<&str>), Span> = HashMap::new();
    for t in &sc.trans {
        let (a, b) = (ids.get(t.from.0.as_str()), ids.get(t.to.0.as_str()));
        for (n, id) in [(&t.from, a), (&t.to, b)] {
            if id.is_none() {
                diags.push(Diag::error("E0506", n.1, format!("`{}` is not a state of statechart `{}`", n.0, sc.name), cut("remove the transition", t.line)));
            }
        }
        let (Some(&a), Some(&b)) = (a, b) else { continue };
        if nodes[a].is_final {
            let d = Diag::error(
                "E0503",
                t.span,
                format!("transition `{}` leaves `{}`, which is a final state", t.event, t.from.0),
                cut("remove the transition", t.line),
            );
            diags.push(d.note(format!("`{}` is declared final here", t.from.0), nodes[a].span));
        }
        let key = (t.from.0.as_str(), t.event.as_str(), t.guard.as_deref());
        if let Some(prev) = seen.get(&key) {
            let msg = format!("statechart `{}` already handles event `{}` in state `{}`", sc.name, t.event, t.from.0);
            diags.push(Diag::error("E0504", t.span, msg, cut("remove the second transition", t.line)).note("first transition is here", *prev));
        } else {
            seen.insert(key, t.span);
        }
        let ev = *ev_id.entry(t.event.as_str()).or_insert_with(|| {
            events.push(&t.event);
            events.len() - 1
        });
        trans.push((a, b, ev, t));
    }
    let mut flat = Flat { nodes, trans: vec![], events, declares: vec![], by_src: vec![] };
    // A transition may not cross from one region of a parallel state to another.
    for &(a, b, ev, t) in &trans {
        let l = flat.lca(a, b);
        if flat.nodes[l].kind == SKind::Parallel && flat.child_toward(l, a) != flat.child_toward(l, b) {
            let msg = format!("transition `{}` goes from `{}` to `{}`, which are in different regions of `{}`", t.event, t.from.0, t.to.0, flat.nodes[l].name);
            diags.push(Diag::error("E0509", t.span, msg, cut("remove the transition", t.line)));
        } else {
            flat.trans.push((a, b, ev, t));
        }
    }
    let n = flat.nodes.len();
    flat.declares = vec![HashSet::new(); n];
    flat.by_src = vec![HashMap::new(); n];
    for (i, &(a, _, ev, _)) in flat.trans.iter().enumerate() {
        flat.by_src[a].entry(ev).or_default().push(i);
        let mut x = a;
        loop {
            flat.declares[x].insert(ev);
            if x == 0 {
                break;
            }
            x = flat.nodes[x].parent;
        }
    }
    // Properties name states too.
    let mut nevers = vec![];
    for nv in &sc.nevers {
        let (a, b) = (ids.get(nv.from.0.as_str()), ids.get(nv.to.0.as_str()));
        for (x, id) in [(&nv.from, a), (&nv.to, b)] {
            if id.is_none() {
                diags.push(Diag::error("E0506", x.1, format!("`{}` is not a state of statechart `{}`", x.0, sc.name), cut("remove the property", nv.span)));
            }
        }
        if let (Some(&a), Some(&b)) = (a, b) {
            nevers.push((a, b, nv));
        }
    }
    if structural {
        return (diags, 8 * (n + sc.trans.len()));
    }

    // Explore.
    let mut init = vec![];
    flat.enter(0, None, &mut init);
    init.sort_unstable();
    let mut index: HashMap<Config, usize> = HashMap::new();
    let mut configs: Vec<Config> = vec![init.clone()];
    let mut from: Vec<(usize, usize)> = vec![(usize::MAX, 0)];
    let mut edges: Vec<Vec<(usize, usize)>> = vec![];
    index.insert(init, 0);
    let mut work = 8 * (n + flat.trans.len());
    let mut dead: Vec<(usize, Vec<(String, Span)>)> = vec![];
    let mut at = 0;
    let mut capped = false;
    let keep_edges = !nevers.is_empty();
    while at < configs.len() {
        let cfg = configs[at].clone();
        let mut any = false;
        let mut waiting: Vec<(String, Span)> = vec![];
        let mut out_edges = vec![];
        for e in flat.candidates(&cfg) {
            work += cfg.len();
            match flat.step(&cfg, e) {
                Ok(nexts) => {
                    any = true;
                    for c in nexts {
                        let id = match index.get(&c) {
                            Some(id) => *id,
                            None => {
                                if configs.len() >= LIMIT {
                                    capped = true;
                                    continue;
                                }
                                configs.push(c.clone());
                                from.push((at, e));
                                index.insert(c, configs.len() - 1);
                                configs.len() - 1
                            }
                        };
                        if keep_edges {
                            out_edges.push((id, e));
                        }
                    }
                }
                Err(Some(r)) => {
                    let w = format!("event `{}` is blocked: region `{}` cannot take it", flat.events[e], flat.nodes[r].name);
                    if !waiting.iter().any(|x| x.0 == w) {
                        waiting.push((w, flat.nodes[r].span));
                    }
                }
                Err(None) => {}
            }
        }
        if keep_edges {
            edges.push(out_edges);
        }
        if !any && !flat.terminal(&cfg) && dead.len() < MAX_DEADLOCKS {
            dead.push((at, waiting));
        }
        at += 1;
        if capped {
            break;
        }
    }
    work += configs.len() + 8 * flat.trans.len();
    let trace = |mut i: usize| -> Vec<(usize, usize)> {
        let mut path = vec![];
        while from[i].0 != usize::MAX {
            path.push((i, from[i].1));
            i = from[i].0;
        }
        path.reverse();
        path
    };
    let show = |i: usize| -> String {
        let steps: Vec<String> = trace(i).iter().map(|(c, e)| format!("--{}--> {}", flat.events[*e], flat.label(&configs[*c]))).collect();
        format!("{} {}", flat.label(&configs[0]), steps.join(" ")).trim_end().to_string()
    };
    if capped {
        let msg = format!("statechart `{}` has more than {} reachable configurations; it was not fully checked", sc.name, LIMIT);
        diags.push(Diag::new("E0510", sc.name_span, msg));
        return (diags, work);
    }
    for (i, waiting) in &dead {
        let open_leaf = |l: &&u32| {
            let mut n = **l as usize;
            while n != 0 && !flat.nodes[n].is_final {
                n = flat.nodes[n].parent;
            }
            n == 0
        };
        let leaf = configs[*i].iter().find(open_leaf).map_or(0, |l| *l as usize);
        let fix = Fix::suggested(format!("make `{}` final", flat.nodes[leaf].name), vec![Edit::insert(flat.nodes[leaf].span.end, " final")]);
        let msg = format!("statechart `{}` can deadlock in {}: nothing can happen and it is not final; trace {}", sc.name, flat.label(&configs[*i]), show(*i));
        let mut d = Diag::error("E0507", flat.nodes[leaf].span, msg, vec![fix]);
        for w in waiting {
            d = d.note(w.0.clone(), w.1);
        }
        diags.push(d);
    }
    // States that are never active.
    let mut live = vec![false; n];
    for c in &configs {
        for &l in c {
            let mut x = l as usize;
            while !live[x] {
                live[x] = true;
                if x == 0 {
                    break;
                }
                x = flat.nodes[x].parent;
            }
        }
    }
    for x in 1..n {
        if !live[x] && live[flat.nodes[x].parent] {
            let msg = format!(
                "state `{}` of statechart `{}` is unreachable from initial state `{}`",
                flat.nodes[x].name,
                sc.name,
                sc.initial.as_ref().map_or("", |i| i.0.as_str())
            );
            diags.push(Diag::error("E0501", flat.nodes[x].span, msg, cut("remove the state", flat.nodes[x].decl)));
        }
    }
    // `never A ~> B`: no way from a configuration with A to one with B.
    for (a, b, nv) in nevers {
        let mut dist: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut q: VecDeque<usize> = VecDeque::new();
        for (i, c) in configs.iter().enumerate() {
            if flat.active(c, a) {
                dist.insert(i, (usize::MAX, 0));
                q.push_back(i);
            }
        }
        let mut hit = None;
        'bfs: while let Some(i) = q.pop_front() {
            for &(j, e) in &edges[i] {
                work += 1;
                if flat.active(&configs[j], b) {
                    hit = Some((i, j, e));
                    break 'bfs;
                }
                if let std::collections::hash_map::Entry::Vacant(v) = dist.entry(j) {
                    v.insert((i, e));
                    q.push_back(j);
                }
            }
        }
        if let Some((i, j, e)) = hit {
            let mut steps = vec![format!("--{}--> {}", flat.events[e], flat.label(&configs[j]))];
            let mut k = i;
            let mut first = (i, e);
            while dist[&k].0 != usize::MAX {
                let (p, ev) = dist[&k];
                first = (p, ev);
                steps.push(format!("--{}--> {}", flat.events[ev], flat.label(&configs[k])));
                k = p;
            }
            steps.push(flat.label(&configs[k]));
            steps.reverse();
            let msg = format!("`never {} ~> {}` is violated by the path {}", nv.from.0, nv.to.0, steps.join(" "));
            let cutting = flat.trans.iter().find(|(a, _, ev, _)| *ev == first.1 && flat.active(&configs[first.0], *a));
            let fixes = cutting
                .map(|(_, _, _, t)| cut("remove the first transition of the path", t.line))
                .unwrap_or_else(|| vec![Fix::blunt("remove the property", vec![Edit::delete(nv.span)])]);
            diags.push(Diag::error("E0505", nv.span, msg, fixes));
        }
    }
    (diags, work)
}
