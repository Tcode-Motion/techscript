use techscript_runtime::value::RuntimeValue;
use techscript_stdlib::StdlibRegistry;

#[test]
fn stdlib_all_exports_and_constants_are_non_null() {
    let registry = StdlibRegistry::new();
    assert!(
        !registry.modules.is_empty(),
        "StdlibRegistry should register modules"
    );

    for (mod_name, module) in &registry.modules {
        for (const_name, val) in &module.constants {
            assert!(
                !matches!(val, RuntimeValue::Null),
                "Module '{}' constant '{}' must not be Null",
                mod_name,
                const_name
            );
        }
    }

    let math = registry
        .modules
        .get("std.math")
        .expect("std.math must exist");
    assert!(matches!(
        math.constants.get("pi"),
        Some(RuntimeValue::Float(_))
    ));
    assert!(matches!(
        math.constants.get("e"),
        Some(RuntimeValue::Float(_))
    ));

    let regex = registry
        .modules
        .get("std.regex")
        .expect("std.regex must exist");
    for key in [
        "matches",
        "full_match",
        "find",
        "find_all",
        "captures",
        "replace",
    ] {
        assert!(
            regex.exports.contains_key(key),
            "std.regex missing export '{}'",
            key
        );
    }

    let collections = registry
        .modules
        .get("std.collections")
        .expect("std.collections must exist");
    assert!(collections.exports.contains_key("reverse"));
    assert!(collections.exports.contains_key("sort"));

    let datetime = registry
        .modules
        .get("std.datetime")
        .expect("std.datetime must exist");
    assert!(datetime.exports.contains_key("now"));

    let uuid = registry
        .modules
        .get("std.uuid")
        .expect("std.uuid must exist");
    assert!(uuid.exports.contains_key("v4"));
    assert!(uuid.exports.contains_key("uuid_v4"));

    let encoding = registry
        .modules
        .get("std.encoding")
        .expect("std.encoding must exist");
    assert!(encoding.exports.contains_key("to_base64"));
    assert!(encoding.exports.contains_key("from_base64"));

    let csv = registry.modules.get("std.csv").expect("std.csv must exist");
    assert!(csv.exports.contains_key("encode"));
    assert!(csv.exports.contains_key("decode"));
}
