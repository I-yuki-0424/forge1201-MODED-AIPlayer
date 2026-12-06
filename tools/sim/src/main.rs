use forgeaip_sim::{export, replay, run, serve};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rest = &args[2.min(args.len())..];
    let res = match args.get(1).map(|s| s.as_str()) {
        Some("export") => export::run(rest),
        Some("run") => run::run(rest),
        Some("replay") => replay::run(rest),
        Some("compare") => replay::run_compare(rest),
        Some("serve") => serve::run(rest),
        Some("dt") => serve::dt::run(rest),
        _ => Err("usage: forgeaip-sim export|run|replay|compare|serve|dt ...".to_string()),
    };
    if let Err(e) = res { eprintln!("forgeaip-sim: {}", e); std::process::exit(2); }
}
