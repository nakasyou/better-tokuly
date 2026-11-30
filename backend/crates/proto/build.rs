//! Puts the enabled proto packages together: each is a Cargo feature of the
//! same name, and the crate of that package (`packages/<package>`, see
//! `tokuly-proto-codegen`). `_tokuly.rs` mounts them under `tokuly` and the
//! short aliases, and `tokuly_descriptor.bin` describes all of them.
//!
//! `realtime` is generated here, not in a crate of its own: the envelope's
//! methods (`src/envelope.rs`) are inherent methods of its messages, which
//! only the crate defining them may add.
use std::{env, fmt::Write as _, path::PathBuf};

use tokuly_proto_codegen::{Protos, crate_of, generate, modules, validate_modules};

/// Features of this crate that are not proto packages.
const OTHER_FEATURES: &[&str] = &["client"];

/// The proto packages whose Cargo feature is enabled, sorted.
fn enabled_packages() -> Vec<String> {
    let mut packages: Vec<String> = env::vars()
        .filter_map(|(name, _)| name.strip_prefix("CARGO_FEATURE_").map(str::to_ascii_lowercase))
        .filter(|feature| !OTHER_FEATURES.contains(&feature.as_str()))
        .collect();
    packages.sort();
    packages
}

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let descriptor = out_dir.join("tokuly_descriptor.bin");
    let packages = enabled_packages();
    if packages.is_empty() {
        // Nothing asked for: `lib.rs` still includes these two.
        std::fs::write(out_dir.join("_tokuly.rs"), "").expect("cannot write to OUT_DIR");
        std::fs::write(&descriptor, "").expect("cannot write to OUT_DIR");
        return;
    }
    let protos = Protos::find();
    protos.declare_inputs();
    for package in &packages {
        protos.files(package);
    }
    protos.build(&packages, &descriptor);

    let mut tree = String::from("pub mod tokuly {\n");
    for package in packages.iter().filter(|package| *package != "realtime") {
        writeln!(tree, "    pub use ::{}::tokuly::{package};", crate_of(package)).unwrap();
    }
    if packages.iter().any(|package| package == "realtime") {
        generate(&protos, "realtime", &protos.imports("realtime"), &descriptor, &out_dir);
        tree.push_str(&modules("realtime"));
        tree.push_str("}\n");
        tree.push_str(&validate_modules("realtime"));
    } else {
        tree.push_str("}\n");
    }
    for package in &packages {
        writeln!(tree, "pub use tokuly::{package}::v1 as {package};").unwrap();
    }
    std::fs::write(out_dir.join("_tokuly.rs"), tree).expect("cannot write to OUT_DIR");
}
