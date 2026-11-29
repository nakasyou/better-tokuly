//! A CEL rule may not walk a list it has not bounded first.
//!
//! protovalidate checks every rule of a request, not only until the first
//! one fails: a `max_items` does not stop a CEL rule from walking all of a
//! list that is far too long, and a walk inside a walk (`all` over a
//! `filter`) of a few MiB of request is 10¹² steps. So every comprehension
//! over a list or map field sits under a guard on that same field,
//! `this.columns.size() > 12 || this.columns.all(…)`, which CEL stops at,
//! and the guard's bound is no larger than the field's `max_items`
//! (`max_pairs`). Uniqueness is `repeated.unique`, which is linear.
//!
//! Each rule is parsed with the `cel` crate (the parser protovalidate-buffa
//! compiles the rules with); the fields its paths name are looked up in the
//! API's descriptors.
use std::{collections::HashMap, path::Path, process::Command};

use buffa::{ExtensionSet as _, Message as _};
use buffa_descriptor::generated::descriptor::{
    DescriptorProto, FieldDescriptorProto, FileDescriptorSet, field_descriptor_proto::Label,
};
use cel::{
    IdedExpr,
    common::ast::{EntryExpr, Expr, LiteralValue, operators},
    parser::Parser,
};
use protovalidate_buffa::proto::{
    __buffa::{
        ext::{FIELD, MESSAGE},
        oneof::field_rules::Type,
    },
    FieldRules,
};

fn descriptors() -> FileDescriptorSet {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let out = std::env::temp_dir().join(format!("tokuly-cel-bounds-{}.binpb", std::process::id()));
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

/// What `this` is in a rule.
#[derive(Clone, Copy)]
enum This<'a> {
    /// A message (a message rule).
    Message(&'a DescriptorProto),
    /// A field's value (a field rule).
    Field(&'a FieldDescriptorProto),
    /// One entry of a list or map field (an `items`, `keys` or `values` rule).
    Element(&'a FieldDescriptorProto),
}

/// A list or map field and its declared bound (`max_items` / `max_pairs`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct List {
    bound: Option<u64>,
}

/// Looks up the fields a path through `this` names.
trait Lists {
    /// The list `path` (`["this", "columns"]`) names; `None` when it names
    /// no list field.
    fn list(&self, this: This<'_>, path: &[&str]) -> Option<List>;
}

struct Api<'a> {
    messages: HashMap<String, &'a DescriptorProto>,
}

impl<'a> Api<'a> {
    fn new(set: &'a FileDescriptorSet) -> Self {
        fn add<'a>(scope: &str, message: &'a DescriptorProto, into: &mut HashMap<String, &'a DescriptorProto>) {
            let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
            for nested in &message.nested_type {
                add(&name, nested, into);
            }
            into.insert(name, message);
        }
        let mut messages = HashMap::new();
        for file in &set.file {
            for message in &file.message_type {
                add(file.package.as_deref().unwrap_or_default(), message, &mut messages);
            }
        }
        Self { messages }
    }

    fn message_of(&self, field: &FieldDescriptorProto) -> Option<&'a DescriptorProto> {
        self.messages.get(field.type_name.as_deref()?.trim_start_matches('.')).copied()
    }
}

/// The bound a list field's own rules give it.
fn bound_of(field: &FieldDescriptorProto) -> Option<u64> {
    let rules = field.options.as_option()?.extension(&FIELD)?;
    match rules.r#type? {
        Type::Repeated(repeated) => repeated.max_items,
        Type::Map(map) => map.max_pairs,
        _ => None,
    }
}

impl Lists for Api<'_> {
    fn list(&self, this: This<'_>, path: &[&str]) -> Option<List> {
        let (first, rest) = path.split_first()?;
        if *first != "this" {
            return None;
        }
        // The field the path has reached, and whether it stands for the
        // whole list (or a single element of it).
        let (mut field, mut whole, mut message) = match this {
            This::Message(message) => (None, false, Some(message)),
            This::Field(field) => (Some(field), true, self.message_of(field)),
            This::Element(field) => (Some(field), false, self.message_of(field)),
        };
        for segment in rest {
            // A list's elements are not reached by a field name.
            if whole && field.is_some_and(|f| f.label == Some(Label::LABEL_REPEATED)) {
                return None;
            }
            let next = message?.field.iter().find(|f| f.name.as_deref() == Some(segment))?;
            field = Some(next);
            whole = true;
            message = self.message_of(next);
        }
        let field = field.filter(|f| whole && f.label == Some(Label::LABEL_REPEATED))?;
        Some(List { bound: bound_of(field) })
    }
}

/// `this.a.b` as `["this", "a", "b"]`; `None` for anything but such a path.
fn path(expr: &IdedExpr) -> Option<Vec<&str>> {
    match &expr.expr {
        Expr::Ident(name) => Some(vec![name.as_str()]),
        Expr::Select(select) if !select.test => {
            let mut path = path(&select.operand)?;
            path.push(&select.field);
            Some(path)
        }
        _ => None,
    }
}

/// `size(P) > N`, `P.size() > N` or `>= N`: the path P and the most entries
/// the terms after it may meet.
fn guard(expr: &IdedExpr) -> Option<(Vec<&str>, i64)> {
    let Expr::Call(call) = &expr.expr else { return None };
    let strict = match call.func_name.as_str() {
        operators::GREATER => true,
        operators::GREATER_EQUALS => false,
        _ => return None,
    };
    let [size, limit] = call.args.as_slice() else { return None };
    let Expr::Literal(LiteralValue::Int(limit)) = &limit.expr else { return None };
    let Expr::Call(size) = &size.expr else { return None };
    if size.func_name != "size" {
        return None;
    }
    let list = match (&size.target, size.args.as_slice()) {
        (Some(target), []) => target,
        (None, [arg]) => arg,
        _ => return None,
    };
    let limit = **limit;
    Some((path(list)?, if strict { limit } else { limit - 1 }))
}

/// The terms of `a || b || c`, in order.
fn disjuncts<'e>(expr: &'e IdedExpr, out: &mut Vec<&'e IdedExpr>) {
    match &expr.expr {
        Expr::Call(call) if call.func_name == operators::LOGICAL_OR && call.args.len() == 2 => {
            disjuncts(&call.args[0], out);
            disjuncts(&call.args[1], out);
        }
        _ => out.push(expr),
    }
}

/// What is wrong with the walks in `expr`, given the lists already bounded
/// (path → most entries).
fn check(
    expr: &IdedExpr,
    this: This<'_>,
    lists: &dyn Lists,
    bounded: &HashMap<Vec<String>, i64>,
    out: &mut Vec<String>,
) {
    match &expr.expr {
        Expr::Call(call) if call.func_name == operators::LOGICAL_OR => {
            let mut terms = Vec::new();
            disjuncts(expr, &mut terms);
            let mut bounded = bounded.clone();
            for term in terms {
                check(term, this, lists, &bounded, out);
                if let Some((path, most)) = guard(term) {
                    bounded.insert(path.iter().map(|s| (*s).to_owned()).collect(), most);
                }
            }
        }
        Expr::Comprehension(walk) => {
            // Inside, `this` would be the element: the paths below would not
            // say what they name.
            if [Some(&walk.iter_var), walk.iter_var2.as_ref(), Some(&walk.accu_var)].contains(&Some(&"this".to_owned()))
            {
                out.push("names a comprehension variable `this`".to_owned());
            }
            match &walk.iter_range.expr {
                // A list written in the rule is as long as the rule.
                Expr::List(_) | Expr::Map(_) => {}
                _ => match path(&walk.iter_range) {
                    Some(range) => {
                        let key: Vec<String> = range.iter().map(|s| (*s).to_owned()).collect();
                        let name = range.join(".");
                        match (lists.list(this, &range), bounded.get(&key)) {
                            (None, _) => out.push(format!("walks {name}, which is no list field of the message")),
                            (Some(_), None) => out.push(format!("walks {name} without bounding it first")),
                            (Some(List { bound: None }), Some(_)) => {
                                out.push(format!("walks {name}, which has no max_items for the guard to keep under"))
                            }
                            (Some(List { bound: Some(max) }), Some(most)) if *most < 0 || *most as u64 > max => {
                                out.push(format!("guards {name} at {most}, above its max_items {max}"))
                            }
                            _ => {}
                        }
                    }
                    None => out.push("walks a list that is no field of the message".to_owned()),
                },
            }
            for part in [&walk.iter_range, &walk.accu_init, &walk.loop_cond, &walk.loop_step, &walk.result] {
                check(part, this, lists, bounded, out);
            }
        }
        Expr::Call(call) => {
            for arg in call.target.iter().map(|t| &**t).chain(&call.args) {
                check(arg, this, lists, bounded, out);
            }
        }
        Expr::Select(select) => check(&select.operand, this, lists, bounded, out),
        Expr::List(list) => {
            for element in &list.elements {
                check(element, this, lists, bounded, out);
            }
        }
        Expr::Map(map) => {
            for entry in &map.entries {
                check_entry(&entry.expr, this, lists, bounded, out);
            }
        }
        Expr::Struct(message) => {
            for entry in &message.entries {
                check_entry(&entry.expr, this, lists, bounded, out);
            }
        }
        _ => {}
    }
}

fn check_entry(
    entry: &EntryExpr,
    this: This<'_>,
    lists: &dyn Lists,
    bounded: &HashMap<Vec<String>, i64>,
    out: &mut Vec<String>,
) {
    match entry {
        EntryExpr::MapEntry(entry) => {
            check(&entry.key, this, lists, bounded, out);
            check(&entry.value, this, lists, bounded, out);
        }
        EntryExpr::StructField(field) => check(&field.value, this, lists, bounded, out),
    }
}

/// How many comprehensions an expression has.
fn walks(expr: &IdedExpr) -> usize {
    let below = |e: &IdedExpr| walks(e);
    match &expr.expr {
        Expr::Comprehension(walk) => {
            1 + [&walk.iter_range, &walk.accu_init, &walk.loop_cond, &walk.loop_step, &walk.result]
                .into_iter()
                .map(below)
                .sum::<usize>()
        }
        Expr::Call(call) => call.target.iter().map(|t| below(t)).chain(call.args.iter().map(below)).sum(),
        Expr::Select(select) => below(&select.operand),
        Expr::List(list) => list.elements.iter().map(below).sum(),
        Expr::Map(map) => map.entries.iter().map(|entry| entry_walks(&entry.expr)).sum(),
        Expr::Struct(message) => message.entries.iter().map(|entry| entry_walks(&entry.expr)).sum(),
        _ => 0,
    }
}

fn entry_walks(entry: &EntryExpr) -> usize {
    match entry {
        EntryExpr::MapEntry(entry) => walks(&entry.key) + walks(&entry.value),
        EntryExpr::StructField(field) => walks(&field.value),
    }
}

/// What is wrong with one rule.
fn problems(expression: &str, this: This<'_>, lists: &dyn Lists) -> Vec<String> {
    match Parser::new().parse(expression) {
        Ok(expr) => {
            let mut out = Vec::new();
            check(&expr, this, lists, &HashMap::new(), &mut out);
            out
        }
        Err(e) => vec![format!("does not parse: {e}")],
    }
}

/// Every CEL rule of the API with what `this` is in it.
fn rules<'a>(set: &'a FileDescriptorSet) -> Vec<(String, This<'a>, String)> {
    fn expressions(rules: &FieldRules) -> impl Iterator<Item = String> + '_ {
        rules.cel.iter().filter_map(|r| r.expression.clone()).chain(rules.cel_expression.iter().cloned())
    }
    fn add<'a>(scope: &str, message: &'a DescriptorProto, out: &mut Vec<(String, This<'a>, String)>) {
        let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
        for nested in &message.nested_type {
            add(&name, nested, out);
        }
        if let Some(rules) = message.options.as_option().and_then(|o| o.extension(&MESSAGE)) {
            for expression in rules.cel.iter().filter_map(|r| r.expression.clone()).chain(rules.cel_expression) {
                out.push((name.clone(), This::Message(message), expression));
            }
        }
        for field in &message.field {
            let Some(rules) = field.options.as_option().and_then(|o| o.extension(&FIELD)) else { continue };
            let at = format!("{name}.{}", field.name.as_deref().unwrap_or_default());
            out.extend(expressions(&rules).map(|e| (at.clone(), This::Field(field), e)));
            let elements: Vec<FieldRules> = match &rules.r#type {
                Some(Type::Repeated(repeated)) => repeated.items.as_option().cloned().into_iter().collect(),
                Some(Type::Map(map)) => {
                    [map.keys.as_option(), map.values.as_option()].into_iter().flatten().cloned().collect()
                }
                _ => Vec::new(),
            };
            for element in &elements {
                out.extend(expressions(element).map(|e| (format!("{at}[]"), This::Element(field), e)));
            }
        }
    }
    let mut out = Vec::new();
    for file in set.file.iter().filter(|f| f.name.as_deref().is_some_and(|n| n.starts_with("tokuly/"))) {
        for message in &file.message_type {
            add(file.package.as_deref().unwrap_or_default(), message, &mut out);
        }
    }
    out
}

#[test]
fn every_walk_over_a_list_is_bounded_first() {
    let set = descriptors();
    let api = Api::new(&set);
    let rules = rules(&set);
    // Not true of zero rules: the deck's columns rule (#848) is read, and it
    // walks its list twice, within the bound.
    let (_, deck, columns) = rules
        .iter()
        .find(|(at, _, expression)| at == "tokuly.identity.v1.DeckLayout" && expression.contains("this.columns"))
        .expect("the rules are read: DeckLayout's columns rule is among them");
    assert_eq!(walks(&Parser::new().parse(columns).unwrap()), 2, "{columns}");
    assert_eq!(problems(columns, *deck, &api), Vec::<String>::new());
    let mut unbounded = Vec::new();
    for (at, this, expression) in rules {
        for problem in problems(&expression, this, &api) {
            unbounded.push(format!("{at}: {problem} ({expression})"));
        }
    }
    assert!(unbounded.is_empty(), "CEL rules that walk an unbounded list:\n{}", unbounded.join("\n"));
}

/// A message with `columns` (at most 12) and `tags` (at most 12, and a
/// list without a bound, `notes`), for the cases below.
struct Fixture;

impl Lists for Fixture {
    fn list(&self, _: This<'_>, path: &[&str]) -> Option<List> {
        match path {
            ["this", "columns"] | ["this", "tags"] => Some(List { bound: Some(12) }),
            ["this", "notes"] => Some(List { bound: None }),
            _ => None,
        }
    }
}

#[test]
fn the_guard_bounds_the_list_that_is_walked() {
    let fixture = DescriptorProto::default();
    let this = This::Message(&fixture);
    let ok = |expression: &str| problems(expression, this, &Fixture);
    let walk = "this.columns.all(c, this.columns.filter(d, d.id == c.id).size() == 1)";
    assert_eq!(ok(&format!("this.columns.size() > 12 || {walk}")), Vec::<String>::new());
    assert_eq!(ok(&format!("size(this.columns) >= 13 || {walk}")), Vec::<String>::new());
    assert_eq!(ok(&format!("this.tags.size() > 3 || this.columns.size() > 5 || {walk}")), Vec::<String>::new());
    // A literal list is as long as the rule.
    assert_eq!(ok("[1, 2, 3].all(x, x > 0)"), Vec::<String>::new());
    assert_eq!(ok("this.columns.size() > 12 || {'a': this.columns.all(c, c != '')}['a']"), Vec::<String>::new());
    let parsed = |e: &str| Parser::new().parse(e).unwrap();
    assert_eq!(walks(&parsed("{'a': this.columns.all(c, c != ''), this.tags.exists(t, t == ''): 1}")), 2);
    assert_eq!(walks(&parsed("test.v1.Fixture{tags: this.columns.filter(c, c != '')}")), 1);

    // Unguarded, guarded on another field (the Mac agent's case), guarded
    // above max_items, guarded only for what comes before, a list without a
    // bound, a walk over an element's own list.
    let refused = [
        walk.to_owned(),
        format!("this.tags.size() > 12 || {walk}"),
        format!("this.columns.size() > 100 || {walk}"),
        format!("{walk} || this.columns.size() > 12"),
        "this.notes.size() > 5 || this.notes.all(n, n != '')".to_owned(),
        "this.columns.size() > 12 || this.columns.all(c, c.cells.all(x, x != ''))".to_owned(),
        "this.columns.size() > 12 && this.columns.all(c, c != '')".to_owned(),
        // Walks inside map and message literals, and a `this` that is not the message.
        "{'a': this.notes.all(n, n != '')}['a']".to_owned(),
        "{'a': true}[this.columns.filter(c, c != '').size() == 0 ? 'a' : 'b']".to_owned(),
        "test.v1.Fixture{tags: this.columns.filter(c, c != '')}.tags.size() == 0".to_owned(),
        "this.columns.size() > 12 || this.columns.all(this, this.tags.all(t, t != ''))".to_owned(),
        // The `this` variable alone, with nothing else wrong.
        "this.columns.size() > 12 || this.columns.all(this, this != '')".to_owned(),
    ];
    for expression in refused {
        let found = ok(&expression);
        // Refused for its walk, not because the case does not parse.
        assert!(!found.is_empty() && found.iter().all(|p| !p.starts_with("does not parse")), "{expression}: {found:?}");
    }
}
