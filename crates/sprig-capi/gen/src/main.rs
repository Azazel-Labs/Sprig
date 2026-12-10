//! `cargo run -p sprig-capi-gen` writes `crates/sprig-capi/include/sprig.h` from sprig-capi's sources, and the
//! HLSL math of the paint and effect shaders, `crates/sprig-capi/shaders/sprig_paint.hlsl` and `sprig_fx.hlsl`,
//! from their WGSL; `-- --check` writes nothing and fails when a committed file isn't what it would write.
//! `-- --list` prints the header's functions.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let outputs = match sprig_capi_gen::outputs(&crate_dir) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("sprig-capi-gen: {e}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        for f in sprig_capi_gen::functions(&outputs[0].1) {
            println!("{f}");
        }
        return ExitCode::SUCCESS;
    }
    let check = args.iter().any(|a| a == "--check");
    let mut failed = false;
    for (path, contents) in &outputs {
        if check {
            let committed = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
            if committed == *contents {
                println!("{} is current", path.display());
            } else {
                eprintln!(
                    "sprig-capi-gen: {} isn't what sprig-capi's sources make: run `cargo run -p sprig-capi-gen` and commit it",
                    path.display()
                );
                failed = true;
            }
            continue;
        }
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, contents));
        match written {
            Ok(()) => println!("wrote {}", path.display()),
            Err(e) => {
                eprintln!("sprig-capi-gen: can't write {}: {e}", path.display());
                failed = true;
            }
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
