use tato_host::{args, Host};

args! { struct Greet { name: String } }
args! { struct Add { left: i64, right: i64 } }

fn greet(args: Greet) -> Result<String, String> {
    Ok(format!("Hello, {}!", args.name))
}

fn add(args: Add) -> Result<i64, &'static str> {
    args.left.checked_add(args.right).ok_or("sum out of range")
}

fn main() -> std::io::Result<()> {
    let mut host = Host::default();
    host.register("greet", "Greet a visitor.", "rust", greet);
    host.register("add", "Add two integers.", "rust", add);
    if std::env::args().nth(1).as_deref() == Some("--declarations") {
        print!("{}", host.declarations());
        Ok(())
    } else {
        host.serve()
    }
}
