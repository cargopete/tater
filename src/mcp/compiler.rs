//! Workspace-scoped compiler tools. Compiler diagnostics are data, even on a failed check.
use crate::ast::Item;
use crate::diag::{to_json, Applicability, Diag, LineMap};
use serde_json::{json, Value as Json};
use std::path::Path;

const TOOLS: [(&str, &str); 7] = [
    ("check", "Check a file and return diagnostics and a summary."),
    ("fix", "Preview safe duplicate fixes and remaining diagnostics. Set apply to true to write."),
    ("view", "Render the checked program's human view."),
    ("test", "Run the checked program's tests with contracts enabled."),
    ("explain", "Explain a diagnostic code."),
    ("query", "Find top-level declarations by exact name, or list all declarations."),
    ("ast", "Return the parsed syntax tree with byte spans."),
];

pub(super) fn schemas() -> Json {
    let tools: Vec<_> = TOOLS
        .iter()
        .map(|(name, description)| {
            let required = if *name == "explain" { "code" } else { "path" };
            let mut properties = json!({(required): {"type":"string"}});
            match *name {
                "fix" => properties["apply"] = json!({"type":"boolean","default":false}),
                "query" => properties["name"] = json!({"type":"string"}),
                _ => {}
            }
            json!({"name":name,"description":description,"inputSchema":{
                "type":"object","properties":properties,"required":[required],"additionalProperties":false
            }, "outputSchema":output_schema(name)})
        })
        .collect();
    json!({"tools":tools})
}

fn output_schema(name: &str) -> Json {
    let report = json!({"type":"object","required":["diagnostics","summary"],"properties":{
        "diagnostics":{"type":"array","items":{"type":"object"}},"summary":{"type":"object"}
    }});
    let (field, kind) = match name {
        "check" => return report,
        "fix" => {
            let mut schema = report;
            schema["required"] = json!(["diagnostics", "summary", "fixes", "written"]);
            schema["properties"]["fixes"] = json!({"type":"array","items":{"type":"object"}});
            schema["properties"]["written"] = json!({"type":"boolean"});
            return schema;
        }
        "explain" => {
            return json!({"type":"object","required":["code","explanation"],
            "properties":{"code":{"type":"string"},"explanation":{"type":"string"}}})
        }
        "ast" => ("items", "array"),
        "query" => ("matches", "array"),
        "view" => ("view", "string"),
        "test" => ("tests", "array"),
        _ => unreachable!(),
    };
    json!({"type":"object","anyOf":[report,{"required":[field],"properties":{(field):{"type":kind}}}]})
}

pub(super) fn call(root: &Path, name: &str, args: Json) -> Option<Result<Json, String>> {
    if !TOOLS.iter().any(|(tool, _)| *tool == name) {
        return None;
    }
    Some(run(root, name, args))
}

fn run(root: &Path, name: &str, mut args: Json) -> Result<Json, String> {
    let args = args.as_object_mut().ok_or("expected an arguments object")?;
    let key = if name == "explain" { "code" } else { "path" };
    let Some(Json::String(value)) = args.remove(key) else { return Err(format!("expected a string `{}`", key)) };
    let apply = match (name, args.get("apply")) {
        ("fix", Some(Json::Bool(b))) => *b,
        ("fix", Some(_)) => return Err("expected a boolean `apply`".into()),
        _ => false,
    };
    let filter = args.get("name").and_then(Json::as_str);
    if args.keys().any(|k| !(name == "fix" && k == "apply" || name == "query" && k == "name" && filter.is_some())) {
        return Err("unexpected tool arguments".into());
    }
    if name == "explain" {
        let explanation = crate::explain::render(&value).ok_or("unknown diagnostic code")?;
        return Ok(json!({"code":value,"explanation":explanation}));
    }

    let path = root.join(&value).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(root) || !path.is_file() || path.extension().is_none_or(|ext| ext != "tato") {
        return Err("expected a .tato file inside the workspace".into());
    }
    let file = Path::new(&value).file_name().unwrap().to_str().unwrap();
    let src = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if name == "fix" {
        return fix(&path, file, &src, apply);
    }
    let (items, diags) = crate::check_source(&src);
    let Some(items) = items else { return Ok(report(file, &src, &diags)) };
    match name {
        "ast" => Ok(json!({"items":items})),
        "query" => {
            let matches: Vec<_> = items
                .iter()
                .filter_map(|item| {
                    let (kind, name, span) = match item {
                        Item::Fn(f) => (if f.tool { "tool" } else { "fn" }, &f.name, f.name_span),
                        Item::Type(t) => ("type", &t.name, t.name_span),
                        Item::Machine(m) => ("machine", &m.name, m.name_span),
                        Item::Rule(r) => ("rule", &r.name, r.span),
                        Item::Test(t) => ("test", &t.name, t.span),
                    };
                    filter.is_none_or(|s| s == name).then(|| json!({"kind":kind,"name":name,"span":span}))
                })
                .collect();
            Ok(json!({"matches":matches}))
        }
        "view" if diags.is_empty() => Ok(json!({"view":crate::view::render(&src, &items, false)})),
        "test" if diags.is_empty() => {
            let lm = LineMap::new(&src);
            let results = crate::run_tests(&src, &items);
            let failed = results.iter().filter(|r| r.result.is_err()).count();
            let tests: Vec<_> = results
                .iter()
                .map(|r| match &r.result {
                    Ok(()) => json!({"test":r.name,"status":"pass"}),
                    Err(d) => json!({"test":r.name,"status":"fail","diagnostic":to_json(d,file,&lm)}),
                })
                .collect();
            Ok(json!({"tests":tests,"summary":{"passed":tests.len()-failed,"failed":failed,"ok":failed==0}}))
        }
        _ => Ok(report(file, &src, &diags)),
    }
}

fn report(file: &str, src: &str, diags: &[Diag]) -> Json {
    let lm = LineMap::new(src);
    let diagnostics: Vec<_> = diags.iter().map(|d| to_json(d, file, &lm)).collect();
    json!({"diagnostics":diagnostics,"summary":{"errors":diags.len(),"warnings":0,"ok":diags.is_empty()}})
}

fn fix(path: &Path, file: &str, src: &str, apply: bool) -> Result<Json, String> {
    // Safe alone includes E0301 grants. Use only direct duplicate repairs, never
    // recovery's combined edits, which can include unrelated signature changes.
    let diags = crate::parser::parse(src).map(|items| crate::check::check(src, &items)).unwrap_or_default();
    let candidates: Vec<_> = diags.iter().filter(|d| d.code == "E0207").filter_map(|d| crate::fix::best(d, Applicability::Safe)).collect();
    let (fixed, taken) = crate::fix::apply(src, &candidates);
    let lm = LineMap::new(src);
    let fixes: Vec<_> = taken
        .iter()
        .map(|&i| {
            let f = candidates[i];
            let edits: Vec<_> = f.edits.iter().map(|e| lm.jedit(e)).collect();
            json!({"code":"E0207","title":f.title,"applicability":f.applicability.as_str(),"edits":edits})
        })
        .collect();
    let mut result = report(file, &fixed, &crate::check_source(&fixed).1);
    result["fixes"] = json!(fixes);
    let write = apply && src != fixed;
    if write {
        std::fs::write(path, fixed).map_err(|e| e.to_string())?;
    }
    result["written"] = json!(write);
    Ok(result)
}
