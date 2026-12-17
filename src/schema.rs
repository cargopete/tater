//! The JSON boundary for `tool`s: JSON Schema derived from tato types, and the
//! encoding and decoding of values. Assumes the program checked clean.
//!
//! Encoding: Int, Bool and Text map to themselves, Unit and `None` to null, `Some(x)` to x,
//! records to objects, lists to arrays, machine states and payload-free variants to their
//! name, `V(x)` to `{"V": x}` and `V(x, y)` to `{"V": [x, y]}`. `Option` fields and
//! parameters may also be omitted.

use crate::ast::*;
use crate::interp::Value;
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, HashMap};

pub struct Types<'a> {
    decls: HashMap<&'a str, &'a TypeDecl>,
    machines: HashMap<&'a str, &'a Machine>,
}

type Defs = BTreeMap<String, Json>;

impl<'a> Types<'a> {
    pub fn new(items: &'a [Item]) -> Types<'a> {
        let mut decls = HashMap::new();
        let mut machines = HashMap::new();
        for it in items {
            match it {
                Item::Type(t) => {
                    decls.insert(t.name.as_str(), t);
                }
                Item::Machine(m) => {
                    machines.insert(m.name.as_str(), m);
                }
                _ => {}
            }
        }
        Types { decls, machines }
    }

    fn schema(&self, t: &TypeExpr, defs: &mut Defs) -> Json {
        match t.name.as_str() {
            "Int" => json!({"type": "integer"}),
            "Bool" => json!({"type": "boolean"}),
            "Text" => json!({"type": "string"}),
            "Unit" => json!({"type": "null"}),
            "List" => json!({"type": "array", "items": self.schema(&t.args[0], defs)}),
            "Option" => json!({"anyOf": [self.schema(&t.args[0], defs), {"type": "null"}]}),
            "Result" => json!({"oneOf": [tagged("Ok", self.schema(&t.args[0], defs)), tagged("Err", self.schema(&t.args[1], defs))]}),
            name => {
                if !defs.contains_key(name) {
                    // Placeholder first, so a recursive type refers to itself instead of looping.
                    defs.insert(name.to_string(), Json::Null);
                    let body = self.def_body(name, defs);
                    defs.insert(name.to_string(), body);
                }
                json!({"$ref": format!("#/$defs/{}", name)})
            }
        }
    }

    fn def_body(&self, name: &str, defs: &mut Defs) -> Json {
        let (mut body, doc) = if let Some(m) = self.machines.get(name) {
            (json!({"type": "string", "enum": m.states.iter().map(|s| s.0.clone()).collect::<Vec<_>>()}), &m.doc)
        } else {
            let d = self.decls[name];
            let body = match &d.body {
                TypeBody::Record(fields) => {
                    let mut props = Map::new();
                    let mut required = vec![];
                    for f in fields {
                        props.insert(f.name.clone(), self.schema(&f.ty, defs));
                        if f.ty.name != "Option" {
                            required.push(f.name.clone());
                        }
                    }
                    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
                }
                TypeBody::Sum(vs) if vs.iter().all(|v| v.fields.is_empty()) => {
                    json!({"type": "string", "enum": vs.iter().map(|v| v.name.clone()).collect::<Vec<_>>()})
                }
                TypeBody::Sum(vs) => {
                    let alts: Vec<Json> = vs
                        .iter()
                        .map(|v| match v.fields.as_slice() {
                            [] => json!({"const": v.name}),
                            [one] => tagged(&v.name, self.schema(one, defs)),
                            many => {
                                let items: Vec<Json> = many.iter().map(|t| self.schema(t, defs)).collect();
                                let n = items.len();
                                tagged(&v.name, json!({"type": "array", "prefixItems": items, "minItems": n, "maxItems": n}))
                            }
                        })
                        .collect();
                    json!({"oneOf": alts})
                }
            };
            (body, &d.doc)
        };
        if !doc.is_empty() {
            body["description"] = Json::String(doc.join("\n"));
        }
        body
    }

    /// An MCP-shaped tool descriptor: `name`, `description`, `inputSchema`, and
    /// `outputSchema` when the (Ok) result is a record, since MCP requires an object there.
    pub fn tool_descriptor(&self, f: &FnDecl) -> Json {
        let mut defs = Defs::new();
        let mut props = Map::new();
        let mut required = vec![];
        for p in &f.params {
            props.insert(p.name.clone(), self.schema(&p.ty, &mut defs));
            if p.ty.name != "Option" {
                required.push(p.name.clone());
            }
        }
        for requirement in &f.requires {
            lift_requirement(requirement, &mut props);
        }
        let mut input = json!({"type": "object", "properties": props, "required": required, "additionalProperties": false});
        with_defs(&mut input, defs);
        let mut d = json!({"name": f.name, "description": f.doc.join("\n"), "inputSchema": input});
        let ok = if f.ret.name == "Result" { &f.ret.args[0] } else { &f.ret };
        if self.decls.get(ok.name.as_str()).is_some_and(|t| matches!(t.body, TypeBody::Record(_))) {
            let mut defs = Defs::new();
            self.schema(ok, &mut defs);
            let mut out = defs[&ok.name].clone();
            let self_ref = format!("\"#/$defs/{}\"", ok.name);
            if !serde_json::to_string(&defs).unwrap().contains(&self_ref) {
                defs.remove(&ok.name);
            }
            with_defs(&mut out, defs);
            d["outputSchema"] = out;
        }
        if f.declared_effects().is_empty() {
            d["annotations"] = json!({"readOnlyHint": true, "idempotentHint": true, "openWorldHint": false});
        }
        d
    }

    /// Decode a JSON value as type `t`. Errors name the JSON path, e.g. `$.items[1].qty`.
    pub fn decode(&self, t: &TypeExpr, j: &Json, path: &str) -> Result<Value, String> {
        let bad = |want: &str| Err(format!("at `{}`: expected {}, found {}", path, want, describe(j)));
        match t.name.as_str() {
            "Int" => j.as_i64().map(Value::Int).map_or_else(|| bad("Int (a whole number that fits in 64 bits)"), Ok),
            "Bool" => j.as_bool().map(Value::Bool).map_or_else(|| bad("Bool"), Ok),
            "Text" => j.as_str().map(|s| Value::Text(s.to_string())).map_or_else(|| bad("Text"), Ok),
            "Unit" if j.is_null() => Ok(Value::Unit),
            "Unit" => bad("null"),
            "List" => match j.as_array() {
                Some(xs) => {
                    xs.iter().enumerate().map(|(i, x)| self.decode(&t.args[0], x, &format!("{}[{}]", path, i))).collect::<Result<_, _>>().map(Value::List)
                }
                None => bad("an array"),
            },
            "Option" if j.is_null() => Ok(Value::Variant("None".into(), vec![])),
            "Option" => Ok(Value::Variant("Some".into(), vec![self.decode(&t.args[0], j, path)?])),
            "Result" => match single_key(j) {
                Some(("Ok", x)) => Ok(Value::Variant("Ok".into(), vec![self.decode(&t.args[0], x, &format!("{}.Ok", path))?])),
                Some(("Err", x)) => Ok(Value::Variant("Err".into(), vec![self.decode(&t.args[1], x, &format!("{}.Err", path))?])),
                _ => bad("{\"Ok\": ...} or {\"Err\": ...}"),
            },
            name if self.machines.contains_key(name) => {
                let m = self.machines[name];
                match j.as_str() {
                    Some(s) if m.states.iter().any(|st| st.0 == s) => Ok(Value::Variant(s.to_string(), vec![])),
                    _ => bad(&format!("a `{}` state ({})", name, names(m.states.iter().map(|s| &s.0)))),
                }
            }
            name => match &self.decls[name].body {
                TypeBody::Record(fields) => {
                    let Some(obj) = j.as_object() else { return bad(&format!("a `{}` object", name)) };
                    if let Some(k) = obj.keys().find(|k| !fields.iter().any(|f| f.name == **k)) {
                        return Err(format!("at `{}`: `{}` has no field `{}`", path, name, k));
                    }
                    let mut vs = vec![];
                    for f in fields {
                        let fp = format!("{}.{}", path, f.name);
                        let v = match obj.get(&f.name) {
                            Some(x) => self.decode(&f.ty, x, &fp)?,
                            None if f.ty.name == "Option" => Value::Variant("None".into(), vec![]),
                            None => return Err(format!("at `{}`: missing field `{}` of `{}`", path, f.name, name)),
                        };
                        vs.push((f.name.clone(), v));
                    }
                    vs.sort_by(|a, b| a.0.cmp(&b.0));
                    Ok(Value::Record(name.to_string(), vs))
                }
                TypeBody::Sum(vs) => {
                    let (tag, payload) = match (j.as_str(), single_key(j)) {
                        (Some(s), _) => (s, None),
                        (None, Some((k, x))) => (k, Some(x)),
                        _ => return bad(&format!("a `{}` variant ({})", name, names(vs.iter().map(|v| &v.name)))),
                    };
                    let Some(v) = vs.iter().find(|v| v.name == tag) else {
                        return Err(format!("at `{}`: `{}` is not a variant of `{}` ({})", path, tag, name, names(vs.iter().map(|v| &v.name))));
                    };
                    let vp = format!("{}.{}", path, tag);
                    let args = match (v.fields.as_slice(), payload) {
                        ([], None) => vec![],
                        ([one], Some(x)) => vec![self.decode(one, x, &vp)?],
                        (many, Some(Json::Array(xs))) if many.len() > 1 && xs.len() == many.len() => {
                            many.iter().zip(xs).enumerate().map(|(i, (t, x))| self.decode(t, x, &format!("{}[{}]", vp, i))).collect::<Result<_, _>>()?
                        }
                        (fs, _) => {
                            let want = match fs.len() {
                                0 => format!("\"{}\"", tag),
                                1 => format!("{{\"{}\": <value>}}", tag),
                                n => format!("{{\"{}\": [{} values]}}", tag, n),
                            };
                            return Err(format!("at `{}`: variant `{}` is written {}", path, tag, want));
                        }
                    };
                    Ok(Value::Variant(tag.to_string(), args))
                }
            },
        }
    }
}

// Only direct parameter comparisons are lifted; other expressions remain runtime contracts.
fn lift_requirement(expr: &Expr, props: &mut Map<String, Json>) {
    let ExprKind::Binary(op, lhs, rhs) = &expr.kind else { return };
    if matches!(op, BinOp::And) {
        lift_requirement(lhs, props);
        lift_requirement(rhs, props);
        return;
    }
    let literal = |e: &Expr| match &e.kind {
        ExprKind::Int(n) => Some(*n),
        ExprKind::Unary(UnOp::Neg, inner) => match inner.kind {
            ExprKind::Int(n) => n.checked_neg(),
            _ => None,
        },
        _ => None,
    };
    let (target, n, op) = if let Some(n) = literal(rhs) {
        (lhs, n, *op)
    } else if let Some(n) = literal(lhs) {
        let reversed = match op {
            BinOp::Gt => BinOp::Lt,
            BinOp::Ge => BinOp::Le,
            BinOp::Lt => BinOp::Gt,
            BinOp::Le => BinOp::Ge,
            _ => return,
        };
        (rhs, n, reversed)
    } else {
        return;
    };
    let (name, length) = match &target.kind {
        ExprKind::Var(name) => (name, None),
        ExprKind::Call(callee, args) => {
            let ExprKind::Field(module, method) = &callee.kind else { return };
            let ExprKind::Var(module) = &module.kind else { return };
            let [arg] = args.as_slice() else { return };
            let ExprKind::Var(name) = &arg.kind else { return };
            if method != "len" {
                return;
            }
            match module.as_str() {
                "text" => (name, Some(("string", "minLength", "maxLength"))),
                "list" => (name, Some(("array", "minItems", "maxItems"))),
                _ => return,
            }
        }
        _ => return,
    };
    let Some(property) = props.get_mut(name) else { return };
    let (key, value, lower) = if let Some((ty, min, max)) = length {
        if property["type"] != ty {
            return;
        }
        let (bound, lower) = match op {
            BinOp::Gt => (i128::from(n) + 1, true),
            BinOp::Ge => (i128::from(n), true),
            BinOp::Lt => (i128::from(n) - 1, false),
            BinOp::Le => (i128::from(n), false),
            _ => return,
        };
        if !lower && bound < 0 {
            *property = json!(false);
            return;
        }
        (if lower { min } else { max }, json!(bound.max(0) as u64), lower)
    } else {
        if property["type"] != "integer" {
            return;
        }
        match op {
            BinOp::Gt => ("exclusiveMinimum", json!(n), true),
            BinOp::Ge => ("minimum", json!(n), true),
            BinOp::Lt => ("exclusiveMaximum", json!(n), false),
            BinOp::Le => ("maximum", json!(n), false),
            _ => return,
        }
    };
    let replace = property.get(key).is_none_or(|old| {
        let old = old.as_number().unwrap().as_i128().unwrap();
        let new = value.as_number().unwrap().as_i128().unwrap();
        if lower {
            new > old
        } else {
            new < old
        }
    });
    if replace {
        property[key] = value;
    }
}

/// Encode a value. Value-directed: `Some`, `None`, `Ok` and `Err` are reserved variant names.
pub fn encode(v: &Value) -> Json {
    match v {
        Value::Int(i) => json!(i),
        Value::Bool(b) => json!(b),
        Value::Text(s) => json!(s),
        Value::Unit => Json::Null,
        Value::List(xs) => Json::Array(xs.iter().map(encode).collect()),
        Value::Record(_, fs) => Json::Object(fs.iter().map(|(k, v)| (k.clone(), encode(v))).collect()),
        Value::Variant(n, args) => match (n.as_str(), args.as_slice()) {
            ("None", []) => Json::Null,
            ("Some", [x]) => encode(x),
            (_, []) => json!(n),
            (_, [x]) => json!({n: encode(x)}),
            (_, xs) => json!({n: xs.iter().map(encode).collect::<Vec<_>>()}),
        },
    }
}

/// Schema of `{"<tag>": inner}`.
fn tagged(tag: &str, inner: Json) -> Json {
    json!({"type": "object", "properties": {tag: inner}, "required": [tag], "additionalProperties": false})
}

fn with_defs(schema: &mut Json, defs: Defs) {
    if !defs.is_empty() {
        schema["$defs"] = Json::Object(defs.into_iter().collect());
    }
}

fn single_key(j: &Json) -> Option<(&str, &Json)> {
    let o = j.as_object()?;
    if o.len() == 1 {
        o.iter().next().map(|(k, v)| (k.as_str(), v))
    } else {
        None
    }
}

fn names<'s>(it: impl Iterator<Item = &'s String>) -> String {
    it.map(|s| format!("`{}`", s)).collect::<Vec<_>>().join(", ")
}

fn describe(j: &Json) -> String {
    let kind = match j {
        Json::Null => "null",
        Json::Bool(_) => "a boolean",
        Json::Number(_) => "a number",
        Json::String(_) => "a string",
        Json::Array(_) => "an array",
        Json::Object(_) => "an object",
    };
    let mut text = j.to_string();
    if text.len() > 40 {
        text = format!("{}...", text.chars().take(37).collect::<String>());
    }
    format!("{} {}", kind, text)
}
