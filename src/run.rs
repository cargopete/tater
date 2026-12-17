use std::process::ExitCode;

pub fn run(file: &str, src: &str, items: &[tato::ast::Item], native: Option<&dyn tato::interp::Native>) -> ExitCode {
    let mut it = tato::interp::Interp::new(src, items);
    it.echo = true;
    it.native = native;
    match it.run_main() {
        Ok(v) => {
            if v != tato::interp::Value::Unit {
                println!("=> {}", v.debug());
            }
            ExitCode::SUCCESS
        }
        Err(d) => {
            eprintln!("{}", tato::diag::render_human(&d, file, src));
            ExitCode::from(1)
        }
    }
}
