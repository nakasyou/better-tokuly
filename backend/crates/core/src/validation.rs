//! Requests refused by their `buf.validate` rules, in our error contract
//! (`docs/validation.md`).
//!
//! `#[protovalidate_buffa::connect_impl]` on a service checks every request
//! before its handler runs and answers `INVALID_ARGUMENT` with the
//! violations. [`RequestChecks`], an interceptor on the Connect service,
//! adds the reason clients localize: the `(tokuly.common.v1.reason)` of the
//! first violated field (or the reason its `rule_reasons` give that rule),
//! or the `id` of a violated CEL rule, which is a reason itself.
//!
//! The caller comes first: for an RPC only a signed-in caller may call
//! (`crate::api_access`), a caller without an account answers
//! `SIGN_IN_REQUIRED`, and one whose token is no longer valid that token's
//! reason, before anything in the request is looked at.
use std::{collections::HashMap, sync::Arc};

use buffa::{ExtensionSet as _, Message as _};
use buffa_descriptor::generated::descriptor::{DescriptorProto, FileDescriptorSet};
use connectrpc::{
    ConnectError, ErrorCode,
    interceptor::{
        Interceptor, Next, NextStream, PayloadStream, StreamRequest, StreamResponse, UnaryRequest, UnaryResponse,
    },
};
use protovalidate_buffa::{ValidationError, Violation};

use crate::{
    api_access::{Caller, caller_for},
    ctx::CtxExt as _,
    error::AppError,
};

/// The reason of a violation no annotation names (a field without
/// `(tokuly.common.v1.reason)`, which `tokuly-proto`'s tests do not let in).
const FALLBACK_REASON: &str = "INVALID_ARGUMENT";

/// The interceptor; [`RequestChecks::from_descriptors`] reads the
/// reasons once from the API's descriptor set.
#[derive(Clone, Default)]
pub struct RequestChecks(Arc<Reasons>);

#[derive(Default)]
struct Reasons {
    /// `/tokuly.notify.v1.PushService/RegisterDevice` → its request message.
    inputs: HashMap<String, String>,
    /// (message, field number) → what the field says about its rules.
    fields: HashMap<(String, i32), Field>,
}

#[derive(Default)]
struct Field {
    /// The message type of a message field, for the next step of a path.
    message: Option<String>,
    reason: Option<String>,
    /// Rule (`repeated.max_items`) → its own reason.
    rules: HashMap<String, String>,
}

impl RequestChecks {
    /// Reads `FILE_DESCRIPTOR_SET` (`tokuly_proto::FILE_DESCRIPTOR_SET`).
    pub fn from_descriptors(descriptor_set: &[u8]) -> Self {
        let set = FileDescriptorSet::decode_from_slice(descriptor_set).unwrap_or_default();
        let mut reasons = Reasons::default();
        for file in &set.file {
            let package = file.package.as_deref().unwrap_or_default();
            for service in &file.service {
                for method in &service.method {
                    let (Some(service_name), Some(method_name), Some(input)) =
                        (service.name.as_deref(), method.name.as_deref(), method.input_type.as_deref())
                    else {
                        continue;
                    };
                    reasons.inputs.insert(
                        format!("/{package}.{service_name}/{method_name}"),
                        input.trim_start_matches('.').to_owned(),
                    );
                }
            }
            for message in &file.message_type {
                reasons.add(package, message);
            }
        }
        Self(Arc::new(reasons))
    }

    /// The reason for the first violation of a request to `procedure`.
    fn reason(&self, procedure: &str, violation: &Violation) -> String {
        let rule = violation.rule_id.as_ref();
        if is_reason(rule) {
            return rule.to_owned();
        }
        self.0.field_reason(procedure, violation).unwrap_or_else(|| {
            tracing::warn!(procedure, rule, "a request rule without a reason");
            FALLBACK_REASON.to_owned()
        })
    }

    /// `error` with our reason when it is a protovalidate refusal.
    fn map(&self, procedure: Option<&str>, error: ConnectError) -> ConnectError {
        if error.code != ErrorCode::InvalidArgument {
            return error;
        }
        let Some(validation) = std::error::Error::source(&error).and_then(|s| s.downcast_ref::<ValidationError>())
        else {
            return error;
        };
        let Some(first) = validation.violations.first() else { return error };
        let reason = self.reason(procedure.unwrap_or_default(), first);
        // The rule, not its message: a message may quote the refused value, which the
        // library keeps out of what it sends.
        let message = format!("{}: {}", path(first), first.rule_id);
        let mut mapped = ConnectError::from(AppError::invalid(reason, message));
        mapped.details = error.details;
        mapped
    }
}

impl Reasons {
    fn add(&mut self, scope: &str, message: &DescriptorProto) {
        let name = format!("{scope}.{}", message.name.as_deref().unwrap_or_default());
        for nested in &message.nested_type {
            self.add(&name, nested);
        }
        for field in &message.field {
            let Some(number) = field.number else { continue };
            let options = field.options.as_option();
            let reason = options.and_then(|o| o.extension(&tokuly_proto::common::__buffa::ext::REASON));
            let rules = options
                .map(|o| o.extension(&tokuly_proto::common::__buffa::ext::RULE_REASONS))
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.rule, r.reason))
                .collect();
            let message = field.type_name.as_deref().map(|t| t.trim_start_matches('.').to_owned());
            self.fields.insert((name.clone(), number), Field { message, reason, rules });
        }
    }

    fn field_reason(&self, procedure: &str, violation: &Violation) -> Option<String> {
        let mut message = self.inputs.get(procedure)?.clone();
        let mut field = None;
        for element in &violation.field.elements {
            let found = self.fields.get(&(message.clone(), element.field_number?))?;
            if let Some(next) = &found.message {
                message = next.clone();
            }
            field = Some(found);
        }
        let field = field?;
        // An empty value breaks a format rule as `<rule>_empty` (`string.uuid_empty`): the
        // rule's own reason covers both.
        let rule = violation.rule_id.as_ref();
        let own = field.rules.get(rule).or_else(|| field.rules.get(rule.strip_suffix("_empty")?));
        own.or(field.reason.as_ref()).cloned()
    }
}

/// A CEL rule's `id` that is a reason (`QUIET_HOURS_INVALID`), not a rule
/// name (`string.max_len`).
fn is_reason(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// `quiet_hours.start_minute`, `ids[3]`.
fn path(violation: &Violation) -> String {
    let names: Vec<_> = violation.field.elements.iter().filter_map(|e| e.field_name.as_deref()).collect();
    if names.is_empty() { "request".to_owned() } else { names.join(".") }
}

/// The caller's refusal for an RPC only a signed-in caller may call.
fn caller_first(procedure: Option<&str>, ctx: &connectrpc::RequestContext) -> Result<(), ConnectError> {
    if procedure.and_then(caller_for) == Some(Caller::SignedIn) {
        ctx.auth()?;
    }
    Ok(())
}

#[connectrpc::async_trait]
impl Interceptor for RequestChecks {
    async fn intercept_unary(&self, req: UnaryRequest, next: Next<'_>) -> Result<UnaryResponse, ConnectError> {
        let procedure = req.ctx.path().map(str::to_owned);
        caller_first(procedure.as_deref(), &req.ctx)?;
        next.run(req).await.map_err(|error| self.map(procedure.as_deref(), error))
    }

    async fn intercept_streaming(
        &self,
        req: StreamRequest,
        inbound: PayloadStream,
        next: NextStream<'_>,
    ) -> Result<StreamResponse, ConnectError> {
        let procedure = req.ctx.path().map(str::to_owned);
        caller_first(procedure.as_deref(), &req.ctx)?;
        next.run(req, inbound).await.map_err(|error| self.map(procedure.as_deref(), error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cel_ids_in_screaming_snake_are_reasons() {
        assert!(is_reason("QUIET_HOURS_INVALID"));
        assert!(!is_reason("string.max_len"));
        assert!(!is_reason("required"));
        assert!(!is_reason(""));
    }

    fn violation(fields: &[(i32, &'static str)], rule_id: &'static str) -> Violation {
        let elements = fields
            .iter()
            .map(|&(number, name)| protovalidate_buffa::FieldPathElement {
                field_number: Some(number),
                field_name: Some(name.into()),
                ..Default::default()
            })
            .collect();
        Violation {
            field: protovalidate_buffa::FieldPath { elements },
            rule: protovalidate_buffa::FieldPath::default(),
            rule_id: rule_id.into(),
            message: "".into(),
            for_key: false,
        }
    }

    #[test]
    fn a_field_answers_with_the_reason_of_the_broken_rule() {
        let reasons = RequestChecks::from_descriptors(tokuly_proto::FILE_DESCRIPTOR_SET);
        let delete = "/tokuly.notify.v1.InboxService/DeleteNotifications";
        let ids = |rule| reasons.reason(delete, &violation(&[(1, "notification_ids")], rule));
        assert_eq!(ids("repeated.min_items"), "IDS_REQUIRED");
        assert_eq!(ids("repeated.max_items"), "TOO_MANY_IDS");
        assert_eq!(ids("string.uuid"), "INVALID_ID");
        assert_eq!(ids("string.uuid_empty"), "INVALID_ID", "an empty ID is still an ID");

        let mark = "/tokuly.notify.v1.InboxService/MarkRead";
        let nested = violation(&[(1, "ids"), (1, "ids")], "repeated.max_items");
        assert_eq!(reasons.reason(mark, &nested), "TOO_MANY_IDS");
        let quiet = "/tokuly.notify.v1.PreferencesService/UpdatePreferences";
        let window = violation(&[(2, "quiet_hours")], "QUIET_HOURS_INVALID");
        assert_eq!(reasons.reason(quiet, &window), "QUIET_HOURS_INVALID");
    }
}
