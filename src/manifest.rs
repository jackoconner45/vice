use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub entry: PathBuf,
    pub root: PathBuf,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

pub fn parse_manifest(src: &str, root: &Path) -> Result<Manifest, String> {
    let mut name = String::new();
    let mut version = String::new();
    let mut entry: Option<String> = None;
    for (lineno, raw) in src.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || (line.starts_with('[') && line.ends_with(']')) {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("vice.toml:{}: expected `key = value`", lineno + 1));
        };
        let key = k.trim();
        let val = unquote(v);
        match key {
            "name" => name = val,
            "version" => version = val,
            "entry" => entry = Some(val),
            "package.name" => name = val,
            "package.version" => version = val,
            "package.entry" => entry = Some(val),
            "edition" => {}
            _ => return Err(format!("vice.toml:{}: unknown key `{key}`", lineno + 1)),
        }
    }
    if name.is_empty() {
        return Err("vice.toml: missing `name`".into());
    }
    if version.is_empty() {
        return Err("vice.toml: missing `version`".into());
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return Err(format!("vice.toml: invalid semantic version `{version}`"));
    }
    let entry_rel = entry.unwrap_or_else(|| "src/main.vc".to_string());
    let entry_path = root.join(entry_rel);
    Ok(Manifest { name, version, entry: entry_path, root: root.to_path_buf() })
}

pub fn find_manifest(start: &Path) -> Option<Manifest> {
    let mut dir = start.to_path_buf();
    for _ in 0..8 {
        let path = dir.join("vice.toml");
        if path.is_file() {
            let src = std::fs::read_to_string(&path).ok()?;
            return parse_manifest(&src, &dir).ok();
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

pub fn manifest_details(start: &Path) -> Result<Manifest, String> {
    let mut dir = start.to_path_buf();
    for _ in 0..8 {
        let path = dir.join("vice.toml");
        if path.is_file() {
            let src = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
            return parse_manifest(&src, &dir);
        }
        if !dir.pop() {
            break;
        }
    }
    Err("no vice.toml manifest found".into())
}
