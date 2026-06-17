use super::validate::{
    validate_email, validate_hex_string, validate_instrument_id, validate_phone, validate_price,
    validate_quantity, validate_symbol, validate_timestamp, validate_uuid, EmailValidator,
    EnumValidator, FieldValidator, MessageValidator, NumericRangeValidator, RegexValidator,
    RequiredValidator, Severity, StringLengthValidator, ValidationResult,
};
use serde_json::{json, Value};

fn error_codes(result: &ValidationResult) -> Vec<&str> {
    result.errors.iter().map(|err| err.code.as_str()).collect()
}

fn error_fields(result: &ValidationResult) -> Vec<&str> {
    result.errors.iter().map(|err| err.field.as_str()).collect()
}

#[test]
fn validation_result_valid_starts_empty() {
    let result = ValidationResult::valid();
    assert!(result.valid);
    assert!(!result.has_errors());
    assert!(!result.has_warnings());
    assert!(result.errors.is_empty());
    assert!(result.warnings.is_empty());
}

#[test]
fn validation_result_error_sets_error_severity() {
    let result = ValidationResult::error("price", "invalid_price", "Price must be positive");
    assert!(!result.valid);
    assert!(result.has_errors());
    assert_eq!(result.errors[0].field, "price");
    assert_eq!(result.errors[0].code, "invalid_price");
    assert_eq!(result.errors[0].severity, Severity::Error);
}

#[test]
fn validation_result_combine_merges_errors_and_warnings() {
    let mut result = ValidationResult::valid();
    result.add_warning("deprecated field");
    result.combine(ValidationResult::error(
        "side",
        "invalid_side",
        "Invalid side",
    ));
    assert!(!result.valid);
    assert_eq!(result.warnings, vec!["deprecated field"]);
    assert_eq!(error_codes(&result), vec!["invalid_side"]);
}

#[test]
fn required_validator_rejects_missing_value() {
    let validator = RequiredValidator;
    assert!(validator.validate(&Some("present"), "account_id").valid);
    let missing: Option<&str> = None;
    let result = validator.validate(&missing, "account_id");
    assert_eq!(error_codes(&result), vec!["required"]);
}

#[test]
fn string_length_validator_checks_min_and_max_boundaries() {
    let validator = StringLengthValidator {
        min: Some(3),
        max: Some(5),
    };
    assert!(validator.validate(&"abcd".to_string(), "symbol").valid);
    assert_eq!(
        error_codes(&validator.validate(&"ab".to_string(), "symbol")),
        vec!["min_length"]
    );
    assert_eq!(
        error_codes(&validator.validate(&"abcdef".to_string(), "symbol")),
        vec!["max_length"]
    );
}

#[test]
fn numeric_range_validator_checks_min_and_max_boundaries() {
    let validator = NumericRangeValidator {
        min: Some(1.0),
        max: Some(10.0),
    };
    assert!(validator.validate(&5.0, "quantity").valid);
    assert_eq!(
        error_codes(&validator.validate(&0.5, "quantity")),
        vec!["min_value"]
    );
    assert_eq!(
        error_codes(&validator.validate(&10.5, "quantity")),
        vec!["max_value"]
    );
}

#[test]
fn regex_validator_accepts_matching_values_only() {
    let validator = RegexValidator {
        pattern: r"^[A-Z]{3}$",
    };
    assert!(validator.validate(&"USD".to_string(), "currency").valid);
    assert_eq!(
        error_codes(&validator.validate(&"usd".to_string(), "currency")),
        vec!["pattern_mismatch"]
    );
}

#[test]
fn enum_validator_accepts_configured_variants_only() {
    let validator = EnumValidator {
        variants: &["buy", "sell"],
    };
    assert!(validator.validate(&"buy".to_string(), "side").valid);
    assert_eq!(
        error_codes(&validator.validate(&"hold".to_string(), "side")),
        vec!["invalid_value"]
    );
}

#[test]
fn email_validator_accepts_basic_email_format_only() {
    let validator = EmailValidator;
    assert!(
        validator
            .validate(&"trader@example.com".to_string(), "email")
            .valid
    );
    assert_eq!(
        error_codes(&validator.validate(&"not-an-email".to_string(), "email")),
        vec!["invalid_email"]
    );
}

#[test]
fn message_validator_runs_registered_field_validator_for_matching_type() {
    let mut validator = MessageValidator::new();
    validator.register_field_validator(
        0x2001,
        Box::new(|value: &Value| {
            if value.get("side") == Some(&json!("buy")) {
                ValidationResult::valid()
            } else {
                ValidationResult::error("side", "not_buy", "Expected buy side")
            }
        }),
    );

    let result = validator.validate(0x2001, 3, br#"{"side":"sell"}"#);
    assert!(error_codes(&result).contains(&"not_buy"));
}

#[test]
fn message_validator_runs_custom_validator_even_for_unparseable_payload() {
    let mut validator = MessageValidator::new();
    validator.register_custom_validator(Box::new(|message_type, payload| {
        if message_type == 0x2001 && payload == b"not-json" {
            ValidationResult::error(
                "payload",
                "custom_rejection",
                "Rejected by custom validator",
            )
        } else {
            ValidationResult::valid()
        }
    }));

    let result = validator.validate(0x2001, 3, b"not-json");
    assert!(error_codes(&result).contains(&"custom_rejection"));
}

#[test]
fn validate_order_payload_accepts_market_order_without_price() {
    let payload = json!({"side":"buy", "type":"market", "quantity": 10.0});
    let result = MessageValidator::validate_order_payload(&payload);
    assert!(result.valid);
}

#[test]
fn validate_order_payload_accepts_limit_order_with_price_and_tif() {
    let payload = json!({"side":"sell", "type":"limit", "quantity": 2.5, "price": 42.25, "time_in_force":"gtc"});
    assert!(MessageValidator::validate_order_payload(&payload).valid);
}

#[test]
fn validate_order_payload_reports_missing_required_fields() {
    let result = MessageValidator::validate_order_payload(&json!({}));
    assert_eq!(
        error_fields(&result),
        vec!["side", "type", "quantity", "price"]
    );
    assert!(error_codes(&result).iter().all(|code| *code == "required"));
}

#[test]
fn validate_order_payload_reports_type_mismatches_as_missing_fields() {
    let payload = json!({"side": 1, "type": true, "quantity": "10", "price": "99"});
    let result = MessageValidator::validate_order_payload(&payload);
    assert_eq!(
        error_fields(&result),
        vec!["side", "type", "quantity", "price"]
    );
}

#[test]
fn validate_order_payload_rejects_invalid_business_values() {
    let payload = json!({
        "side": "hold",
        "type": "iceberg",
        "quantity": -1.0,
        "price": -10.0,
        "time_in_force": "forever"
    });
    let result = MessageValidator::validate_order_payload(&payload);
    assert_eq!(
        error_codes(&result),
        vec![
            "invalid_side",
            "invalid_type",
            "invalid_quantity",
            "invalid_price",
            "invalid_tif"
        ]
    );
}

#[test]
fn validate_order_payload_rejects_quantity_above_pipeline_maximum() {
    let payload = json!({"side":"buy", "type":"market", "quantity": 1_000_001.0});
    let result = MessageValidator::validate_order_payload(&payload);
    assert_eq!(error_codes(&result), vec!["max_exceeded"]);
}

#[test]
fn validate_account_payload_accepts_supported_currency_amounts() {
    let payload = json!({"amount": 1000.0, "currency": "USD"});
    assert!(MessageValidator::validate_account_payload(&payload).valid);
}

#[test]
fn validate_account_payload_rejects_invalid_amount_and_currency() {
    let payload = json!({"amount": -1.0, "currency": "DOGE"});
    let result = MessageValidator::validate_account_payload(&payload);
    assert_eq!(
        error_codes(&result),
        vec!["invalid_amount", "invalid_currency"]
    );
}

#[test]
fn validate_account_payload_rejects_amount_above_maximum() {
    let payload = json!({"amount": 1_000_000_001.0, "currency": "USD"});
    let result = MessageValidator::validate_account_payload(&payload);
    assert_eq!(error_codes(&result), vec!["max_exceeded"]);
}

#[test]
fn duplicated_business_rule_quantity_limits_are_visible() {
    // validate.rs rejects quantities above 1,000,000 in order payloads, while the
    // convenience quantity validator allows values below 100,000,000. This test
    // captures the duplicated business-rule boundary so future refactors can
    // reconcile it with ComplianceAuditor.java-style position checks.
    assert!(validate_quantity(50_000_000.0));
    let result = MessageValidator::validate_order_payload(
        &json!({"side":"buy", "type":"market", "quantity": 50_000_000.0}),
    );
    assert_eq!(error_codes(&result), vec!["max_exceeded"]);
}

#[test]
fn convenience_email_phone_and_uuid_validators_cover_valid_and_invalid_values() {
    assert!(validate_email("desk@example.com"));
    assert!(!validate_email("desk"));
    assert!(validate_phone("+1 (416) 555-0100"));
    assert!(!validate_phone("12345"));
    assert!(validate_uuid("550e8400-e29b-41d4-a716-446655440000"));
    assert!(!validate_uuid("550E8400-E29B-41D4-A716-446655440000"));
}

#[test]
fn convenience_hex_and_timestamp_validators_cover_integrity_edges() {
    assert!(validate_hex_string("deadBEEF", 4));
    assert!(!validate_hex_string("deadbee", 4));
    assert!(!validate_hex_string("deadbeeg", 4));
    assert!(validate_timestamp(946684800000));
    assert!(validate_timestamp(4102444800000));
    assert!(!validate_timestamp(946684799999));
    assert!(!validate_timestamp(4102444800001));
}

#[test]
fn convenience_symbol_and_instrument_id_validators_cover_format_edges() {
    assert!(validate_symbol("BTC/USD"));
    assert!(validate_symbol("ETH2/USDT"));
    assert!(!validate_symbol("btc/usd"));
    assert!(!validate_symbol("BTC-USD"));
    assert!(validate_instrument_id("btcperp01"));
    assert!(!validate_instrument_id("BTC-PERP"));
}

#[test]
fn convenience_price_validator_rejects_zero_negative_huge_and_nan() {
    assert!(validate_price(1234.56789));
    assert!(!validate_price(0.0));
    assert!(!validate_price(-1.0));
    assert!(!validate_price(1_000_000_000.0));
    assert!(!validate_price(f64::NAN));
}

#[test]
fn convenience_quantity_validator_rejects_zero_negative_and_huge_values() {
    assert!(validate_quantity(1.0));
    assert!(validate_quantity(99_999_999.0));
    assert!(!validate_quantity(0.0));
    assert!(!validate_quantity(-1.0));
    assert!(!validate_quantity(100_000_000.0));
    assert!(!validate_quantity(f64::INFINITY));
}
