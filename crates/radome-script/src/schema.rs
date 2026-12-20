//! Lightweight pure-Rust JSON Schema validator for declarative assertions.
//!
//! Supports core JSON Schema Draft 7 / 2020-12 keywords: `type`, `required`,
//! `properties`, `additionalProperties`, `items`, `minItems`, `maxItems`,
//! `enum`, `const`, `minimum`, `maximum`, `minLength`, and `maxLength`.

use serde_json::Value;

/// Maximum JSON/schema nesting depth validated by `validate_json_schema`.
pub const MAX_SCHEMA_DEPTH: usize = 64;

/// Validates `instance` against `schema`, returning a list of human-readable
/// validation error strings. An empty vector indicates a valid document.
pub fn validate_json_schema(instance: &Value, schema: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    validate_at("$", instance, schema, 0, &mut errors);
    errors
}

#[allow(clippy::too_many_lines)]
fn validate_at(
    path: &str,
    instance: &Value,
    schema: &Value,
    depth: usize,
    errors: &mut Vec<String>,
) {
    if depth > MAX_SCHEMA_DEPTH {
        errors.push(format!(
            "{path}: JSON Schema validation exceeded maximum nesting depth ({MAX_SCHEMA_DEPTH})"
        ));
        return;
    }
    if let Some(allowed) = schema.as_bool() {
        if !allowed {
            errors.push(format!("{path}: schema is `false`, no value is permitted"));
        }
        return;
    }

    let Some(obj) = schema.as_object() else {
        errors.push(format!("{path}: schema must be an object or boolean"));
        return;
    };

    if let Some(expected_type) = obj.get("type") {
        let matched = match expected_type {
            Value::String(ty) => matches_type(instance, ty),
            Value::Array(types) => types
                .iter()
                .filter_map(Value::as_str)
                .any(|ty| matches_type(instance, ty)),
            _ => false,
        };
        if !matched {
            errors.push(format!(
                "{path}: expected type {expected_type}, got {}",
                json_type_name(instance)
            ));
        }
    }

    if let Some(const_val) = obj.get("const")
        && instance != const_val
    {
        errors.push(format!("{path}: expected constant {const_val}"));
    }

    if let Some(enum_vals) = obj.get("enum").and_then(Value::as_array)
        && !enum_vals.iter().any(|candidate| candidate == instance)
    {
        errors.push(format!(
            "{path}: value {instance} is not in enum {enum_vals:?}"
        ));
    }

    if let Some(num) = instance.as_f64() {
        if let Some(min) = obj.get("minimum").and_then(Value::as_f64)
            && num < min
        {
            errors.push(format!("{path}: {num} is less than minimum {min}"));
        }
        if let Some(max) = obj.get("maximum").and_then(Value::as_f64)
            && num > max
        {
            errors.push(format!("{path}: {num} is greater than maximum {max}"));
        }
    }

    if let Some(text) = instance.as_str() {
        let char_len = text.chars().count();
        if let Some(min_len) = obj
            .get("minLength")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            && char_len < min_len
        {
            errors.push(format!(
                "{path}: string length {char_len} is less than minLength {min_len}"
            ));
        }
        if let Some(max_len) = obj
            .get("maxLength")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            && char_len > max_len
        {
            errors.push(format!(
                "{path}: string length {char_len} exceeds maxLength {max_len}"
            ));
        }
    }

    if let Some(items_arr) = instance.as_array() {
        if let Some(min_items) = obj
            .get("minItems")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            && items_arr.len() < min_items
        {
            errors.push(format!(
                "{path}: array length {} is less than minItems {min_items}",
                items_arr.len()
            ));
        }
        if let Some(max_items) = obj
            .get("maxItems")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            && items_arr.len() > max_items
        {
            errors.push(format!(
                "{path}: array length {} exceeds maxItems {max_items}",
                items_arr.len()
            ));
        }
        if let Some(items_schema) = obj.get("items") {
            match items_schema {
                Value::Array(tuple_schemas) => {
                    for (idx, item_schema) in tuple_schemas.iter().enumerate() {
                        if let Some(elem) = items_arr.get(idx) {
                            validate_at(
                                &format!("{path}[{idx}]"),
                                elem,
                                item_schema,
                                depth + 1,
                                errors,
                            );
                        }
                    }
                }
                single_schema => {
                    for (idx, elem) in items_arr.iter().enumerate() {
                        validate_at(
                            &format!("{path}[{idx}]"),
                            elem,
                            single_schema,
                            depth + 1,
                            errors,
                        );
                    }
                }
            }
        }
    }

    if let Some(map) = instance.as_object() {
        if let Some(required) = obj.get("required").and_then(Value::as_array) {
            for req in required.iter().filter_map(Value::as_str) {
                if !map.contains_key(req) {
                    errors.push(format!("{path}: missing required property `{req}`"));
                }
            }
        }

        let properties = obj.get("properties").and_then(Value::as_object);
        if let Some(props) = properties {
            for (prop_name, prop_schema) in props {
                if let Some(prop_val) = map.get(prop_name) {
                    validate_at(
                        &format!("{path}.{prop_name}"),
                        prop_val,
                        prop_schema,
                        depth + 1,
                        errors,
                    );
                }
            }
        }

        if let Some(additional) = obj.get("additionalProperties") {
            for (key, val) in map {
                let is_known = properties.is_some_and(|props| props.contains_key(key));
                if !is_known {
                    match additional {
                        Value::Bool(false) => {
                            errors.push(format!(
                                "{path}.{key}: additional property `{key}` is not allowed"
                            ));
                        }
                        Value::Bool(true) => {}
                        sub_schema => {
                            validate_at(
                                &format!("{path}.{key}"),
                                val,
                                sub_schema,
                                depth + 1,
                                errors,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn matches_type(value: &Value, expected: &str) -> bool {
    match expected {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => match value {
            Value::Number(n) => {
                n.is_i64()
                    || n.is_u64()
                    || n.as_f64()
                        .is_some_and(|f| f.is_finite() && f.fract() == 0.0)
            }
            _ => false,
        },
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    }
}

const fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
