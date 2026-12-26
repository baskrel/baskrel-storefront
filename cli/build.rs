// Compile a closed list of application files. Never walk a developer's working
// tree or copy their local data, Git history, credentials or build products.
use std::{env, fs, path::Path};
use toml_edit::DocumentMut;

/// The version and Core revision a new shop starts from, read from the
/// manifest it is given so the record cannot drift from the pins.
fn starter_record(manifest: &Path) -> String {
    let manifest: DocumentMut = fs::read_to_string(manifest).unwrap().parse().unwrap();
    let version = manifest["package"]["version"]
        .as_str()
        .expect("starter version");
    let revision = |name: &str| {
        manifest["dependencies"][name]["rev"]
            .as_str()
            .unwrap_or_else(|| panic!("Pin {name} to a revision"))
    };
    let core = revision("baskrel-catalog");
    assert_eq!(
        core,
        revision("baskrel-values"),
        "Pin one Baskrel Core revision"
    );
    format!(
        "# Written once, when this shop was created. It is not updated afterwards.\n\
         created_with_starter = {version:?}\n\
         created_with_core_revision = {core:?}\n"
    )
}

fn main() {
    let mut entries = String::from("&[\n");
    let cli = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = cli.parent().unwrap().canonicalize().unwrap();
    let out = env::var_os("OUT_DIR").unwrap();
    let record = Path::new(&out).join("baskrel-starter.toml");
    fs::write(&record, starter_record(&root.join("Cargo.toml"))).unwrap();
    println!("cargo:rerun-if-changed=template-files.txt");
    let mut files: Vec<_> = include_str!("template-files.txt")
        .lines()
        .map(|name| (name, root.join(name)))
        .collect();
    // Shops get their own rules, not the ones for running this template.
    files.push(("AGENTS.md", root.join("cli/shop-AGENTS.md")));
    for (name, source) in files {
        println!("cargo:rerun-if-changed={}", source.display());
        assert!(
            source.is_file() && source.canonicalize().unwrap() == source,
            "Expected regular template file {name}"
        );
        entries.push_str(&format!("({name:?}, include_bytes!({source:?})),\n"));
    }
    entries.push_str(&format!(
        "(\"baskrel-starter.toml\", include_bytes!({record:?})),\n]"
    ));
    fs::write(Path::new(&out).join("template.rs"), entries).unwrap();
}
