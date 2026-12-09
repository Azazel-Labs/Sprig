//! `cargo run -p sprig-capi-gen` writes `crates/sprig-capi/include/sprig.h` from sprig-capi's sources;
//! `-- --check` writes nothing and fails when the committed header isn't what it would write. `-- --list` prints
//! the header's functions.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let path = crate_dir.join("include").join("sprig.h");
    let header = match sprig_capi_gen::header(&crate_dir.join("src")) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("sprig-capi-gen: {e}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        for f in sprig_capi_gen::functions(&header) {
            println!("{f}");
        }
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check") {
        let committed = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        if committed != header {
            eprintln!(
                "sprig-capi-gen: {} isn't what sprig-capi's sources make: run `cargo run -p sprig-capi-gen` and commit it",
                path.display()
            );
            return ExitCode::FAILURE;
        }
        println!("{} is current", path.display());
        return ExitCode::SUCCESS;
    }
    if let Err(e) = std::fs::create_dir_all(crate_dir.join("include")).and_then(|()| std::fs::write(&path, &header)) {
        eprintln!("sprig-capi-gen: can't write {}: {e}", path.display());
        return ExitCode::FAILURE;
    }
    println!("wrote {}", path.display());
    ExitCode::SUCCESS
}
