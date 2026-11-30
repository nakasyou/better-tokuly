//! What the build scripts of the API crates share.
//!
//! Every proto package `proto/tokuly/<package>` is a crate of its own,
//! `tokuly-proto-<package>` (`backend/crates/proto/packages/<package>`),
//! which depends on the crates of the packages it imports. So a change to a
//! `.proto` recompiles its package and the packages importing it, and nothing
//! else; `tokuly-proto` puts them together under the paths the workspace
//! imports (`tokuly_proto::chat`).
//!
//! A package crate's build script calls [`package`]: `buf build` gives the
//! descriptors of the package and what it imports (so buf.yaml stays the
//! single source of truth for the module layout), `connectrpc-build` turns
//! the package's files into buffa message types plus Connect RPC service
//! traits and, behind the `client` feature, clients, with the imported
//! packages' types named in their own crates (`extern_path`), and
//! `protovalidate-buffa` turns the `buf.validate` rules into `Validate`
//! impls (docs/validation.md).
use std::{
    env,
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use buffa::Message as _;
use buffa_codegen::{
    CodeGenConfig,
    generated::{compiler::CodeGeneratorRequest, descriptor::FileDescriptorSet},
};
use protoc_gen_protovalidate_buffa::{emit, scan};

/// The build script of `tokuly-proto-<package>`: generates the package into
/// `OUT_DIR` with `_tokuly.rs`, which the crate's `lib.rs` includes.
pub fn package() {
    let name = env::var("CARGO_PKG_NAME").unwrap();
    let package = name.strip_prefix("tokuly-proto-").expect("a crate named tokuly-proto-<package>");
    let protos = Protos::find();
    protos.declare_inputs();
    let imports = protos.imports(package);
    let manifest_path = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("cannot read the crate's manifest");
    for import in &imports {
        assert!(
            manifest.contains(&format!("\ntokuly-proto-{import} = ")),
            "proto/tokuly/{package} imports the `{import}` package: add tokuly-proto-{import} to the dependencies in {}",
            manifest_path.display()
        );
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let descriptor = out_dir.join("tokuly.binpb");
    protos.build(&[package.to_owned()], &descriptor);
    generate(&protos, package, &imports, &descriptor, &out_dir);

    let mut tree = String::from("pub mod tokuly {\n");
    for import in &imports {
        writeln!(tree, "    pub use ::{}::tokuly::{import};", crate_of(import)).unwrap();
    }
    tree.push_str(&modules(package));
    tree.push_str("}\n");
    tree.push_str(&validate_modules(package));
    std::fs::write(out_dir.join("_tokuly.rs"), tree).expect("cannot write to OUT_DIR");
}

/// The proto tree: `<root>/proto`, next to `buf.yaml`.
pub struct Protos {
    root: PathBuf,
}

impl Protos {
    /// The repository the building crate is in (the first directory above
    /// it with a `buf.yaml`), or `TOKULY_PROTO_ROOT` (container builds point
    /// it at a copied proto tree).
    pub fn find() -> Self {
        if let Ok(root) = env::var("TOKULY_PROTO_ROOT") {
            return Self { root: root.into() };
        }
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let root =
            manifest_dir.ancestors().find(|dir| dir.join("buf.yaml").is_file()).expect("no buf.yaml above the crate");
        Self { root: root.to_owned() }
    }

    /// Declares what a build script reads besides the package directories
    /// ([`Self::files`]): buf.yaml and buf.lock and a few variables. Nothing
    /// else may be declared: see `emit_rerun_directives` in [`generate`].
    pub fn declare_inputs(&self) {
        println!("cargo:rerun-if-changed={}", self.root.join("buf.yaml").display());
        println!("cargo:rerun-if-changed={}", self.root.join("buf.lock").display());
        println!("cargo:rerun-if-env-changed=TOKULY_PROTO_ROOT");
        println!("cargo:rerun-if-env-changed=BUF");
        // The generator's limit on descriptor size (for very large schemas).
        println!("cargo:rerun-if-env-changed=BUFFA_ELEMENT_MEMORY_LIMIT");
    }

    fn dir(&self, package: &str) -> PathBuf {
        let dir = self.root.join("proto/tokuly").join(package);
        assert!(dir.is_dir(), "no proto package `{package}`: {} does not exist", dir.display());
        dir
    }

    /// The `.proto` files of a package, as paths relative to `proto/`,
    /// sorted. The build reruns when the package's directory changes.
    pub fn files(&self, package: &str) -> Vec<String> {
        let dir = self.dir(package);
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files = Vec::new();
        collect(&dir, &self.root.join("proto"), &mut files);
        files
    }

    /// The other packages a package's files import (`import "tokuly/<package>/...";`),
    /// sorted. The build reruns when they change too: the generated code
    /// depends on the shape of the types it names.
    pub fn imports(&self, package: &str) -> Vec<String> {
        let mut imports: Vec<String> = self
            .files(package)
            .iter()
            .flat_map(|file| {
                let path = self.root.join("proto").join(file);
                let source =
                    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                source
                    .lines()
                    .filter_map(|line| {
                        line.trim().strip_prefix("import \"tokuly/")?.split('/').next().map(str::to_owned)
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|import| import != package)
            .collect();
        imports.sort();
        imports.dedup();
        for import in &imports {
            println!("cargo:rerun-if-changed={}", self.dir(import).display());
        }
        imports
    }

    /// Writes the descriptor set of `packages` and everything they import to `out`.
    pub fn build(&self, packages: &[String], out: &Path) {
        let buf = env::var("BUF").unwrap_or_else(|_| "buf".into());
        let mut build = Command::new(&buf);
        build.current_dir(&self.root).args(["build", "--as-file-descriptor-set", "-o"]).arg(out);
        for package in packages {
            // Limits the build to this package and whatever it imports.
            build.arg("--path").arg(format!("proto/tokuly/{package}"));
        }
        let status =
            build.status().unwrap_or_else(|e| panic!("failed to run `{buf}` (install buf: https://buf.build): {e}"));
        assert!(status.success(), "`buf build` failed");
    }
}

/// The crate of a package (`chat` → `tokuly_proto_chat`).
pub fn crate_of(package: &str) -> String {
    format!("tokuly_proto_{package}")
}

/// Generates `package` from `descriptor` (which holds it and its `imports`)
/// into `out_dir`: `tokuly.<package>.v1.mod.rs` and what it includes, and
/// `tokuly.<package>.v1.validate.rs`. [`modules`] and [`validate_modules`]
/// mount them.
pub fn generate(protos: &Protos, package: &str, imports: &[String], descriptor: &Path, out_dir: &Path) {
    let files = protos.files(package);
    let mut config = CodeGenConfig::default();
    // The Connect protocol's JSON codec needs it.
    config.generate_json = true;
    // The imported packages' types are those of their crates.
    config.extern_paths = imports
        .iter()
        .map(|import| (format!(".tokuly.{import}"), format!("::{}::tokuly::{import}", crate_of(import))))
        .collect();
    connectrpc_build::Config::new()
        .buffa_config(config)
        .descriptor_set(descriptor)
        // The generator would declare the descriptor set as an input of the
        // build. The build script has just written it, so cargo would find it
        // newer than the build on every run, and recompile the crate and
        // everything above it each time cargo is invoked.
        .emit_rerun_directives(false)
        .files(&files)
        // Nothing in the workspace calls the API as a Connect client, so the
        // generated clients are compiled only on request.
        .gate_client_feature(true)
        .compile()
        .expect("protobuf code generation failed");
    validators(descriptor, &files, package, out_dir);
}

/// The generated modules of `package` (`pub mod chat { pub mod v1 { … } }`),
/// for inside `pub mod tokuly`.
pub fn modules(package: &str) -> String {
    format!(
        "    #[allow(non_camel_case_types, dead_code, unused_imports, unused_qualifications)]\n    pub mod {package} {{\n        pub mod v1 {{\n            include!(concat!(env!(\"OUT_DIR\"), \"/tokuly.{package}.v1.mod.rs\"));\n        }}\n    }}\n"
    )
}

/// The module with `package`'s validators, for the crate root: they live
/// apart from the messages so their names cannot clash with the messages'.
pub fn validate_modules(package: &str) -> String {
    format!(
        "mod validate {{\n    #[allow(unused_imports)]\n    pub mod tokuly_{package}_v1 {{\n        use crate::{{tokuly, tokuly::{package}::v1::*}};\n        include!(concat!(env!(\"OUT_DIR\"), \"/tokuly.{package}.v1.validate.rs\"));\n    }}\n}}\n"
    )
}

/// Writes `tokuly.<package>.v1.validate.rs`: a `Validate` impl for every
/// message of the package, which `#[connect_impl]` calls on the requests.
/// Every message, not only the requests: a request of another package may
/// hold any of them, and its validator calls theirs.
fn validators(descriptor: &Path, files: &[String], package: &str, out_dir: &Path) {
    let bytes = std::fs::read(descriptor).expect("cannot read the descriptor set");
    let set = FileDescriptorSet::decode_from_slice(&bytes).expect("invalid descriptor set");
    let request = CodeGeneratorRequest { file_to_generate: files.to_vec(), proto_file: set.file, ..Default::default() };
    let messages = scan::gather(&request).expect("cannot read the buf.validate rules");
    let options = emit::Options { packaging: false, file_per_package: true, ..Default::default() };
    let generated = emit::render_with_options(&messages, &options).expect("validator generation failed");
    let name = format!("tokuly.{package}.v1.validate.rs");
    let source = generated
        .into_iter()
        .find(|file| file.name.as_deref() == Some(name.as_str()))
        .and_then(|file| file.content)
        .unwrap_or_default();
    std::fs::write(out_dir.join(name), source).expect("cannot write to OUT_DIR");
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
