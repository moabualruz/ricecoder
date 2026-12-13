use ricecoder_mcp::{error::Error, ToolMarshaler};
use serde_json::{json, Value};

fn m() -> ToolMarshaler {
    ToolMarshaler::default()
}

fn validation(r: ricecoder_mcp::Result<Value>) -> String {
    match r {
        Err(Error::ValidationError(m)) => m,
        other => panic!("expected validation error, got {other:?}"),
    }
}

#[test]
fn input_must_be_object_or_null() {
    assert_eq!(
        m().marshal_input(&json!({"a": 1})).unwrap(),
        json!({"a": 1})
    );
    assert_eq!(m().marshal_input(&Value::Null).unwrap(), Value::Null);
    for bad in [json!(1), json!("s"), json!([1]), json!(true)] {
        assert!(matches!(
            m().marshal_input(&bad),
            Err(Error::ParameterValidationError(msg)) if msg.contains("object or null")
        ));
    }
}

#[test]
fn output_passes_through_for_every_json_type() {
    for v in [
        json!(null),
        json!(1),
        json!("s"),
        json!([1]),
        json!({"a": 1}),
        json!(false),
    ] {
        assert_eq!(ToolMarshaler::new().unmarshal_output(&v).unwrap(), v);
    }
}

#[test]
fn string_conversion() {
    assert_eq!(m().convert_type(&json!("x"), "string").unwrap(), json!("x"));
    assert_eq!(m().convert_type(&json!(12), "string").unwrap(), json!("12"));
    assert_eq!(
        m().convert_type(&json!(true), "string").unwrap(),
        json!("true")
    );
    assert_eq!(
        m().convert_type(&Value::Null, "string").unwrap(),
        json!("null")
    );
    assert_eq!(
        validation(m().convert_type(&json!([1]), "string")),
        "Cannot convert array to string"
    );
    assert_eq!(
        validation(m().convert_type(&json!({}), "string")),
        "Cannot convert object to string"
    );
}

#[test]
fn number_conversion() {
    assert_eq!(m().convert_type(&json!(3), "number").unwrap(), json!(3));
    assert_eq!(
        m().convert_type(&json!("2.5"), "number").unwrap(),
        json!(2.5)
    );
    assert_eq!(
        validation(m().convert_type(&json!("abc"), "number")),
        "Cannot convert 'abc' to number"
    );
    assert_eq!(
        validation(m().convert_type(&json!(true), "number")),
        "Cannot convert boolean to number"
    );
}

#[test]
fn boolean_conversion_is_case_insensitive_for_strings() {
    assert_eq!(
        m().convert_type(&json!(false), "boolean").unwrap(),
        json!(false)
    );
    assert_eq!(
        m().convert_type(&json!("TRUE"), "boolean").unwrap(),
        json!(true)
    );
    assert_eq!(
        m().convert_type(&json!("False"), "boolean").unwrap(),
        json!(false)
    );
    assert_eq!(
        validation(m().convert_type(&json!("yes"), "boolean")),
        "Cannot convert 'yes' to boolean"
    );
    assert_eq!(
        validation(m().convert_type(&json!(1), "boolean")),
        "Cannot convert number to boolean"
    );
}

#[test]
fn container_conversion_and_unknown_targets() {
    assert_eq!(m().convert_type(&json!([1]), "array").unwrap(), json!([1]));
    assert_eq!(
        validation(m().convert_type(&json!("s"), "array")),
        "Cannot convert string to array"
    );
    assert_eq!(
        m().convert_type(&json!({"a": 1}), "object").unwrap(),
        json!({"a": 1})
    );
    assert_eq!(
        validation(m().convert_type(&Value::Null, "object")),
        "Cannot convert null to object"
    );
    assert_eq!(
        validation(m().convert_type(&json!(1), "uuid")),
        "Unknown target type: uuid"
    );
}
