//! Print the content hash (ruix-tree-v1) of each path argument.
fn main() {
    for path in std::env::args_os().skip(1) {
        let path = std::path::PathBuf::from(path);
        match ruix_substitute::archive::tree_hash(&path) {
            Ok(hash) => println!("{hash} {}", path.display()),
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                std::process::exit(1);
            }
        }
    }
}
