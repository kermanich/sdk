//! `kermanich-conform <socket of the engine> --cases <folder>`
use kermanich_conform::{Remote, check, load};
use std::{path::Path, process::ExitCode};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [socket, flag, folder] = args.as_slice() else {
        eprintln!("usage: kermanich-conform <socket of the engine> --cases <folder>");
        return ExitCode::from(2);
    };
    if flag != "--cases" {
        eprintln!("`{flag}` is not known, only --cases");
        return ExitCode::from(2);
    }
    let cases = match load(Path::new(folder)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let engine = Remote(socket.into());
    let mut bad = false;
    for (case, world) in cases {
        match check(&engine, &*world, &case).await {
            Ok(f) if f.is_empty() => println!("{}/{}: all checks passed", case.kind, case.name),
            Ok(findings) => {
                bad = true;
                findings.iter().for_each(|f| println!("{}/{}: {f}", case.kind, case.name));
            }
            Err(e) => {
                bad = true;
                println!("{}/{}: {e}", case.kind, case.name);
            }
        }
    }
    ExitCode::from(bad as u8)
}
