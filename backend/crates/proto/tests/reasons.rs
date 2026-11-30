//! A request refused by a `buf.validate` rule tells the client why with a
//! reason (`docs/validation.md`): every field with rules names one in
//! `(tokuly.common.v1.reason)`. Without it the server could only answer
//! `INVALID_ARGUMENT`, which no screen can explain.
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    process::Command,
    sync::OnceLock,
};

use buffa::{Extension, ExtensionSet as _, Message as _, extension::codecs::StringCodec};
use buffa_descriptor::generated::descriptor::{DescriptorProto, FileDescriptorSet};
use protovalidate_buffa::proto::__buffa::ext::{FIELD, MESSAGE, ONEOF};

/// `(tokuly.common.v1.reason)`, declared here so the check needs no
/// compiled package.
const REASON: Extension<StringCodec> = Extension::new(50000, "google.protobuf.FieldOptions");

/// The whole API, built once for the tests of this file.
fn descriptors() -> &'static FileDescriptorSet {
    static SET: OnceLock<FileDescriptorSet> = OnceLock::new();
    SET.get_or_init(build_descriptors)
}

fn build_descriptors() -> FileDescriptorSet {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let out = std::env::temp_dir().join(format!("tokuly-reasons-{}.binpb", std::process::id()));
    let buf = std::env::var("BUF").unwrap_or_else(|_| "buf".into());
    let status = Command::new(buf)
        .current_dir(&repo)
        .args(["build", "--as-file-descriptor-set", "-o"])
        .arg(&out)
        .status()
        .expect("buf is on PATH");
    assert!(status.success(), "`buf build` failed");
    let bytes = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).ok();
    FileDescriptorSet::decode_from_slice(&bytes).unwrap()
}

fn fields_without_reason(scope: &str, message: &DescriptorProto, missing: &mut Vec<String>) {
    let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
    for nested in &message.nested_type {
        fields_without_reason(&name, nested, missing);
    }
    for field in &message.field {
        let Some(options) = field.options.as_option() else { continue };
        let Some(rules) = options.extension(&FIELD) else { continue };
        let only_ignore = rules.r#type.is_none() && rules.cel.is_empty() && rules.required.is_none();
        if !only_ignore && options.extension(&REASON).is_none_or(|reason| reason.is_empty()) {
            missing.push(format!("{name}.{}", field.name.as_deref().unwrap_or_default()));
        }
    }
}

#[test]
fn every_field_with_rules_names_its_reason() {
    let mut missing = Vec::new();
    for file in descriptors().file.iter().filter(|f| f.name.as_deref().is_some_and(|n| n.starts_with("tokuly/"))) {
        for message in &file.message_type {
            fields_without_reason(file.package.as_deref().unwrap_or_default(), message, &mut missing);
        }
    }
    assert!(missing.is_empty(), "fields with buf.validate rules but no (tokuly.common.v1.reason): {missing:?}");
}

/// A rule of a whole message has no field to take a reason from: its `id` is
/// the reason, and `cel_expression` (which has no `id`) is not used there.
fn message_rules_without_reason(scope: &str, message: &DescriptorProto, missing: &mut Vec<String>) {
    let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
    for nested in &message.nested_type {
        message_rules_without_reason(&name, nested, missing);
    }
    let Some(rules) = message.options.as_option().and_then(|options| options.extension(&MESSAGE)) else { return };
    let is_reason = |id: &str| {
        id.starts_with(|c: char| c.is_ascii_uppercase())
            && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    if !rules.cel_expression.is_empty() || rules.cel.iter().any(|rule| !rule.id.as_deref().is_some_and(is_reason)) {
        missing.push(name);
    }
}

#[test]
fn every_message_rule_is_named_by_its_reason() {
    let mut missing = Vec::new();
    for file in descriptors().file.iter().filter(|f| f.name.as_deref().is_some_and(|n| n.starts_with("tokuly/"))) {
        for message in &file.message_type {
            message_rules_without_reason(file.package.as_deref().unwrap_or_default(), message, &mut missing);
        }
    }
    assert!(missing.is_empty(), "message rules whose id is not a SCREAMING_SNAKE reason: {missing:?}");
}

/// The services of the packages that have rules. Only a service impl with
/// `#[protovalidate_buffa::connect_impl]` checks them, so every impl of one
/// of these services must carry it.
#[test]
fn services_with_rules_check_them() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    // (domain, service): two packages may name a service alike (`ClipService`
    // in notes and in live), and a domain's services live in its own crate.
    let mut services = Vec::new();
    for file in descriptors().file.iter().filter(|f| f.dependency.iter().any(|d| d == "buf/validate/validate.proto")) {
        let domain = file.package.as_deref().unwrap_or_default().split('.').nth(1).unwrap_or_default().to_owned();
        services.extend(file.service.iter().filter_map(|s| s.name.clone()).map(|name| (domain.clone(), name)));
    }
    let mut unchecked = Vec::new();
    for crate_dir in std::fs::read_dir(repo.join("backend/crates")).unwrap().flatten() {
        let crate_name = crate_dir.file_name().to_string_lossy().into_owned();
        let mut pending = vec![crate_dir.path().join("src")];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for path in entries.flatten().map(|e| e.path()) {
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let Ok(source) = std::fs::read_to_string(&path) else { continue };
                let lines: Vec<&str> = source.lines().collect();
                for (i, line) in lines.iter().enumerate() {
                    let Some(service) = line.strip_prefix("impl ").and_then(|rest| rest.split_whitespace().next())
                    else {
                        continue;
                    };
                    let checked = i > 0 && lines[i - 1].trim() == "#[protovalidate_buffa::connect_impl]";
                    let ours = services.iter().any(|(domain, name)| *domain == crate_name && name == service);
                    if ours && line.contains(" for ") && !checked {
                        unchecked.push(format!("{}:{}", path.display(), i + 1));
                    }
                }
            }
        }
    }
    assert!(unchecked.is_empty(), "service impls without #[protovalidate_buffa::connect_impl]: {unchecked:?}");
}

/// Every message of the API by full name (`tokuly.notify.v1.MarkReadRequest`).
fn messages_by_name() -> HashMap<String, &'static DescriptorProto> {
    fn collect(scope: &str, list: &'static [DescriptorProto], into: &mut HashMap<String, &'static DescriptorProto>) {
        for message in list {
            let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
            collect(&name, &message.nested_type, into);
            into.insert(name, message);
        }
    }
    let mut messages = HashMap::new();
    for file in &descriptors().file {
        collect(file.package.as_deref().unwrap_or_default(), &file.message_type, &mut messages);
    }
    messages
}

/// The requests `build.rs` lets through without a validator (`accepted.txt`)
/// have nothing to check: no rule on them or on any message they hold.
#[test]
fn requests_let_through_unchecked_have_no_rules() {
    let accepted: Vec<&str> = include_str!(concat!(env!("OUT_DIR"), "/accepted.txt")).lines().collect();
    if cfg!(feature = "notify") {
        assert!(accepted.contains(&"tokuly.notify.v1.GetUnreadCountRequest"), "a request without rules is let through");
        assert!(!accepted.contains(&"tokuly.notify.v1.MarkReadRequest"), "a request with rules below it is checked");
    }
    let messages = messages_by_name();
    let has_rules = |message: &DescriptorProto| {
        message.options.as_option().is_some_and(|o| o.extension(&MESSAGE).is_some())
            || message.field.iter().any(|f| f.options.as_option().is_some_and(|o| o.extension(&FIELD).is_some()))
            || message.oneof_decl.iter().any(|d| d.options.as_option().is_some_and(|o| o.extension(&ONEOF).is_some()))
    };
    let mut wrong = Vec::new();
    for request in &accepted {
        let mut pending = vec![request.to_string()];
        let mut seen = HashSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(message) = messages.get(&name) else { continue };
            if has_rules(message) {
                wrong.push(format!("{request} (rules on {name})"));
            }
            let held = message.field.iter().filter_map(|field| field.type_name.as_deref());
            pending.extend(held.map(|name| name.trim_start_matches('.').to_owned()));
        }
    }
    assert!(wrong.is_empty(), "requests let through unchecked that have rules: {wrong:?}");
}
