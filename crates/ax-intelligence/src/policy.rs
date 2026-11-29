//! The gate every request passes. Steps run in a fixed order and the audit
//! event names the step that ended the request.
//!
//!  1 authentication            7 provider policy
//!  2 capability authorisation  8 budget            (engine)
//!  3 data classification       9 model execution   (engine)
//!  4 context filtering        10 response validation
//!  5 secret detection         11 audit             (engine)
//!  6 privacy redaction

use serde_json::Value;

use crate::config::IntelligenceConfig;
use crate::contract::{
    ContextItem, DataClass, FindingStatus, IntelligencePolicy, IntelligenceRequest,
    IntelligenceResponse,
};
use crate::error::IntelligenceError;
use crate::privacy::{self, ClassRules, Mapping};

pub const SCOPE_CONTEXT: &str = "ax:context";
pub const SCOPE_ADMIN: &str = "ax:admin";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Authentication,
    CapabilityAuthorisation,
    Classification,
    ContextFiltering,
    SecretDetection,
    Redaction,
    ProviderPolicy,
    Budget,
    Execution,
    ResponseValidation,
    Audit,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Authentication => "authentication",
            Step::CapabilityAuthorisation => "capability_authorisation",
            Step::Classification => "classification",
            Step::ContextFiltering => "context_filtering",
            Step::SecretDetection => "secret_detection",
            Step::Redaction => "redaction",
            Step::ProviderPolicy => "provider_policy",
            Step::Budget => "budget",
            Step::Execution => "execution",
            Step::ResponseValidation => "response_validation",
            Step::Audit => "audit",
        }
    }
}

/// A request stopped at `step`.
#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    pub step: Step,
    pub error: IntelligenceError,
}

fn blocked(step: Step, error: IntelligenceError) -> Blocked {
    Blocked { step, error }
}

/// The model a request is about to go to.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub provider_id: String,
    pub model_id: String,
    /// True for a provider on this machine.
    pub local: bool,
}

pub struct Gate<'a> {
    pub config: &'a IntelligenceConfig,
    pub policy: &'a IntelligencePolicy,
    pub rules: &'a ClassRules,
    /// Configuration name of the capability, e.g. `context`.
    pub capability: &'a str,
}

/// A request that passed steps 1 to 7 for one target.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub request: IntelligenceRequest,
    /// Placeholder to original value; never leaves this machine.
    pub mapping: Mapping,
    /// Items that were not sent, with the reason.
    pub dropped: Vec<(String, &'static str)>,
    /// Ids the model was shown and may cite.
    pub sent_ids: Vec<String>,
    pub delimiter: String,
    /// The fenced data part of the prompt, as sent.
    pub body: String,
}

fn may_send(class: DataClass, gate: &Gate<'_>, target: &Target) -> Result<(), &'static str> {
    match class {
        DataClass::Secret => Err("secret"),
        DataClass::Restricted => Err("restricted"),
        _ if target.local => Ok(()),
        DataClass::Public => Ok(()),
        DataClass::Internal if gate.policy.allow_internal => Ok(()),
        DataClass::Internal => Err("internal"),
        DataClass::Confidential
            if gate
                .policy
                .allow_confidential
                .iter()
                .any(|c| c == gate.capability) =>
        {
            Ok(())
        }
        DataClass::Confidential => Err("confidential"),
    }
}

impl Gate<'_> {
    /// Steps 1 to 7 for `target`. Called again for every fallback target, so
    /// a fallback never sees more than the first choice was allowed to.
    pub fn prepare(
        &self,
        request: &IntelligenceRequest,
        target: &Target,
    ) -> Result<Prepared, Blocked> {
        // 1. authentication: the surface filled the context; an empty project is no caller.
        if request.context.project_id.is_empty() {
            return Err(blocked(
                Step::Authentication,
                IntelligenceError::PermissionDenied,
            ));
        }
        if !request
            .context
            .scopes
            .iter()
            .any(|scope| scope == SCOPE_CONTEXT || scope == SCOPE_ADMIN)
        {
            return Err(blocked(
                Step::Authentication,
                IntelligenceError::PermissionDenied,
            ));
        }
        // 2. capability authorisation.
        if !self.config.enabled {
            return Err(blocked(
                Step::CapabilityAuthorisation,
                IntelligenceError::Disabled,
            ));
        }
        if !self
            .config
            .capabilities
            .get(self.capability)
            .is_some_and(|c| c.enabled)
        {
            return Err(blocked(
                Step::CapabilityAuthorisation,
                IntelligenceError::Disabled,
            ));
        }
        // 7 (early part): can this target be used at all? Checked before any
        // content is looked at so that a refusal costs nothing.
        if target.local {
            if !self.config.local_models_allowed() {
                return Err(blocked(
                    Step::ProviderPolicy,
                    IntelligenceError::ProviderNotAllowed,
                ));
            }
        } else {
            if self.config.offline {
                return Err(blocked(
                    Step::ProviderPolicy,
                    IntelligenceError::OfflineMode,
                ));
            }
            if !self.config.external_allowed() || !self.policy.external_processing {
                return Err(blocked(
                    Step::ProviderPolicy,
                    IntelligenceError::ProviderNotAllowed,
                ));
            }
        }
        let listed =
            |list: &[String], id: &str| list.is_empty() || list.iter().any(|entry| entry == id);
        if !listed(&self.policy.provider_allowlist, &target.provider_id)
            || !listed(&self.policy.model_allowlist, &target.model_id)
        {
            return Err(blocked(
                Step::ProviderPolicy,
                IntelligenceError::ProviderNotAllowed,
            ));
        }
        // 3 to 5. classification, filtering, secret detection.
        let mut kept: Vec<ContextItem> = Vec::new();
        let mut dropped = Vec::new();
        let mut mandatory_lost = false;
        for item in &request.input {
            let class = privacy::classify(item, self.rules, self.config.security.secret_detection);
            match may_send(class, self, target) {
                Ok(()) => kept.push(item.clone()),
                Err(reason) => {
                    mandatory_lost |= item.mandatory;
                    dropped.push((item.id.clone(), reason));
                }
            }
        }
        if !request.input.is_empty() && (kept.is_empty() || mandatory_lost) {
            let secret = dropped.iter().any(|(_, reason)| *reason == "secret");
            let (step, error) = if secret {
                (Step::SecretDetection, IntelligenceError::BlockedSecret)
            } else {
                (Step::ContextFiltering, IntelligenceError::PermissionDenied)
            };
            return Err(blocked(step, error));
        }
        if self.config.security.secret_detection
            && !privacy::detect_secrets(&request.instructions).is_empty()
        {
            return Err(blocked(
                Step::SecretDetection,
                IntelligenceError::BlockedSecret,
            ));
        }
        // 6. redaction. A local model stays on this machine and sees the text as it is.
        let mut mapping = Mapping::new();
        if self.config.security.redaction && !target.local {
            for item in &mut kept {
                item.text = privacy::redact_pii(&item.text, &mut mapping);
            }
        }
        let delimiter = privacy::fresh_delimiter();
        let body = privacy::fence(&kept, &delimiter);
        if (request.instructions.len() + body.len()) as u64 > self.policy.max_request_bytes {
            return Err(blocked(Step::ProviderPolicy, IntelligenceError::TooLarge));
        }
        let mut out = request.clone();
        out.input = kept;
        Ok(Prepared {
            sent_ids: out.input.iter().map(|item| item.id.clone()).collect(),
            request: out,
            mapping,
            dropped,
            delimiter,
            body,
        })
    }
}

/// Minimal JSON Schema check: `type`, `properties`, `required`, `items`,
/// `enum`, `additionalProperties: false`. Enough to refuse an answer that
/// does not have the shape a capability asked for.
pub fn schema_error(schema: &Value, value: &Value, path: &str) -> Option<String> {
    if let Some(expected) = schema.get("type").and_then(Value::as_str) {
        let ok = match expected {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "number" => value.is_number(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => false,
        };
        if !ok {
            return Some(format!("{path}: expected {expected}"));
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed.contains(value) {
            return Some(format!("{path}: not one of the allowed values"));
        }
    }
    if let Some(object) = value.as_object() {
        for name in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(name) = name.as_str() {
                if !object.contains_key(name) {
                    return Some(format!("{path}.{name}: missing"));
                }
            }
        }
        let properties = schema.get("properties").and_then(Value::as_object);
        for (name, child) in object {
            match properties.and_then(|properties| properties.get(name)) {
                Some(child_schema) => {
                    if let Some(error) =
                        schema_error(child_schema, child, &format!("{path}.{name}"))
                    {
                        return Some(error);
                    }
                }
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    return Some(format!("{path}.{name}: not allowed"));
                }
                None => {}
            }
        }
    }
    if let (Some(items), Some(array)) = (schema.get("items"), value.as_array()) {
        for (index, child) in array.iter().enumerate() {
            if let Some(error) = schema_error(items, child, &format!("{path}[{index}]")) {
                return Some(error);
            }
        }
    }
    None
}

/// Keys of the structured output that hold context ids.
const ID_KEYS: &[&str] = &[
    "relevant_context_ids",
    "source_ids",
    "sourceIds",
    "ids",
    "context_ids",
];

fn strip_unknown_ids(value: &mut Value, sent: &[String], removed: &mut u32) {
    match value {
        Value::Object(object) => {
            for (key, child) in object.iter_mut() {
                if ID_KEYS.contains(&key.as_str()) {
                    if let Value::Array(ids) = child {
                        let before = ids.len();
                        ids.retain(|id| {
                            id.as_str()
                                .is_some_and(|id| sent.iter().any(|sent| sent == id))
                        });
                        *removed += (before - ids.len()) as u32;
                        continue;
                    }
                }
                strip_unknown_ids(child, sent, removed);
            }
        }
        Value::Array(array) => array
            .iter_mut()
            .for_each(|child| strip_unknown_ids(child, sent, removed)),
        _ => {}
    }
}

fn restore_value(value: &mut Value, mapping: &Mapping) {
    match value {
        Value::String(text) => *text = privacy::restore(text, mapping),
        Value::Array(array) => array
            .iter_mut()
            .for_each(|child| restore_value(child, mapping)),
        Value::Object(object) => object
            .values_mut()
            .for_each(|child| restore_value(child, mapping)),
        _ => {}
    }
}

/// Step 10. The answer is data: it is checked against the schema, every id
/// it cites must be one that was sent, and nothing in it is executed. Returns
/// how many cited ids were removed.
pub fn validate_response(
    response: &mut IntelligenceResponse,
    prepared: &Prepared,
    max_response_bytes: u64,
) -> Result<u32, Blocked> {
    let fail = |error| blocked(Step::ResponseValidation, error);
    let size = serde_json::to_string(response)
        .map(|text| text.len() as u64)
        .unwrap_or(u64::MAX);
    if size > max_response_bytes {
        return Err(fail(IntelligenceError::TooLarge));
    }
    if response.request_id != prepared.request.request_id || response.task != prepared.request.task
    {
        return Err(fail(IntelligenceError::MalformedResponse(
            "answers a different request".into(),
        )));
    }
    if let Some(schema) = &prepared.request.output_schema {
        let Some(output) = &response.output else {
            return Err(fail(IntelligenceError::MalformedResponse(
                "no structured output".into(),
            )));
        };
        if let Some(error) = schema_error(schema, output, "$") {
            return Err(fail(IntelligenceError::MalformedResponse(error)));
        }
    }
    let mut removed = 0;
    if let Some(output) = &mut response.output {
        strip_unknown_ids(output, &prepared.sent_ids, &mut removed);
        restore_value(output, &prepared.mapping);
    }
    for finding in &mut response.findings {
        let known = |id: &String| prepared.sent_ids.iter().any(|sent| sent == id);
        let before = finding.source_ids.len() + finding.evidence.len();
        finding.source_ids.retain(known);
        finding
            .evidence
            .retain(|evidence| known(&evidence.source_id));
        let lost = before - finding.source_ids.len() - finding.evidence.len();
        removed += lost as u32;
        // A model never confirms anything, and a finding whose evidence is
        // gone has none.
        if lost > 0 || (finding.source_ids.is_empty() && finding.evidence.is_empty()) {
            finding.status = FindingStatus::Unsupported;
        } else if finding.status == FindingStatus::Confirmed {
            finding.status = FindingStatus::Suspected;
        }
        finding.description = privacy::restore(&finding.description, &prepared.mapping);
    }
    Ok(removed)
}
