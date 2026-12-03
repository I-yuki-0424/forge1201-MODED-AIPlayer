//! `aipserver run`: lays out a server directory around a jar and becomes the JVM (docs/proposed/FABRIC-ENGINE-v1.md section 2).
//!
//! Normal mode only (owner 2026-12-03): the wrapped jar is the game, at vanilla's clock of 20 ticks/s or a faster `--tps` (vanilla's
//! `/tick rate`, set once at start by the aipserver mod), and `/tick` or Carpet change it afterwards. Fast test runs are the Rust engine's
//! (tools/sim serve), which takes no Java mods.
//!
//! The launcher writes eula.txt and server.properties (defaults below, `--prop` over them, keys it does not name kept), links the mods
//! into `mods/` (symlinks only: a regular file there is the owner's and stays), copies a pristine world in when there is none, then
//! `exec`s java: the JVM gets SIGTERM directly and saves the world on its own shutdown hook.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "usage: aipserver run --jar JAR --dir DIR [--java PATH] [--heap 3G] [--tps N (>= 20)] [--mods DIR]... [--mod JAR]... \
[--control-mod JAR] [--world-from DIR] [--prop key=value]... [--jvm-arg ARG]... [--dry-run]";

/// The properties a wrapped test-profile server starts with (docker/tw/compose.yaml's environment, loopback, RCON on).
const DEFAULTS: &[(&str, &str)] = &[
    ("server-ip", "127.0.0.1"),
    ("server-port", "25565"),
    ("online-mode", "false"),
    ("enforce-secure-profile", "false"),
    ("gamemode", "survival"),
    ("difficulty", "normal"),
    ("spawn-protection", "0"),
    ("view-distance", "10"),
    ("simulation-distance", "8"),
    ("max-tick-time", "-1"),
    ("allow-flight", "true"),
    ("network-compression-threshold", "256"),
    ("enable-rcon", "true"),
    ("rcon.port", "25575"),
];

#[derive(Debug, Default, PartialEq)]
struct Opts {
    jar: PathBuf,
    dir: PathBuf,
    java: String,
    heap: String,
    tps: Option<f64>,
    mods: Vec<PathBuf>,
    control_mod: Option<PathBuf>,
    world_from: Option<PathBuf>,
    props: Vec<(String, String)>,
    jvm_args: Vec<String>,
    dry_run: bool,
}

fn parse(a: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        java: "java".into(),
        heap: "3G".into(),
        ..Opts::default()
    };
    let mut mod_dirs = Vec::new();
    let mut i = 0;
    while i < a.len() {
        let flag = a[i].as_str();
        if flag == "--dry-run" {
            o.dry_run = true;
            i += 1;
            continue;
        }
        let v = a
            .get(i + 1)
            .cloned()
            .ok_or(format!("{flag} needs a value"))?;
        match flag {
            "--jar" => o.jar = v.into(),
            "--dir" => o.dir = v.into(),
            "--java" => o.java = v,
            "--heap" => {
                let ok = v.len() > 1
                    && v[..v.len() - 1].bytes().all(|b| b.is_ascii_digit())
                    && matches!(v.as_bytes()[v.len() - 1], b'M' | b'G');
                o.heap = if ok {
                    v
                } else {
                    return Err(format!("--heap: like 3G or 3000M, not {v}"));
                };
            }
            "--tps" => {
                let t: f64 = v.parse().map_err(|_| format!("--tps: a number, not {v}"))?;
                // owner 2026-12-03: mods only in normal mode, 20 ticks/s or more
                if !(20.0..=10000.0).contains(&t) {
                    return Err(format!("--tps: 20..10000 (normal mode), not {v}"));
                }
                o.tps = Some(t);
            }
            "--mods" => mod_dirs.push(PathBuf::from(v)),
            "--mod" => o.mods.push(v.into()),
            "--control-mod" => o.control_mod = Some(v.into()),
            "--world-from" => o.world_from = Some(v.into()),
            "--prop" => {
                let (k, val) = v
                    .split_once('=')
                    .ok_or(format!("--prop key=value, not {v}"))?;
                if k.is_empty() || k.contains(['\n', '\r', '=', ':']) || val.contains(['\n', '\r'])
                {
                    return Err(format!("--prop: bad key or value in {v}"));
                }
                o.props.push((k.into(), val.into()));
            }
            "--jvm-arg" => o.jvm_args.push(v),
            _ => return Err(format!("unknown {flag}")),
        }
        i += 2;
    }
    if o.jar.as_os_str().is_empty() || o.dir.as_os_str().is_empty() {
        return Err("--jar and --dir are required".into());
    }
    for d in mod_dirs {
        let mut jars: Vec<PathBuf> = fs::read_dir(&d)
            .map_err(|e| format!("--mods {}: {e}", d.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "jar"))
            .collect();
        jars.sort();
        o.mods.extend(jars);
    }
    if o.tps.is_some() && o.control_mod.is_none() {
        return Err(
            "--tps needs --control-mod (tools/aipserver-mod/build.sh prints its path)".into(),
        );
    }
    Ok(o)
}

/// server.properties: `old` (the file as it is) with the defaults for keys it lacks and `set` over everything; comments dropped, keys sorted.
fn properties(old: &str, set: &[(String, String)]) -> String {
    let mut m: BTreeMap<String, String> = old
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.to_string()))
        .collect();
    for (k, v) in DEFAULTS {
        m.entry(k.to_string()).or_insert_with(|| v.to_string());
    }
    for (k, v) in set {
        m.insert(k.clone(), v.clone());
    }
    m.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let t = e.file_type()?;
        if t.is_dir() {
            copy_tree(&src, &dst)?;
        } else if t.is_file() && e.file_name() != "session.lock" {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

fn prepare(o: &Opts) -> Result<Command, String> {
    let io = |what: &str, e: std::io::Error| format!("{what}: {e}");
    fs::create_dir_all(&o.dir).map_err(|e| io("dir", e))?;
    let jar = fs::canonicalize(&o.jar).map_err(|e| io(&format!("jar {}", o.jar.display()), e))?;
    fs::write(o.dir.join("eula.txt"), "eula=true\n").map_err(|e| io("eula.txt", e))?;
    let pf = o.dir.join("server.properties");
    let old = fs::read_to_string(&pf).unwrap_or_default();
    // the RCON password from the environment (not argv, which `ps` shows): RCON_PASSWORD, as docker/tw's compose passes it
    let mut set = o.props.clone();
    if let Some(pw) = std::env::var("RCON_PASSWORD")
        .ok()
        .filter(|p| !p.is_empty() && !p.contains(['\n', '\r']))
    {
        set.push(("rcon.password".into(), pw));
    }
    let props = properties(&old, &set);
    if props.contains("enable-rcon=true")
        && !props
            .lines()
            .any(|l| l.starts_with("rcon.password=") && l.len() > 14)
    {
        // RCON without a password is refused: the password comes from the caller (--prop rcon.password=..., e.g. from a 0600 env file)
        return Err(
            "enable-rcon=true needs RCON_PASSWORD in the environment (or --prop enable-rcon=false)"
                .into(),
        );
    }
    fs::write(&pf, props).map_err(|e| io("server.properties", e))?;
    let md = o.dir.join("mods");
    fs::create_dir_all(&md).map_err(|e| io("mods", e))?;
    for e in fs::read_dir(&md).map_err(|e| io("mods", e))?.flatten() {
        if e.file_type().is_ok_and(|t| t.is_symlink()) {
            fs::remove_file(e.path()).map_err(|e| io("mods: old link", e))?;
        }
    }
    for m in o.mods.iter().chain(o.control_mod.iter()) {
        let src = fs::canonicalize(m).map_err(|e| io(&format!("mod {}", m.display()), e))?;
        let name = src.file_name().ok_or("mod without a file name")?;
        let dst = md.join(name);
        if dst.exists() {
            return Err(format!(
                "mods/{} exists as a regular file: remove it or drop --mod",
                name.to_string_lossy()
            ));
        }
        symlink(&src, &dst).map_err(|e| io("mods: link", e))?;
    }
    if let Some(w) = &o.world_from {
        let level = o.dir.join("world");
        if !level.join("level.dat").exists() {
            copy_tree(w, &level).map_err(|e| io(&format!("world from {}", w.display()), e))?;
        }
    }
    let mut c = Command::new(&o.java);
    c.current_dir(&o.dir)
        .arg(format!("-Xms{}", o.heap))
        .arg(format!("-Xmx{}", o.heap))
        .args(&o.jvm_args);
    if let Some(t) = o.tps {
        c.arg(format!("-Daipserver.tps={t}"));
    }
    c.arg("-jar").arg(jar).arg("nogui");
    Ok(c)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) != Some("run") {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let cmd = parse(&a[1..]).and_then(|o| prepare(&o).map(|c| (o.dry_run, c)));
    match cmd {
        Ok((true, c)) => println!("{c:?}"),
        Ok((false, mut c)) => {
            let e = c.exec();
            eprintln!("aipserver: exec {:?}: {e}", c.get_program());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("aipserver: {e}\n{USAGE}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn tps_below_twenty_is_refused() {
        let base = [
            "--jar",
            "x.jar",
            "--dir",
            "d",
            "--control-mod",
            "m.jar",
            "--tps",
        ];
        assert!(parse(&s(&[&base[..], &["19.9"]].concat())).is_err());
        assert_eq!(
            parse(&s(&[&base[..], &["60"]].concat())).unwrap().tps,
            Some(60.0)
        );
        assert!(parse(&s(&["--jar", "x.jar", "--dir", "d", "--tps", "40"])).is_err());
        // no control mod
    }

    #[test]
    fn properties_keep_unknown_keys_and_override() {
        let p = properties(
            "# c\nlevel-seed=7\ndifficulty=hard\n",
            &[("difficulty".into(), "peaceful".into())],
        );
        assert!(p.contains("level-seed=7\n"));
        assert!(p.contains("difficulty=peaceful\n"));
        assert!(p.contains("server-ip=127.0.0.1\n"));
        assert!(!p.contains('#'));
    }

    #[test]
    fn bad_props_and_heap_are_refused() {
        assert!(parse(&s(&["--jar", "x", "--dir", "d", "--prop", "a\n=b"])).is_err());
        assert!(parse(&s(&["--jar", "x", "--dir", "d", "--heap", "3g;x"])).is_err());
    }
}
