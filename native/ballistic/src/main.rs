use std::io::{self, Read};
fn main() -> std::process::ExitCode {
    let mut input = Vec::new();
    if let Err(e) = io::stdin()
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut input)
    {
        eprintln!("input: {e}");
        return std::process::ExitCode::from(2);
    }
    let response = boiled_ballistic_core::respond(&input);
    let ok = response["ok"] == true;
    println!("{response}");
    if ok {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(2)
    }
}
