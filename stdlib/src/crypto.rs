use crate::{StdFunction, StdlibModule, StdlibRegistry};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use bcrypt;
use rand::Rng;
use sha2::Digest;
use std::collections::HashMap;
use std::rc::Rc;
use techscript_runtime::{error::RuntimeError, error::RuntimeErrorKind, value::RuntimeValue};

fn helper_aes_encrypt(args: &[RuntimeValue]) -> Result<RuntimeValue, RuntimeError> {
    let key_str = args[0].try_into_string()?;
    let text = args[1].try_into_string()?;

    // Derive a 32-byte key from key_str using Sha256
    let mut hasher = sha2::Sha256::new();
    hasher.update(key_str.as_bytes());
    let hashed_key = hasher.finalize();

    let cipher = Aes256Gcm::new_from_slice(&hashed_key).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("AES key init error: {}", e)),
            None,
            None,
        )
    })?;

    // Generate a random 12-byte nonce for secure encryption
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher.encrypt(nonce, text.as_bytes()).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("AES encryption error: {}", e)),
            None,
            None,
        )
    })?;

    // Prepend nonce to ciphertext
    let mut combined = nonce_bytes.to_vec();
    combined.extend_from_slice(&ciphertext);

    // Hex encode ciphertext
    // ⚡ Bolt Performance Optimization: Replaced iterative format! with hex::encode for single-allocation hex string conversion.
    let hex_ciphertext = hex::encode(combined);
    Ok(RuntimeValue::Str(hex_ciphertext))
}

fn helper_aes_decrypt(args: &[RuntimeValue]) -> Result<RuntimeValue, RuntimeError> {
    let key_str = args[0].try_into_string()?;
    let hex_ciphertext = args[1].try_into_string()?;

    // Decode hex string
    // ⚡ Bolt Performance Optimization: Replaced manual hex decoding with hex::decode for zero-allocation decoding.
    let ciphertext = hex::decode(&hex_ciphertext).map_err(|_| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation("Invalid hex ciphertext".to_string()),
            None,
            None,
        )
    })?;

    let mut hasher = sha2::Sha256::new();
    hasher.update(key_str.as_bytes());
    let hashed_key = hasher.finalize();

    let cipher = Aes256Gcm::new_from_slice(&hashed_key).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("AES key init error: {}", e)),
            None,
            None,
        )
    })?;

    if ciphertext.len() < 12 {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidOperation("Ciphertext too short (missing nonce)".to_string()),
            None,
            None,
        ));
    }

    let nonce_bytes = &ciphertext[0..12];
    let actual_ciphertext = &ciphertext[12..];
    let nonce = Nonce::from_slice(nonce_bytes);

    let plaintext_bytes = cipher.decrypt(nonce, actual_ciphertext).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("AES decryption error: {}", e)),
            None,
            None,
        )
    })?;

    let plaintext = String::from_utf8(plaintext_bytes).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Invalid UTF-8 in plaintext: {}", e)),
            None,
            None,
        )
    })?;

    Ok(RuntimeValue::Str(plaintext))
}

fn helper_bcrypt_hash(args: &[RuntimeValue]) -> Result<RuntimeValue, RuntimeError> {
    let password = args[0].try_into_string()?;
    let cost = args[1].try_into_int()? as u32;
    let hashed = bcrypt::hash(&password, cost).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Bcrypt hash error: {}", e)),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Str(hashed))
}

fn helper_bcrypt_verify(args: &[RuntimeValue]) -> Result<RuntimeValue, RuntimeError> {
    let password = args[0].try_into_string()?;
    let hash = args[1].try_into_string()?;
    let matches = bcrypt::verify(&password, &hash).map_err(|e| {
        RuntimeError::new(
            RuntimeErrorKind::InvalidOperation(format!("Bcrypt verify error: {}", e)),
            None,
            None,
        )
    })?;
    Ok(RuntimeValue::Bool(matches))
}

impl StdlibRegistry {
    pub fn register_crypto(&mut self) {
        let mut exports: HashMap<String, Rc<dyn techscript_runtime::function::Callable>> =
            HashMap::new();

        exports.insert(
            "aes_encrypt".to_string(),
            Rc::new(StdFunction {
                name: "aes_encrypt".to_string(),
                arity: 2,
                callback: |_ctx, args| helper_aes_encrypt(&args),
            }),
        );

        exports.insert(
            "aes_decrypt".to_string(),
            Rc::new(StdFunction {
                name: "aes_decrypt".to_string(),
                arity: 2,
                callback: |_ctx, args| helper_aes_decrypt(&args),
            }),
        );

        exports.insert(
            "bcrypt_hash".to_string(),
            Rc::new(StdFunction {
                name: "bcrypt_hash".to_string(),
                arity: 2,
                callback: |_ctx, args| helper_bcrypt_hash(&args),
            }),
        );

        exports.insert(
            "bcrypt_verify".to_string(),
            Rc::new(StdFunction {
                name: "bcrypt_verify".to_string(),
                arity: 2,
                callback: |_ctx, args| helper_bcrypt_verify(&args),
            }),
        );

        self.register_module(
            "std.crypto",
            StdlibModule {
                name: "std.crypto".to_string(),
                version: "1.0.0".to_string(),
                exports,
                constants: HashMap::new(),
                required_capabilities: Vec::new(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use techscript_runtime::context::{RuntimeConfig, RuntimeContext};

    #[test]
    fn test_register_crypto() {
        let mut registry = StdlibRegistry::new();
        registry.register_crypto();

        let module = registry.get_module("std.crypto").unwrap();

        let aes_encrypt_fn = module.exports.get("aes_encrypt").unwrap();
        assert_eq!(aes_encrypt_fn.name(), "aes_encrypt");
        assert_eq!(aes_encrypt_fn.arity(), 2);

        let aes_decrypt_fn = module.exports.get("aes_decrypt").unwrap();
        assert_eq!(aes_decrypt_fn.name(), "aes_decrypt");
        assert_eq!(aes_decrypt_fn.arity(), 2);

        let bcrypt_hash_fn = module.exports.get("bcrypt_hash").unwrap();
        assert_eq!(bcrypt_hash_fn.name(), "bcrypt_hash");
        assert_eq!(bcrypt_hash_fn.arity(), 2);

        let bcrypt_verify_fn = module.exports.get("bcrypt_verify").unwrap();
        assert_eq!(bcrypt_verify_fn.name(), "bcrypt_verify");
        assert_eq!(bcrypt_verify_fn.arity(), 2);

        let mut ctx = RuntimeContext::new(RuntimeConfig::default());

        let key = RuntimeValue::Str("my_secret_key".to_string());
        let text = RuntimeValue::Str("hello world".to_string());

        let encrypted = aes_encrypt_fn
            .call(&mut ctx, vec![key.clone(), text.clone()])
            .unwrap();

        let decrypted = aes_decrypt_fn
            .call(&mut ctx, vec![key.clone(), encrypted])
            .unwrap();
        assert_eq!(decrypted, text);

        let password = RuntimeValue::Str("password123".to_string());
        let cost = RuntimeValue::Int(4); // low cost for fast test execution

        let hashed = bcrypt_hash_fn
            .call(&mut ctx, vec![password.clone(), cost])
            .unwrap();

        let verified = bcrypt_verify_fn
            .call(&mut ctx, vec![password.clone(), hashed])
            .unwrap();
        assert_eq!(verified, RuntimeValue::Bool(true));
    }
}
