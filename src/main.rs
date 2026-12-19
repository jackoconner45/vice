use std::io::Write;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage: vice [--json] <run|check> <file.vc>");
    eprintln!("       vice --version");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut i = 0;
    while i < args.len() && args[i] == "--json" {
        json = true;
        i += 1;
    }
    let rest = &args[i..];

    if rest.len() == 1 && rest[0] == "--version" {
        println!("vice {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if rest.len() != 2 || (rest[0] != "run" && rest[0] != "check") {
        return usage();
    }

    let (cmd, path) = (&rest[0], &rest[1]);
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read `{path}`: {e}");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout().lock();
    let result = if cmd == "run" {
        vice::run_source(&src, &mut out)
    } else {
        vice::check_source(&src)
    };
    let _ = out.flush();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(diags) => {
            for d in &diags {
                if json {
                    eprintln!("{}", d.to_json());
                } else {
                    eprintln!("{d}");
                }
            }
            ExitCode::from(1)
        }
    }
}
