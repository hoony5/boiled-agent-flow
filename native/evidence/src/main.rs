use std::io::{self, Read};
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if args == ["--help"] || args == ["-h"] {
            println!("{}", boiled_evidence_core::cli::help());
            return std::process::ExitCode::SUCCESS;
        }
        return match boiled_evidence_core::cli::run(&args) {
            Ok(value) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).expect("JSON value")
                );
                if args[0] == "fixture" && value["result"]["status"] != "complete_pairs" {
                    std::process::ExitCode::from(1)
                } else {
                    std::process::ExitCode::SUCCESS
                }
            }
            Err(reason) => {
                println!(
                    "{}",
                    serde_json::json!({"status":"blocked","reason":reason})
                );
                std::process::ExitCode::from(2)
            }
        };
    }
    let mut input = Vec::new();
    if let Err(e) = io::stdin()
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut input)
    {
        eprintln!("input: {e}");
        return std::process::ExitCode::from(2);
    }
    let response = boiled_evidence_core::respond(&input);
    let ok = response["ok"] == true;
    println!("{response}");
    if ok {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(2)
    }
}
