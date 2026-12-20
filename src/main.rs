use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage: vice [--json] run [<file.vc>] [args...]");
    eprintln!("       vice [--json] check [<file.vc>]");
    eprintln!("       vice [--json] build [<file.vc>] [-o <output>]");
    eprintln!("       vice [--json] test [<file.vc>]");
    eprintln!("       vice fmt [--check] [<file.vc>]");
    eprintln!("       vice --version");
    eprintln!("with no <file.vc>, commands use the vice.toml entry; fmt formats the project src/*.vc");
    ExitCode::from(2)
}

fn print_diags(diags: &[vice::Diag], json: bool) {
    for d in diags {
        if json {
            eprintln!("{}", d.to_json());
        } else {
            eprintln!("{d}");
        }
    }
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

    if rest.is_empty() {
        return usage();
    }
    let cmd = rest[0].as_str();
    let path;
    let mut output: Option<String> = None;
    let mut prog_args: Vec<String> = Vec::new();
    let mut fmt_check = false;
    let mut fmt_manifest = false;
    let mut build_manifest_name: Option<String> = None;

    let manifest_for = |needed: bool| -> Option<vice::manifest::Manifest> {
        if !needed {
            return None;
        }
        match vice::manifest::manifest_details(Path::new(".")) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("error: {e}");
                None
            }
        }
    };

    match cmd {
        "run" => {
            if rest.len() >= 2 {
                path = rest[1].clone();
                prog_args = rest[2..].to_vec();
            } else if let Some(m) = manifest_for(true) {
                path = m.entry.to_string_lossy().to_string();
            } else {
                return usage();
            }
        }
        "check" => {
            if rest.len() == 2 {
                path = rest[1].clone();
            } else if rest.len() == 1 {
                if let Some(m) = manifest_for(true) {
                    path = m.entry.to_string_lossy().to_string();
                } else {
                    return usage();
                }
            } else {
                return usage();
            }
        }
        "build" => {
            if rest.len() == 1 {
                if let Some(m) = manifest_for(true) {
                    path = m.entry.to_string_lossy().to_string();
                    build_manifest_name = Some(m.name.clone());
                } else {
                    return usage();
                }
            } else if rest.len() == 2 {
                path = rest[1].clone();
            } else if rest.len() == 3 && rest[1] == "-o" {
                if let Some(m) = manifest_for(true) {
                    path = m.entry.to_string_lossy().to_string();
                    output = Some(rest[2].clone());
                } else {
                    return usage();
                }
            } else if rest.len() == 4 && rest[2] == "-o" {
                path = rest[1].clone();
                output = Some(rest[3].clone());
            } else {
                return usage();
            }
        }
        "fmt" => {
            if rest.len() == 2 && rest[1] == "--check" {
                if let Some(m) = manifest_for(true) {
                    path = m.root.to_string_lossy().to_string();
                    fmt_check = true;
                    fmt_manifest = true;
                } else {
                    return usage();
                }
            } else if rest.len() == 2 {
                path = rest[1].clone();
            } else if rest.len() == 3 && rest[1] == "--check" {
                fmt_check = true;
                path = rest[2].clone();
            } else if rest.len() == 1 {
                if let Some(m) = manifest_for(true) {
                    path = m.root.to_string_lossy().to_string();
                    fmt_manifest = true;
                } else {
                    return usage();
                }
            } else {
                return usage();
            }
        }
        "test" => {
            if rest.len() == 2 {
                path = rest[1].clone();
            } else if rest.len() == 1 {
                if let Ok(m) = vice::manifest::manifest_details(Path::new(".")) {
                    path = m.entry.to_string_lossy().to_string();
                } else if Path::new("main.vc").exists() {
                    path = "main.vc".into();
                } else if Path::new("src/main.vc").exists() {
                    path = "src/main.vc".into();
                } else {
                    return usage();
                }
            } else {
                return usage();
            }
        }
        _ => return usage(),
    }

    if cmd == "fmt" {
        let mut files: Vec<PathBuf> = Vec::new();
        if fmt_manifest {
            let src_dir = Path::new(&path).join("src");
            if let Ok(rd) = std::fs::read_dir(&src_dir) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if p.extension().is_some_and(|e| e == "vc") {
                        files.push(p);
                    }
                }
            }
            if files.is_empty() {
                files.push(Path::new(&path).join("src/main.vc"));
            }
            files.sort();
        } else {
            files.push(PathBuf::from(&path));
        }
        let mut changed = false;
        for f in &files {
            let src = match std::fs::read_to_string(f) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: cannot read `{}`: {e}", f.display());
                    return ExitCode::from(2);
                }
            };
            let formatted = vice::format::format_source(&src);
            if formatted != src {
                changed = true;
                if !fmt_check {
                    if let Err(e) = std::fs::write(f, formatted) {
                        eprintln!("error: cannot write `{}`: {e}", f.display());
                        return ExitCode::from(2);
                    }
                }
            }
        }
        if fmt_check && changed {
            eprintln!("error: formatting differences found");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }

    if let Err(e) = std::fs::read_to_string(&path) {
        eprintln!("error: cannot read `{path}`: {e}");
        return ExitCode::from(2);
    }
    let entry_path = Path::new(&path);

    match cmd {
        "check" => match vice::check_file_report(entry_path) {
            Ok(warnings) => {
                print_diags(&warnings, json);
                ExitCode::SUCCESS
            }
            Err(diags) => {
                print_diags(&diags, json);
                ExitCode::from(1)
            }
        },
        "build" => {
            match vice::check_file_report(entry_path) {
                Ok(warnings) => print_diags(&warnings, json),
                Err(diags) => {
                    print_diags(&diags, json);
                    return ExitCode::from(1);
                }
            }
            let out_path: PathBuf = match output {
                Some(p) => PathBuf::from(p),
                None => match build_manifest_name {
                    Some(n) => PathBuf::from(n),
                    None => Path::new(&path)
                        .file_stem()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from("a.out")),
                },
            };
            match vice::build_file(entry_path, &out_path) {
                Ok(()) => ExitCode::SUCCESS,
                Err(vice::BuildError::Diags(diags)) => {
                    print_diags(&diags, json);
                    ExitCode::from(1)
                }
                Err(vice::BuildError::Backend(e)) => {
                    eprintln!("error: {e}");
                    ExitCode::from(2)
                }
            }
        }
        "run" => match {
            match vice::check_file_report(entry_path) {
                Ok(warnings) => {
                    print_diags(&warnings, json);
                    vice::run_file_native_args(entry_path, &prog_args, json)
                }
                Err(diags) => Err(vice::BuildError::Diags(diags)),
            }
        } {
            Ok(code) => ExitCode::from(code as u8),
            Err(vice::BuildError::Diags(diags)) => {
                print_diags(&diags, json);
                ExitCode::from(1)
            }
            Err(vice::BuildError::Backend(e)) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        },
        "test" => match {
            match vice::check_file_report_with(entry_path, false) {
                Ok(warnings) => {
                    print_diags(&warnings, json);
                    vice::test_file(entry_path, json)
                }
                Err(diags) => Err(vice::BuildError::Diags(diags)),
            }
        } {
            Ok(code) => ExitCode::from(code as u8),
            Err(vice::BuildError::Diags(diags)) => {
                print_diags(&diags, json);
                ExitCode::from(1)
            }
            Err(vice::BuildError::Backend(e)) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        },
        _ => unreachable!(),
    }
}
