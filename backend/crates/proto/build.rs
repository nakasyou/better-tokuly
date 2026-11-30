//! Compiles the `.proto` packages this build asked for into Rust.
//!
//! Every directory `<repo>/proto/tokuly/<package>` has a Cargo feature of the
//! same name. `buf build` produces a descriptor set of the enabled packages
//! (so buf.yaml stays the single source of truth for the module layout) and
//! `connectrpc-build` turns it into buffa message types plus Connect RPC
//! service traits and, behind the `client` feature, clients. The same
//! descriptor set gives `protovalidate-buffa` the `buf.validate` rules, which
//! it turns into `Validate` impls (docs/validation.md).
//!
//! Only the enabled packages are inputs of the build: editing a `.proto` of
//! a package nobody in a build uses recompiles nothing in that build.
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    env,
    path::{Path, PathBuf},
    process::Command,
};

use buffa::{ExtensionSet as _, Message as _};
use buffa_codegen::generated::{
    compiler::CodeGeneratorRequest,
    descriptor::{DescriptorProto, FileDescriptorProto, FileDescriptorSet},
};
use protoc_gen_protovalidate_buffa::{emit, scan};
use protovalidate_buffa_protos::buf::validate::__buffa::ext::{FIELD, MESSAGE, ONEOF};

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

/// The `.proto` files below `dir`, as paths relative to `root`, sorted.
fn collect(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, root, out);
        } else if path.extension().is_some_and(|e| e == "proto") {
            let rel = path.strip_prefix(root).unwrap();
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The packages a `.proto` file imports (`import "tokuly/<package>/...";`).
fn imports(file: &Path) -> Vec<String> {
    let source = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("import \"tokuly/"))
        .filter_map(|rest| rest.split('/').next())
        .map(str::to_owned)
        .collect()
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    // TOKULY_PROTO_ROOT lets container builds point at a copied proto tree.
    let repo_root = env::var("TOKULY_PROTO_ROOT").map(PathBuf::from).unwrap_or_else(|_| manifest_dir.join("../../.."));
    let proto_dir = repo_root.join("proto");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let descriptor = out_dir.join("tokuly.binpb");

    // What this script reads: buf.yaml and buf.lock, the directories of the enabled
    // packages (below) and a few variables. Nothing else may be declared: see
    // `emit_rerun_directives` at the end.
    println!("cargo:rerun-if-changed={}", repo_root.join("buf.yaml").display());
    println!("cargo:rerun-if-changed={}", repo_root.join("buf.lock").display());
    println!("cargo:rerun-if-env-changed=TOKULY_PROTO_ROOT");
    println!("cargo:rerun-if-env-changed=BUF");
    // The generator's limit on descriptor size (for very large schemas).
    println!("cargo:rerun-if-env-changed=BUFFA_ELEMENT_MEMORY_LIMIT");

    let packages = enabled_packages();
    let mut files = Vec::new();
    for package in &packages {
        let dir = proto_dir.join("tokuly").join(package);
        assert!(dir.is_dir(), "feature `{package}` has no proto package: {} does not exist", dir.display());
        println!("cargo:rerun-if-changed={}", dir.display());
        let first = files.len();
        collect(&dir, &proto_dir, &mut files);
        // The generated code of a package names the types it imports, so
        // those packages have to be part of the build as well.
        for file in &files[first..] {
            for import in imports(&proto_dir.join(file)) {
                assert!(
                    packages.contains(&import),
                    "{file} imports the `{import}` package: add \"{import}\" to the `{package}` feature in backend/crates/proto/Cargo.toml"
                );
            }
        }
    }

    if packages.is_empty() {
        // Nothing asked for: `lib.rs` still includes these two.
        std::fs::write(out_dir.join("_tokuly.rs"), "").expect("cannot write to OUT_DIR");
        std::fs::write(out_dir.join("tokuly_descriptor.bin"), "").expect("cannot write to OUT_DIR");
        std::fs::write(out_dir.join("_validate.rs"), "").expect("cannot write to OUT_DIR");
        std::fs::write(out_dir.join("accepted.txt"), "").expect("cannot write to OUT_DIR");
        return;
    }

    let buf = env::var("BUF").unwrap_or_else(|_| "buf".into());
    let mut build = Command::new(&buf);
    build.current_dir(&repo_root).args(["build", "--as-file-descriptor-set", "-o"]).arg(&descriptor);
    for package in &packages {
        // Limits the build to these packages and whatever they import.
        build.arg("--path").arg(format!("proto/tokuly/{package}"));
    }
    let status =
        build.status().unwrap_or_else(|e| panic!("failed to run `{buf}` (install buf: https://buf.build): {e}"));
    assert!(status.success(), "`buf build` failed");

    connectrpc_build::Config::new()
        .descriptor_set(&descriptor)
        // The generator would declare the descriptor set as an input of the
        // build. This script has just written it, so cargo would find it
        // newer than the build on every run, and recompile this crate and
        // everything above it each time cargo is invoked.
        .emit_rerun_directives(false)
        .files(&files)
        .emit_descriptor_set("tokuly_descriptor.bin")
        .include_file("_tokuly.rs")
        // Nothing in the workspace calls the API as a Connect client, so the
        // generated clients are compiled only on request.
        .gate_client_feature(true)
        .compile()
        .expect("protobuf code generation failed");

    validators(&descriptor, &files, &out_dir);
}

/// Writes the `Validate` impls `#[connect_impl]` calls on the requests of the
/// services that have rules (in a file that imports `buf/validate`), one
/// `<package>.validate.rs` per package, and `_validate.rs`, which puts each
/// of them next to its package's messages. Responses are never validated.
///
/// A message with a rule in it or below it gets a validator from
/// protovalidate-buffa, and so does every message it holds, since that
/// validator calls theirs. The other requests have nothing to check: their
/// views get an impl that accepts them, and no validator is compiled for
/// them or for what they hold.
fn validators(descriptor: &Path, files: &[String], out_dir: &Path) {
    let bytes = std::fs::read(descriptor).expect("cannot read the descriptor set");
    let set = FileDescriptorSet::decode_from_slice(&bytes).expect("invalid descriptor set");
    let Requests { checked, accepted } = Requests::of(&set.file, files);
    let request = CodeGeneratorRequest { file_to_generate: files.to_vec(), proto_file: set.file, ..Default::default() };
    let mut messages = scan::gather(&request).expect("cannot read the buf.validate rules");
    messages.retain(|message| checked.contains(&message.proto_name));
    let options = emit::Options { packaging: false, file_per_package: true, ..Default::default() };
    let generated = emit::render_with_options(&messages, &options).expect("validator generation failed");

    // package (`tokuly.notify.v1`) -> the source of its validators
    let mut packages: BTreeMap<String, String> = BTreeMap::new();
    for file in generated {
        let (Some(name), Some(content)) = (file.name, file.content) else { continue };
        let package = name.strip_suffix(".validate.rs").expect("a validator file").to_owned();
        packages.insert(package, content);
    }
    for (package, message) in &accepted {
        let source = packages.entry(package.clone()).or_insert_with(|| "use super::*;\n".to_owned());
        source.push_str(&format!(
            "impl ::protovalidate_buffa::Validate for __buffa::view::{message}View<'_> {{\n    fn validate(&self) -> ::core::result::Result<(), ::protovalidate_buffa::ValidationError> {{\n        Ok(())\n    }}\n}}\n"
        ));
    }
    // For `tokuly-proto`'s tests, which check that none of them has a rule.
    let names: String = accepted.iter().map(|(package, message)| format!("{package}.{message}\n")).collect();
    std::fs::write(out_dir.join("accepted.txt"), names).expect("cannot write to OUT_DIR");
    for (package, source) in &packages {
        std::fs::write(out_dir.join(format!("{package}.validate.rs")), source).expect("cannot write to OUT_DIR");
    }
    let modules: String = packages
        .keys()
        .map(|package| {
            let path = package.replace('.', "::");
            format!(
                "#[allow(unused_imports)]\npub mod {module} {{\n    use crate::{{tokuly, {path}::*}};\n    include!(concat!(env!(\"OUT_DIR\"), \"/{package}.validate.rs\"));\n}}\n",
                module = package.replace('.', "_"),
            )
        })
        .collect();
    std::fs::write(out_dir.join("_validate.rs"), modules).expect("cannot write to OUT_DIR");
}

/// The messages of the requests to validate (full names, `tokuly.notify.v1.MarkReadRequest`).
struct Requests {
    /// Messages with a rule in them or in a message below them, and every
    /// message they hold.
    checked: HashSet<String>,
    /// The other requests, as (package, message): nothing in them to check.
    accepted: BTreeSet<(String, String)>,
}

impl Requests {
    fn of(all: &[FileDescriptorProto], files: &[String]) -> Self {
        let mut messages: BTreeMap<String, &DescriptorProto> = BTreeMap::new();
        fn collect<'a>(prefix: &str, list: &'a [DescriptorProto], into: &mut BTreeMap<String, &'a DescriptorProto>) {
            for message in list {
                let name = format!("{prefix}.{}", message.name.as_deref().unwrap_or_default());
                collect(&name, &message.nested_type, into);
                into.insert(name, message);
            }
        }
        for file in all {
            collect(file.package.as_deref().unwrap_or_default(), &file.message_type, &mut messages);
        }
        // The messages a message holds, in fields, lists, map values and oneofs.
        let held = |name: &str| -> Vec<String> {
            let fields = messages.get(name).map(|message| message.field.as_slice()).unwrap_or_default();
            fields
                .iter()
                .filter_map(|field| field.type_name.as_deref())
                .map(|t| t.trim_start_matches('.').to_owned())
                .collect()
        };

        // (package, input) of every RPC of a file with rules.
        let inputs: Vec<(String, String)> = all
            .iter()
            .filter(|file| files.iter().any(|name| file.name.as_deref() == Some(name.as_str())))
            .filter(|file| file.dependency.iter().any(|d| d == "buf/validate/validate.proto"))
            .flat_map(|file| {
                let package = file.package.clone().unwrap_or_default();
                let methods = file.service.iter().flat_map(|service| &service.method);
                methods.filter_map(move |method| {
                    Some((package.clone(), method.input_type.as_deref()?.trim_start_matches('.').to_owned()))
                })
            })
            .collect();
        let reachable = closure(inputs.iter().map(|(_, name)| name.clone()), &held);

        // A message is checked when it has a rule, or holds a checked message.
        let mut checked: HashSet<String> = reachable
            .iter()
            .filter(|name| messages.get(name.as_str()).is_some_and(|m| has_rules(m)))
            .cloned()
            .collect();
        loop {
            let more: Vec<String> = reachable
                .iter()
                .filter(|name| !checked.contains(*name) && held(name).iter().any(|inner| checked.contains(inner)))
                .cloned()
                .collect();
            if more.is_empty() {
                break;
            }
            checked.extend(more);
        }
        // An input nested in another message lives in a module of that
        // message's: protovalidate-buffa knows the path, so it writes the impl.
        let nested = inputs.iter().filter(|(package, name)| name[package.len() + 1..].contains('.'));
        let start: Vec<String> = checked.into_iter().chain(nested.map(|(_, name)| name.clone())).collect();
        // A validator calls the validators of every message it holds, rules or not.
        let checked = closure(start, &held);
        let accepted = inputs
            .into_iter()
            .filter(|(_, name)| !checked.contains(name))
            .map(|(package, name)| {
                let message = name[package.len() + 1..].to_owned();
                (package, message)
            })
            .collect();
        Self { checked, accepted }
    }
}

/// `start` and every message reachable from it through `held`.
fn closure(start: impl IntoIterator<Item = String>, held: &dyn Fn(&str) -> Vec<String>) -> HashSet<String> {
    let mut pending: Vec<String> = start.into_iter().collect();
    let mut reached = HashSet::new();
    while let Some(name) = pending.pop() {
        if reached.insert(name.clone()) {
            pending.extend(held(&name));
        }
    }
    reached
}

/// Whether a message carries `buf.validate` rules of its own: on itself, a
/// field or a oneof.
fn has_rules(message: &DescriptorProto) -> bool {
    message.options.as_option().is_some_and(|o| o.extension(&MESSAGE).is_some())
        || message.field.iter().any(|f| f.options.as_option().is_some_and(|o| o.extension(&FIELD).is_some()))
        || message.oneof_decl.iter().any(|d| d.options.as_option().is_some_and(|o| o.extension(&ONEOF).is_some()))
}
