//! Register Rust functions, emit their tato declarations and serve them over stdin/stdout.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::{self, BufRead, Write};

/// The corresponding tato type. For a record, provide its name and declare it in tato.
pub trait TatoType {
    const NAME: &'static str;
}

impl TatoType for i64 {
    const NAME: &'static str = "Int";
}
impl TatoType for String {
    const NAME: &'static str = "Text";
}
impl TatoType for bool {
    const NAME: &'static str = "Bool";
}
impl TatoType for () {
    const NAME: &'static str = "Unit";
}

/// Named parameters in call order.
pub trait Args: DeserializeOwned {
    const PARAMS: &'static [(&'static str, &'static str)];
}

/// Define a serde argument struct and its tato parameters together.
/// The calling crate needs serde with the derive feature.
#[macro_export]
macro_rules! args {
    ($vis:vis struct $name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        $vis struct $name { $(pub $field: $ty),* }

        impl $crate::Args for $name {
            const PARAMS: &'static [(&'static str, &'static str)] =
                &[$((stringify!($field), <$ty as $crate::TatoType>::NAME)),*];
        }
    };
}

struct Function {
    declaration: String,
    call: Box<dyn FnMut(Value) -> Result<Value, String>>,
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "fn")]
    name: String,
    args: Value,
}

#[derive(Default)]
pub struct Host {
    functions: BTreeMap<String, Function>,
}

impl Host {
    /// Supply a tato identifier, a one-line doc and the effects inside uses {...}.
    /// Panics if a name is registered twice.
    pub fn register<A, R, E>(&mut self, name: &str, doc: &str, effects: &str, mut f: impl FnMut(A) -> Result<R, E> + 'static)
    where
        A: Args,
        R: TatoType + Serialize,
        E: Display,
    {
        assert!(!self.functions.contains_key(name), "duplicate extern {name}");
        let params = A::PARAMS.iter().map(|(key, ty)| format!("{key}: {ty}")).collect::<Vec<_>>().join(", ");
        let declaration = format!("/// {doc}\nextern fn {name}({params}) -> {} uses {{{effects}}}\n", R::NAME);
        let call = Box::new(move |args| {
            let args = serde_json::from_value(args).map_err(|e| e.to_string())?;
            let result = f(args).map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        });
        self.functions.insert(name.to_owned(), Function { declaration, call });
    }

    /// Emit declarations in name order. The caller supplies effect and record definitions.
    pub fn declarations(&self) -> String {
        self.functions.values().map(|f| f.declaration.as_str()).collect::<Vec<_>>().join("\n")
    }

    fn dispatch(&mut self, value: Value) -> Result<Value, String> {
        if !value["id"].is_u64() {
            return Err("expected an unsigned request id".into());
        }
        if !value["args"].is_object() {
            return Err("expected named arguments".into());
        }
        let request: Request = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let function = self.functions.get_mut(&request.name).ok_or_else(|| format!("unknown extern {}", request.name))?;
        (function.call)(request.args)
    }

    pub fn serve(&mut self) -> io::Result<()> {
        self.serve_io(io::stdin().lock(), io::stdout().lock())
    }

    /// Answer each line immediately. A malformed line without a usable id gets a null id.
    pub fn serve_io(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in input.lines() {
            let reply = match serde_json::from_str::<Value>(&line?) {
                Ok(value) => {
                    let id = value["id"].as_u64();
                    match self.dispatch(value) {
                        Ok(result) => json!({"id": id, "ok": result}),
                        Err(error) => json!({"id": id, "err": error}),
                    }
                }
                Err(error) => json!({"id": null, "err": error.to_string()}),
            };
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
        Ok(())
    }
}
