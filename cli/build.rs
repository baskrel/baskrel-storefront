// Compile a closed list of application files. Never walk a developer's working
// tree or copy their local data, Git history, credentials or build products.
use std::{env, fs, path::Path};

fn main() {
    let mut entries = String::from("&[\n");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap();
    println!("cargo:rerun-if-changed=template-files.txt");
    for name in include_str!("template-files.txt").lines() {
        let source = root.join(name);
        println!("cargo:rerun-if-changed={}", source.display());
        assert!(
            source.is_file() && source.canonicalize().unwrap() == source,
            "Expected regular template file {name}"
        );
        entries.push_str(&format!("({name:?}, include_bytes!({source:?})),\n"));
    }
    entries.push(']');
    let out = env::var_os("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("template.rs"), entries).unwrap();
}
