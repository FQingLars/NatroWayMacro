use std::{env, fs, path::PathBuf};
fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let mut out = String::from("pub const SCRIPTS: &[(&str,&str)] = &[\n");
    for dir in ["paths", "patterns"] {
        println!("cargo:rerun-if-changed={dir}");
        let mut files: Vec<_> = fs::read_dir(root.join(dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        for p in files {
            if p.extension().is_some_and(|x| x == "json") {
                let key =
                    format!("{dir}/{}", p.file_stem().unwrap().to_str().unwrap()).to_lowercase();
                let relative = p.strip_prefix(&root).unwrap();
                out.push_str(&format!(
                    "({key:?},include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", {relative:?}))),\n"
                ));
            }
        }
    }
    out.push_str("];");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("scripts.rs"),
        out,
    )
    .unwrap();
}
