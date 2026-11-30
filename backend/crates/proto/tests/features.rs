//! The feature table in `Cargo.toml` and the package crates follow the proto
//! tree: one feature and one crate (`packages/<package>`) per package, each
//! depending on exactly the packages its `.proto` files import.
//!
//! A package crate missing what it imports fails in its build script, but
//! only the crates somebody builds are ever tried; this checks all of them.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

type Table = BTreeMap<String, BTreeSet<String>>;

/// The `[features]` table of this crate's manifest (one feature per line).
fn manifest_features() -> Table {
    let manifest = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let section = manifest.split("\n[features]\n").nth(1).expect("Cargo.toml has a [features] table");
    let section = section.split("\n[").next().unwrap();
    section
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (name, list) =
                line.split_once(" = [").unwrap_or_else(|| panic!("keep each feature on one line: `{line}`"));
            let list = list.strip_suffix(']').unwrap_or_else(|| panic!("keep each feature on one line: `{line}`"));
            let enables =
                list.split(',').map(|item| item.trim().trim_matches('"').to_owned()).filter(|item| !item.is_empty());
            (name.to_owned(), enables.collect())
        })
        .collect()
}

fn proto_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            proto_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "proto") {
            out.push(path);
        }
    }
}

/// Every package under `proto/tokuly` with the packages its files import.
fn proto_packages() -> Table {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto/tokuly");
    let mut packages = Table::new();
    for entry in fs::read_dir(&root).unwrap().map(Result::unwrap).filter(|entry| entry.path().is_dir()) {
        let package = entry.file_name().to_string_lossy().into_owned();
        let mut files = Vec::new();
        proto_files(&entry.path(), &mut files);
        let imports = files
            .iter()
            .flat_map(|file| fs::read_to_string(file).unwrap().lines().map(str::to_owned).collect::<Vec<_>>())
            .filter_map(|line| {
                line.trim().strip_prefix("import \"tokuly/").and_then(|rest| rest.split('/').next().map(str::to_owned))
            })
            .filter(|import| *import != package)
            .collect();
        packages.insert(package, imports);
    }
    packages
}

/// The `[features]` table of `tokuly-proto`, without the package crates
/// (`dep:tokuly-proto-<package>`), which [`each_package_has_its_crate`]
/// checks.
fn feature_packages(features: &Table) -> Table {
    features
        .iter()
        .map(|(name, enables)| {
            (name.clone(), enables.iter().filter(|item| !item.starts_with("dep:")).cloned().collect())
        })
        .collect()
}

/// The crates under `packages/` with the package crates each depends on
/// (`tokuly-proto-common` is `common`).
fn package_crates() -> Table {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages");
    let mut crates = Table::new();
    for entry in fs::read_dir(&root).unwrap().map(Result::unwrap).filter(|entry| entry.path().is_dir()) {
        let manifest = fs::read_to_string(entry.path().join("Cargo.toml")).unwrap();
        let package = entry.file_name().to_string_lossy().into_owned();
        assert!(
            manifest.contains(&format!("\nname = \"tokuly-proto-{package}\"\n")),
            "packages/{package} is the crate tokuly-proto-{package}"
        );
        let dependencies = manifest.split("\n[dependencies]\n").nth(1).expect("a [dependencies] table");
        let dependencies = dependencies.split("\n[").next().unwrap();
        let imports = dependencies
            .lines()
            .filter_map(|line| line.strip_prefix("tokuly-proto-")?.split_once(' ').map(|(name, _)| name.to_owned()))
            .collect();
        crates.insert(package, imports);
    }
    crates
}

#[test]
fn the_feature_table_mirrors_the_proto_imports() {
    let mut features = manifest_features();
    assert!(!features.contains_key("default"), "no default features: every crate says which packages it uses");
    let client = features.remove("client").expect("a `client` feature");
    let crates = package_crates();
    let every_client: BTreeSet<String> =
        crates.keys().map(|package| format!("tokuly-proto-{package}?/client")).collect();
    assert_eq!(
        client, every_client,
        "`client` gates the generated clients of every package crate and enables no package"
    );
    let packages = proto_packages();
    for (package, enables) in &features {
        let own: BTreeSet<String> = enables.iter().filter(|item| item.starts_with("dep:")).cloned().collect();
        let expected = if crates.contains_key(package) {
            BTreeSet::from([format!("dep:tokuly-proto-{package}")])
        } else {
            BTreeSet::new()
        };
        assert_eq!(own, expected, "feature `{package}` enables the package's crate and no other");
    }
    let features = feature_packages(&features);
    for (package, imports) in &packages {
        let enabled =
            features.get(package).unwrap_or_else(|| panic!("proto package `{package}` has no feature in Cargo.toml"));
        assert_eq!(
            enabled, imports,
            "feature `{package}` must list exactly the packages proto/tokuly/{package} imports"
        );
    }
    let unknown: Vec<&String> = features.keys().filter(|feature| !packages.contains_key(*feature)).collect();
    assert!(unknown.is_empty(), "features without a proto package: {unknown:?}");
}

/// `realtime` is generated in `tokuly-proto` itself (see build.rs); every
/// other package is a crate of its own.
#[test]
fn each_package_has_its_crate() {
    let crates = package_crates();
    for (package, imports) in proto_packages() {
        if package == "realtime" {
            assert!(!crates.contains_key(&package), "realtime is generated in tokuly-proto");
            continue;
        }
        let dependencies =
            crates.get(&package).unwrap_or_else(|| panic!("proto package `{package}` has no crate in packages/"));
        assert_eq!(
            *dependencies, imports,
            "tokuly-proto-{package} must depend on exactly the package crates proto/tokuly/{package} imports"
        );
    }
    let unknown: Vec<&String> = crates.keys().filter(|package| !proto_packages().contains_key(*package)).collect();
    assert!(unknown.is_empty(), "package crates without a proto package: {unknown:?}");
}
