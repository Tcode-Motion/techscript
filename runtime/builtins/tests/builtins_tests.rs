use techscript_builtins::BuiltinRegistry;
use techscript_interpreter::Value;

#[test]
fn test_builtins_length() {
    let registry = BuiltinRegistry::new();
    assert!(registry.has_function("length"));
    assert!(!registry.has_function("len"));
    assert!(registry.has_function("say"));

    let args = vec![Value::Str("hello".to_string())];
    let val = registry.call("length", &args).expect("length should run");
    assert_eq!(val, Value::Int(5));

    let err = registry.call("length", &[Value::Int(42)]);
    assert!(err.is_err());
}
