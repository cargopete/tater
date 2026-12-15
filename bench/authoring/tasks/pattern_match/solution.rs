use std::collections::BTreeSet;

/// Every position a match can end at when it starts at one of `starts`.
fn ends(pattern: &Pattern, input: &[i64], starts: BTreeSet<usize>) -> BTreeSet<usize> {
    let step = |starts: BTreeSet<usize>, symbol: Option<i64>| {
        starts.into_iter().filter(|&i| i < input.len() && symbol.is_none_or(|s| s == input[i])).map(|i| i + 1).collect()
    };
    match pattern {
        Pattern::Empty => starts,
        Pattern::Exactly(symbol) => step(starts, Some(*symbol)),
        Pattern::AnySymbol => step(starts, None),
        Pattern::Then(first, second) => ends(second, input, ends(first, input, starts)),
        Pattern::Either(left, right) => &ends(left, input, starts.clone()) | &ends(right, input, starts),
        Pattern::Repeat(inner) => {
            let mut reached = starts;
            loop {
                let more = &reached | &ends(inner, input, reached.clone());
                if more == reached {
                    return reached;
                }
                reached = more;
            }
        }
    }
}

pub fn matches(pattern: Pattern, input: Vec<i64>) -> bool {
    ends(&pattern, &input, BTreeSet::from([0])).contains(&input.len())
}

pub fn longest_prefix(pattern: Pattern, input: Vec<i64>) -> Option<i64> {
    ends(&pattern, &input, BTreeSet::from([0])).last().map(|&end| end as i64)
}
