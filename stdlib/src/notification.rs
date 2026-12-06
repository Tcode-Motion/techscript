use crate::{StdFunction, StdlibModule, StdlibRegistry};
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{
    context::Capability,
    error::{RuntimeError, RuntimeErrorKind},
    value::RuntimeValue,
};

impl StdlibRegistry {
    pub fn register_notification(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "show".to_string(),
            Rc::new(StdFunction {
                name: "show".to_string(),
                arity: 2,
                callback: |ctx, args| {
                    if !ctx.config.capabilities.contains(&Capability::Process) {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Security policy violation: Process capability is denied"
                                    .to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    let title = args[0].to_string();
                    let body = args[1].to_string();
                    #[cfg(target_os = "windows")]
                    {
                        use base64::Engine;
                        use std::process::Command;

                        let b64_title = base64::engine::general_purpose::STANDARD.encode(title.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>());
                        let b64_body = base64::engine::general_purpose::STANDARD.encode(body.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>());

                        let script = format!(
                            "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show([System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('{}')), [System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('{}')))",
                            b64_body, b64_title
                        );
                        let b64_script = base64::engine::general_purpose::STANDARD.encode(script.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>());

                        let _ = Command::new("powershell")
                            .args(["-EncodedCommand", &b64_script])
                            .spawn();
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = std::process::Command::new("notify-send")
                            .args([&title, &body])
                            .spawn();
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        exports.insert(
            "alert".to_string(),
            Rc::new(StdFunction {
                name: "alert".to_string(),
                arity: 1,
                callback: |ctx, args| {
                    if !ctx.config.capabilities.contains(&Capability::Process) {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidOperation(
                                "Security policy violation: Process capability is denied"
                                    .to_string(),
                            ),
                            None,
                            None,
                        ));
                    }
                    let msg = args[0].to_string();
                    #[cfg(target_os = "windows")]
                    {
                        use base64::Engine;
                        use std::process::Command;

                        let b64_msg = base64::engine::general_purpose::STANDARD.encode(msg.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>());

                        let script = format!(
                            "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show([System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('{}')), 'Alert')",
                            b64_msg
                        );
                        let b64_script = base64::engine::general_purpose::STANDARD.encode(script.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>());

                        let _ = Command::new("powershell")
                            .args(["-EncodedCommand", &b64_script])
                            .spawn();
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = std::process::Command::new("notify-send")
                            .args(["Alert", &msg])
                            .spawn();
                    }
                    Ok(RuntimeValue::Null)
                },
            }),
        );

        self.register_module(
            "std.notification",
            StdlibModule {
                name: "std.notification".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: vec![Capability::Process],
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_register_notification() {
        let mut registry = StdlibRegistry {
            modules: std::collections::HashMap::new(),
        };
        registry.register_notification();

        assert!(registry.has_module("std.notification"));

        let module = registry.get_module("std.notification").unwrap();
        assert_eq!(module.name, "std.notification");

        let show = module.exports.get("show").unwrap();
        assert_eq!(show.name(), "show");
        assert_eq!(show.arity(), 2);

        let alert = module.exports.get("alert").unwrap();
        assert_eq!(alert.name(), "alert");
        assert_eq!(alert.arity(), 1);
    }

    #[test]
    fn test_alert_execution_with_special_characters() {
        use std::collections::HashSet;
        use techscript_runtime::context::{RuntimeConfig, RuntimeContext};

        let mut registry = StdlibRegistry {
            modules: std::collections::HashMap::new(),
        };
        registry.register_notification();

        let module = registry.get_module("std.notification").unwrap();
        let alert = module.exports.get("alert").unwrap();

        let mut caps = HashSet::new();
        caps.insert(Capability::Process);
        let mut ctx = RuntimeContext::new(RuntimeConfig {
            strict_mode: false,
            max_recursion_depth: 1000,
            enable_assertions: true,
            capabilities: caps,
            policy: None,
            script_args: None,
            max_steps: None,
            output_buffer: None,
        });

        // Test alert with quotes and special characters to ensure escaping/encoding safety
        let result = alert.call(
            &mut ctx,
            vec![RuntimeValue::Str("Hello 'world' \"& calc.exe;".to_string())],
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_alert_capability_denied() {
        use std::collections::HashSet;
        use techscript_runtime::context::{RuntimeConfig, RuntimeContext};

        let mut registry = StdlibRegistry {
            modules: std::collections::HashMap::new(),
        };
        registry.register_notification();

        let module = registry.get_module("std.notification").unwrap();
        let alert = module.exports.get("alert").unwrap();

        let mut ctx = RuntimeContext::new(RuntimeConfig {
            strict_mode: false,
            max_recursion_depth: 1000,
            enable_assertions: true,
            capabilities: HashSet::new(), // Deny all capabilities including Process
            policy: None,
            script_args: None,
            max_steps: None,
            output_buffer: None,
        });

        let result = alert.call(&mut ctx, vec![RuntimeValue::Str("Test alert".to_string())]);
        assert!(result.is_err());
    }
}
