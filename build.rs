use std::{env, fs, path::PathBuf};

fn main() {
    let (page, files) = sprig_compiler::compile_file("ui/index.html".as_ref())
        .expect("Failed to compile ui/index.html");
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    if let Err(err) = page.validate_strict() {
        panic!("Strict UI validation failed: {err}");
    }
    let code = page
        .reactive_rust()
        .expect("Failed to generate reactive Rust UI code");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing")).join("ui.rs");
    fs::write(out, code).expect("Failed to write generated ui.rs");
}
