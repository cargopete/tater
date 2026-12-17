use super::*;
use Value::*;

pub(crate) fn pair(k: Value, v: Value) -> Value {
    Record("Pair".into(), vec![("key".into(), k), ("value".into(), v)])
}

fn option(x: Option<Value>) -> Value {
    match x {
        Some(v) => Variant("Some".into(), vec![v]),
        None => Variant("None".into(), vec![]),
    }
}

pub(super) fn call(span: Span, ns: &str, member: &str, mut args: Vec<Value>) -> R {
    let bad = || fail("E0406", span, format!("bad {ns}.{member}"));
    let first = if args.is_empty() { Unit } else { args.remove(0) };
    let rest = args.as_slice();
    Ok(match (ns, member, first, rest) {
        ("list", "range", Int(start), [Int(end)]) => {
            let mut xs = Vec::new();
            let len = usize::try_from(start.abs_diff(*end)).map_err(|_| bad())?;
            if start < *end {
                xs.try_reserve_exact(len).map_err(|_| bad())?;
                xs.extend((start..*end).map(Int));
            }
            List(xs)
        }
        ("list", op, List(mut xs), args) => {
            let bound = |i: i64| usize::try_from(i.max(0)).unwrap_or(usize::MAX).min(xs.len());
            match (op, args) {
                ("concat", [List(ys)]) => xs.extend_from_slice(ys),
                ("slice", [Int(a), Int(b)]) => return Ok(List(xs.get(bound(*a)..bound(*b)).unwrap_or_default().to_vec())),
                ("take", [Int(n)]) => xs.truncate(bound(*n)),
                ("drop", [Int(n)]) => return Ok(List(xs.split_off(bound(*n)))),
                ("set", [Int(i), v]) => {
                    if let Some(x) = usize::try_from(*i).ok().and_then(|i| xs.get_mut(i)) {
                        *x = v.clone()
                    }
                }
                ("reverse", []) => xs.reverse(),
                ("sort", []) => xs.sort(),
                ("sort_by_key", [Text(field)]) => {
                    // Record fields are stored in name order, so every row has the same index.
                    if let Some(Record(_, fields)) = xs.first() {
                        let i = fields.iter().position(|(k, _)| k == field).ok_or_else(bad)?;
                        fn key(row: &Value, i: usize) -> &Value {
                            let Record(_, fields) = row else { unreachable!() };
                            &fields[i].1
                        }
                        xs.sort_by(|a, b| key(a, i).cmp(key(b, i)));
                    }
                }
                ("contains", [x]) => return Ok(Bool(xs.contains(x))),
                ("index_of", [x]) => return Ok(option(xs.iter().position(|v| v == x).map(|i| Int(i as i64)))),
                ("unique", []) => {
                    let mut seen = BTreeSet::new();
                    xs.retain(|v| seen.insert(v.clone()));
                }
                ("flatten", []) => {
                    let mut out = vec![];
                    for x in xs {
                        let List(ys) = x else { return Err(bad()) };
                        out.extend(ys)
                    }
                    return Ok(List(out));
                }
                ("zip", [List(ys)]) => return Ok(List(xs.into_iter().zip(ys.iter().cloned()).map(|(k, v)| pair(k, v)).collect())),
                ("enumerate", []) => return Ok(List(xs.into_iter().enumerate().map(|(i, x)| pair(Int(i as i64), x)).collect())),
                ("sum", []) => {
                    let mut total = 0i64;
                    for x in xs {
                        let Int(i) = x else { return Err(bad()) };
                        total = total.checked_add(i).ok_or_else(|| fail("E0406", span, "integer overflow"))?;
                    }
                    return Ok(Int(total));
                }
                ("min", []) => return Ok(option(xs.into_iter().min())),
                ("max", []) => return Ok(option(xs.into_iter().max())),
                _ => return Err(bad()),
            }
            List(xs)
        }
        ("map", "empty", Unit, []) => Map(BTreeMap::new()),
        ("map", "from_list", List(xs), []) => {
            let mut m = BTreeMap::new();
            for x in xs {
                let Record(_, fs) = x else { return Err(bad()) };
                let mut fields = fs.into_iter();
                let (_, k) = fields.next().ok_or_else(bad)?;
                let (_, v) = fields.next().ok_or_else(bad)?;
                m.insert(k, v);
            }
            Map(m)
        }
        ("map", op, Map(mut m), args) => {
            match (op, args) {
                ("get", [k]) => return Ok(option(m.remove(k))),
                ("put", [k, v]) => {
                    m.insert(k.clone(), v.clone());
                }
                ("remove", [k]) => {
                    m.remove(k);
                }
                ("has", [k]) => return Ok(Bool(m.contains_key(k))),
                ("keys", []) => return Ok(List(m.into_keys().collect())),
                ("values", []) => return Ok(List(m.into_values().collect())),
                ("len", []) => return Ok(Int(m.len() as i64)),
                ("to_list", []) => return Ok(List(m.into_iter().map(|(k, v)| pair(k, v)).collect())),
                ("merge", [Map(other)]) => m.extend(other.clone()),
                _ => return Err(bad()),
            }
            Map(m)
        }
        ("set", "empty", Unit, []) => Set(BTreeSet::new()),
        ("set", op, Set(mut s), args) => {
            match (op, args) {
                ("add", [x]) => {
                    s.insert(x.clone());
                }
                ("remove", [x]) => {
                    s.remove(x);
                }
                ("has", [x]) => return Ok(Bool(s.contains(x))),
                ("union", [Set(t)]) => s.extend(t.iter().cloned()),
                ("intersect", [Set(t)]) => s.retain(|x| t.contains(x)),
                ("difference", [Set(t)]) => s.retain(|x| !t.contains(x)),
                ("to_list", []) => return Ok(List(s.into_iter().collect())),
                _ => return Err(bad()),
            }
            Set(s)
        }
        _ => return Err(bad()),
    })
}
