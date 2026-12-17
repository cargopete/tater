//! Trust gaps in the checker's conservative call graph.
use crate::ast::Item;
use crate::diag::LineMap;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, serde::Serialize)]
pub struct Finding {
    pub kind: &'static str,
    pub callee: String,
    pub owner: String,
    pub line: usize,
    pub col: usize,
    pub reachable: bool,
    pub chains: Vec<Vec<String>>,
}

/// One witness path per entry point and call site, including calls in contracts.
/// Branches are conservative: this does not prove that a path executes at runtime.
pub fn findings(src: &str, items: &[Item]) -> Vec<Finding> {
    let graph = crate::check::audit_calls(src, items);
    let roots: Vec<String> = items
        .iter()
        .filter_map(|it| match it {
            Item::Fn(f) if f.name == "main" || f.tool => Some(f.name.clone()),
            Item::Test(t) => Some(format!("test {:?}", t.name)),
            _ => None,
        })
        .collect();
    let mut paths: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    for root in roots {
        let mut seen = BTreeMap::new();
        seen.insert(root.clone(), vec![root.clone()]);
        let mut queue = VecDeque::from([root]);
        while let Some(owner) = queue.pop_front() {
            let path = seen[&owner].clone();
            paths.entry(owner.clone()).or_default().push(path.clone());
            for call in graph.get(&owner).into_iter().flatten().filter(|c| c.user) {
                if !seen.contains_key(&call.callee) {
                    let mut next = path.clone();
                    next.push(call.callee.clone());
                    seen.insert(call.callee.clone(), next);
                    queue.push_back(call.callee.clone());
                }
            }
        }
    }
    let lines = LineMap::new(src);
    let mut out = vec![];
    for (owner, calls) in graph {
        for call in calls {
            let kind = match call.callee.as_str() {
                "todo" => "todo",
                "net.post" => "stub",
                _ => continue,
            };
            let chains = paths
                .get(&owner)
                .into_iter()
                .flatten()
                .map(|p| {
                    let mut p = p.clone();
                    p.push(call.callee.clone());
                    p
                })
                .collect::<Vec<_>>();
            let (line, col) = lines.line_col(call.span.start);
            out.push(Finding { kind, callee: call.callee, owner: owner.clone(), line, col, reachable: !chains.is_empty(), chains });
        }
    }
    out.sort_by_key(|f| (f.line, f.col));
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn contract_calls_and_distinct_holes_are_preserved() {
        let src = "fn predicate() -> Bool { todo() }\nfn main() -> Unit requires predicate() { if true { todo() } else { todo() } }";
        let (items, diags) = crate::check_source(src);
        assert!(diags.is_empty(), "{diags:?}");
        let findings = super::findings(src, &items.unwrap());
        assert_eq!(findings.len(), 3);
        assert!(findings.iter().all(|f| f.reachable));
        assert_eq!(findings[0].chains, vec![vec!["main", "predicate", "todo"]]);
        assert_ne!(findings[1].col, findings[2].col);
    }
}
