//! TEE Enclave Simulation
//! 
//! This module simulates a Trusted Execution Environment (TEE) for secure key storage
//! and transaction signing. In production, this would run inside Intel SGX or AMD SEV.
//! 
//! Security Model:
//! - Private keys never leave the enclave boundary
//! - All decryption happens inside the enclave
//! - Attestation provides proof of correct execution
//! - Memory is automatically zeroed on drop (zeroize)

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Sha256, Digest};
use std::collections::HashMap;
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Enclave errors
#[derive(Error, Debug)]
pub enum EnclaveError {
    #[error("Key not found: {0}")]
    KeyNotFound(String),
    #[error("Decryption failed: {0}")]
    DecryptionFailed(String),
    #[error("Invalid trade command: {0}")]
    InvalidCommand(String),
    #[error("Signing failed: {0}")]
    SigningFailed(String),
    #[error("Attestation failed: {0}")]
    AttestationFailed(String),
    #[error("Access denied: {0}")]
    AccessDenied(String),
}

/// Securely stored private key with automatic zeroization
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SecureKey {
    #[zeroize(skip)]
    pub public_key: [u8; 32],
    private_key: [u8; 32],
}

impl SecureKey {
    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        let verifying_key = signing_key.verifying_key();
        
        let mut private_bytes = [0u8; 32];
        let mut public_bytes = [0u8; 32];
        private_bytes.copy_from_slice(&signing_key.to_bytes());
        public_bytes.copy_from_slice(verifying_key.as_bytes());
        
        // Clear the original signing key from stack
        drop(signing_key);
        
        Self {
            public_key: public_bytes,
            private_key: private_bytes,
        }
    }
    
    pub fn from_bytes(secret: [u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(&secret);
        let verifying_key = signing_key.verifying_key();
        
        let mut public_bytes = [0u8; 32];
        public_bytes.copy_from_slice(verifying_key.as_bytes());
        
        Self {
            public_key: public_bytes,
            private_key: secret,
        }
    }
    
    pub fn sign(&self, message: &[u8]) -> Result<[u8; 64], EnclaveError> {
        let signing_key = SigningKey::from_bytes(&self.private_key);
        let signature = signing_key.sign(message);
        let mut sig_bytes = [0u8; 64];
        sig_bytes.copy_from_slice(&signature.to_bytes());
        Ok(sig_bytes)
    }
}

/// Encrypted trade command from AI
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EncryptedTradeCommand {
    /// Encrypted payload (aes-256-gcm)
    pub ciphertext: String,
    /// Nonce for decryption
    pub nonce: String,
    /// Public key of sender (for verification)
    pub sender_pubkey: String,
    /// Signature of the encrypted payload
    pub signature: String,
}

/// Decrypted trade command (only exists inside enclave)
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TradeCommand {
    pub market: String,      // e.g., "SOL-PERP"
    pub side: TradeSide,     // Buy or Sell
    pub size: f64,          // Position size
    pub price: Option<f64>, // Limit price (None for market orders)
    pub order_type: OrderType,
    pub timestamp: u64,     // Unix timestamp for replay protection
    pub nonce: u64,         // Unique nonce for this command
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum TradeSide {
    Buy,
    Sell,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum OrderType {
    Market,
    Limit,
    StopMarket,
    StopLimit,
}

/// Signed transaction ready for broadcast
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SignedTransaction {
    pub signature: String,
    pub public_key: String,
    pub transaction_data: String,
    pub market: String,
}

/// TEE Attestation report
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AttestationReport {
    pub enclave_hash: String,
    pub public_key: String,
    pub timestamp: u64,
    pub quote: String,
}

/// The main enclave - simulates TEE environment
pub struct TeeEnclave {
    keys: HashMap<String, SecureKey>,
    decryption_key: [u8; 32], // Shared secret for AI -> Enclave encryption
    enclave_measurement: String,
}

impl TeeEnclave {
    pub fn new() -> Self {
        // Generate enclave measurement (hash of enclave code)
        let measurement = Self::compute_measurement();
        
        // Generate shared decryption key for AI communication
        let mut decryption_key = [0u8; 32];
        OsRng.fill_bytes(&mut decryption_key);
        
        Self {
            keys: HashMap::new(),
            decryption_key,
            enclave_measurement: measurement,
        }
    }
    
    /// Compute enclave code measurement (simulation)
    fn compute_measurement() -> String {
        let code = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
        let mut hasher = Sha256::new();
        hasher.update(code);
        hex::encode(hasher.finalize())
    }
    
    /// Store a new key securely (only callable during secure provisioning)
    pub fn provision_key(&mut self, name: &str, secret: [u8; 32]) -> Result<String, EnclaveError> {
        let key = SecureKey::from_bytes(secret);
        let pubkey_hex = hex::encode(key.public_key);
        self.keys.insert(name.to_string(), key);
        Ok(pubkey_hex)
    }
    
    /// Get public key (safe to expose)
    pub fn get_public_key(&self, name: &str) -> Result<String, EnclaveError> {
        self.keys.get(name)
            .map(|k| hex::encode(k.public_key))
            .ok_or_else(|| EnclaveError::KeyNotFound(name.to_string()))
    }
    
    /// Get the enclave's public encryption key for AI to use
    pub fn get_encryption_pubkey(&self) -> String {
        hex::encode(&self.decryption_key)
    }
    
    /// Decrypt and process trade command (the core TEE function)
    /// AI sends encrypted commands, enclave decrypts internally
    pub fn process_trade_command(
        &self, 
        encrypted: &EncryptedTradeCommand,
        key_name: &str
    ) -> Result<SignedTransaction, EnclaveError> {
        // Verify sender signature first (outer layer)
        self.verify_sender(encrypted)?;
        
        // Decrypt the payload (inner layer) - AI NEVER sees this
        let plaintext = self.decrypt(&encrypted.ciphertext, &encrypted.nonce)?;
        
        // Parse trade command
        let command: TradeCommand = serde_json::from_slice(&plaintext)
            .map_err(|e| EnclaveError::InvalidCommand(e.to_string()))?;
        
        // Validate command (replay protection, timestamp window, etc.)
        self.validate_command(&command)?;
        
        // Build 01.xyz transaction
        let tx_data = self.build_transaction(&command)?;
        
        // Sign with the requested key
        let key = self.keys.get(key_name)
            .ok_or_else(|| EnclaveError::KeyNotFound(key_name.to_string()))?;
        
        let message_hash = Self::hash_transaction(&tx_data);
        let signature = key.sign(&message_hash)?;
        
        Ok(SignedTransaction {
            signature: hex::encode(signature),
            public_key: hex::encode(key.public_key),
            transaction_data: tx_data,
            market: command.market.clone(),
        })
    }
    
    /// Decrypt AI command using AES-256-GCM
    fn decrypt(&self, ciphertext: &str, nonce: &str) -> Result<Vec<u8>, EnclaveError> {
        let ct_bytes = hex::decode(ciphertext)
            .map_err(|e| EnclaveError::DecryptionFailed(e.to_string()))?;
        let nonce_bytes = hex::decode(nonce)
            .map_err(|e| EnclaveError::DecryptionFailed(e.to_string()))?;
        
        let key = Key::<Aes256Gcm>::from_slice(&self.decryption_key);
        let cipher = Aes256Gcm::new(key);
        let nonce = Nonce::from_slice(&nonce_bytes);
        
        cipher.decrypt(nonce, ct_bytes.as_ref())
            .map_err(|e| EnclaveError::DecryptionFailed(e.to_string()))
            .map(|pt| pt.to_vec())
    }
    
    /// Verify AI sender signature
    fn verify_sender(&self, encrypted: &EncryptedTradeCommand) -> Result<(), EnclaveError> {
        // In production: verify against known AI public key
        // For prototype: accept all (with logging)
        let _sender_pubkey = hex::decode(&encrypted.sender_pubkey)
            .map_err(|e| EnclaveError::AccessDenied(e.to_string()))?;
        
        // TODO: Verify signature of ciphertext
        // This prevents tampering with encrypted commands
        
        Ok(())
    }
    
    /// Validate command parameters and prevent replay attacks
    fn validate_command(&self, command: &TradeCommand) -> Result<(), EnclaveError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        
        // Check timestamp is within 60 seconds (prevent replay)
        if command.timestamp < now - 60 || command.timestamp > now + 60 {
            return Err(EnclaveError::InvalidCommand(
                format!("Timestamp out of valid window: {} vs {}", command.timestamp, now)
            ));
        }
        
        // Validate market format (basic check)
        if !command.market.contains('-') {
            return Err(EnclaveError::InvalidCommand(
                "Invalid market format".to_string()
            ));
        }
        
        // Validate size
        if command.size <= 0.0 || command.size > 10000.0 {
            return Err(EnclaveError::InvalidCommand(
                "Invalid position size".to_string()
            ));
        }
        
        // For limit orders, price must be present
        if matches!(command.order_type, OrderType::Limit | OrderType::StopLimit) 
            && command.price.is_none() {
            return Err(EnclaveError::InvalidCommand(
                "Limit orders require a price".to_string()
            ));
        }
        
        Ok(())
    }
    
    /// Build 01.xyz transaction payload
    fn build_transaction(&self, command: &TradeCommand) -> Result<String, EnclaveError> {
        // 01.xyz uses Drift protocol on Solana
        // Transaction structure: instruction data for placing order
        
        let tx = serde_json::json!({
            "market": command.market,
            "side": match command.side {
                TradeSide::Buy => "buy",
                TradeSide::Sell => "sell",
            },
            "size": command.size,
            "price": command.price,
            "orderType": match command.order_type {
                OrderType::Market => "market",
                OrderType::Limit => "limit",
                OrderType::StopMarket => "stopMarket",
                OrderType::StopLimit => "stopLimit",
            },
            "version": "v2",
        });
        
        Ok(tx.to_string())
    }
    
    /// Hash transaction for signing
    fn hash_transaction(tx_data: &str) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(tx_data.as_bytes());
        let result = hasher.finalize();
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&result);
        hash
    }
    
    /// Generate attestation report (proof of correct enclave)
    pub fn generate_attestation(&self) -> AttestationReport {
        AttestationReport {
            enclave_hash: self.enclave_measurement.clone(),
            public_key: self.get_encryption_pubkey(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            quote: self.generate_quote(),
        }
    }
    
    /// Generate simulated attestation quote
    fn generate_quote(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(&self.enclave_measurement);
        hasher.update(&self.decryption_key);
        hex::encode(hasher.finalize())
    }
}

impl Default for TeeEnclave {
    fn default() -> Self {
        Self::new()
    }
}

// FFI interface for C/Rust interop (for SGX SDK integration)
#[no_mangle]
pub extern "C" fn enclave_init() -> *mut TeeEnclave {
    Box::into_raw(Box::new(TeeEnclave::new()))
}

#[no_mangle]
pub extern "C" fn enclave_destroy(ptr: *mut TeeEnclave) {
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_key_generation() {
        let key = SecureKey::generate();
        assert_eq!(key.public_key.len(), 32);
    }
    
    #[test]
    fn test_signing() {
        let key = SecureKey::generate();
        let message = b"test message";
        let sig = key.sign(message).unwrap();
        assert_eq!(sig.len(), 64);
    }
    
    #[test]
    fn test_enclave_provisioning() {
        let mut enclave = TeeEnclave::new();
        let secret = [1u8; 32];
        let pubkey = enclave.provision_key("trading-key", secret).unwrap();
        assert!(!pubkey.is_empty());
        
        let retrieved = enclave.get_public_key("trading-key").unwrap();
        assert_eq!(pubkey, retrieved);
    }
}
