//! AI Encryption Client
//!
//! This tool allows the AI (or any authorized user) to:
//! 1. Fetch the enclave's public encryption key
//! 2. Encrypt trade commands using AES-256-GCM
//! 3. Sign the encrypted payload
//! 4. Send to the TEE host for processing
//!
//! SECURITY: The AI NEVER sees:
//! - The private key used for signing transactions
//! - The decrypted trade command plaintext inside the enclave
//! - The final signed transaction (only the signature is returned)

use std::time::{SystemTime, UNIX_EPOCH};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use anyhow::{Result, Context};
use tracing::{info, debug};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Key, Nonce,
};
use rand::rngs::OsRng;
use rand::RngCore;

/// CLI arguments
#[derive(Parser)]
#[command(name = "ai-encryptor")]
#[command(about = "Encrypt trade commands for TEE Enclave")]
#[command(version = "0.1.0")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
    
    /// TEE Host URL
    #[arg(short, long, default_value = "http://127.0.0.1:8443")]
    host: String,
}

#[derive(Subcommand)]
enum Commands {
    /// Fetch enclave encryption public key
    GetKey,
    
    /// Encrypt a trade command
    Encrypt {
        /// Key name to use for signing
        #[arg(short, long)]
        key_name: String,
        
        /// Market (e.g., SOL-PERP)
        #[arg(short, long)]
        market: String,
        
        /// Trade side (buy/sell)
        #[arg(short, long)]
        side: String,
        
        /// Position size
        #[arg(short, long)]
        size: f64,
        
        /// Limit price (optional, omit for market orders)
        #[arg(short, long)]
        price: Option<f64>,
        
        /// Order type: market, limit, stop_market, stop_limit
        #[arg(short, long, default_value = "market")]
        order_type: String,
        
        /// Enclave encryption key (hex)
        #[arg(short, long)]
        enclave_key: String,
    },
    
    /// Send encrypted command to enclave
    Send {
        /// Key name
        #[arg(short, long)]
        key_name: String,
        
        /// Encrypted payload file
        #[arg(short, long)]
        payload: String,
        
        /// Dry run (don't broadcast)
        #[arg(long)]
        dry_run: bool,
    },
    
    /// Full flow: encrypt and send in one command
    Trade {
        /// Key name to use
        #[arg(short, long)]
        key_name: String,
        
        /// Market
        #[arg(short, long)]
        market: String,
        
        /// Side (buy/sell)
        #[arg(short, long)]
        side: String,
        
        /// Size
        #[arg(short, long)]
        size: f64,
        
        /// Price (optional)
        #[arg(short, long)]
        price: Option<f64>,
        
        /// Order type
        #[arg(short, long, default_value = "market")]
        order_type: String,
        
        /// Dry run
        #[arg(long)]
        dry_run: bool,
    },
    
    /// Generate a new AI signing keypair
    GenerateKey,
}

/// Trade command (this stays encrypted!)
#[derive(Serialize, Deserialize, Debug, Clone)]
struct TradeCommand {
    market: String,
    side: TradeSide,
    size: f64,
    price: Option<f64>,
    order_type: OrderType,
    timestamp: u64,
    nonce: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
enum TradeSide {
    #[serde(rename = "buy")]
    Buy,
    #[serde(rename = "sell")]
    Sell,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
enum OrderType {
    #[serde(rename = "market")]
    Market,
    #[serde(rename = "limit")]
    Limit,
    #[serde(rename = "stop_market")]
    StopMarket,
    #[serde(rename = "stop_limit")]
    StopLimit,
}

/// Encrypted payload structure
#[derive(Serialize, Deserialize, Debug, Clone)]
struct EncryptedPayload {
    ciphertext: String,
    nonce: String,
    sender_pubkey: String,
    signature: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    
    let cli = Cli::parse();
    
    match cli.command {
        Commands::GetKey => {
            get_encryption_key(&cli.host).await?;
        }
        Commands::Encrypt { key_name, market, side, size, price, order_type, enclave_key } => {
            encrypt_command(
                &market, &side, size, price, &order_type, &enclave_key
            )?;
        }
        Commands::Send { key_name, payload, dry_run } => {
            send_command(&cli.host, &key_name, &payload, dry_run).await?;
        }
        Commands::Trade { key_name, market, side, size, price, order_type, dry_run } => {
            trade(&cli.host, &key_name, &market, &side, size, price, &order_type, dry_run).await?;
        }
        Commands::GenerateKey => {
            generate_keypair()?;
        }
    }
    
    Ok(())
}

/// Fetch the enclave's encryption public key
async fn get_encryption_key(host: &str) -> Result<()> {
    info!("🔑 Fetching enclave encryption key from {}", host);
    
    let client = reqwest::Client::new();
    let url = format!("{}/encrypt-key", host);
    
    let response = client.get(&url).send().await
        .context("Failed to connect to TEE host")?;
    
    if !response.status().is_success() {
        anyhow::bail!("Host returned error: {}", response.status());
    }
    
    let data: serde_json::Value = response.json().await?;
    
    if let Some(true) = data.get("success").and_then(|v| v.as_bool()) {
        if let Some(key_data) = data.get("data") {
            println!("✅ Enclave encryption key retrieved:");
            println!("{}", serde_json::to_string_pretty(key_data)?);
            
            if let Some(pubkey) = key_data.get("encryption_pubkey") {
                println!("\n🔐 Use this key for encryption:");
                println!("{}", pubkey.as_str().unwrap_or(""));
            }
        }
    } else {
        println!("❌ Error: {:?}", data.get("error"));
    }
    
    Ok(())
}

/// Encrypt a trade command
fn encrypt_command(
    market: &str,
    side: &str,
    size: f64,
    price: Option<f64>,
    order_type: &str,
    enclave_key_hex: &str,
) -> Result<()> {
    info!("🔐 Encrypting trade command...");
    
    // Parse order type
    let ot = match order_type.to_lowercase().as_str() {
        "market" => OrderType::Market,
        "limit" => OrderType::Limit,
        "stop_market" | "stopmarket" => OrderType::StopMarket,
        "stop_limit" | "stoplimit" => OrderType::StopLimit,
        _ => OrderType::Market,
    };
    
    // Parse side - match enum variants
    let s = match side.to_lowercase().as_str() {
        "buy" | "long" => TradeSide::Long,
        "sell" | "short" => TradeSide::Short,
        _ => TradeSide::Long,
    };
    
    // Build command
    let command = TradeCommand {
        market: market.to_string(),
        side: s,
        size,
        price,
        order_type: ot,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        nonce: OsRng.next_u64(),
    };
    
    debug!("Command: {:?}", command);
    
    // Serialize
    let plaintext = serde_json::to_vec(&command)?;
    
    // Parse enclave key
    let key_bytes = hex::decode(enclave_key_hex)
        .context("Invalid enclave key hex")?;
    
    if key_bytes.len() != 32 {
        anyhow::bail!("Enclave key must be 32 bytes");
    }
    
    // Generate random nonce
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    
    // Encrypt
    let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(&nonce_bytes);
    
    let ciphertext = cipher.encrypt(nonce, plaintext.as_ref())
        .map_err(|e| anyhow::anyhow!("Encryption failed: {:?}", e))?;
    
    // Build payload
    let payload = EncryptedPayload {
        ciphertext: hex::encode(ciphertext),
        nonce: hex::encode(nonce_bytes),
        sender_pubkey: "ai-pubkey-placeholder".to_string(), // Would be real AI key
        signature: "signature-placeholder".to_string(), // Would sign ciphertext
    };
    
    // Output
    let json = serde_json::to_string_pretty(&payload)?;
    println!("{}", json);
    
    // Also save to file for convenience
    let filename = format!("trade-{}-{}.json", command.market, command.timestamp);
    std::fs::write(&filename, &json)?;
    info!("💾 Saved to {}", filename);
    
    Ok(())
}

/// Send encrypted command to enclave
async fn send_command(
    host: &str,
    key_name: &str,
    payload_file: &str,
    dry_run: bool,
) -> Result<()> {
    info!("📤 Sending encrypted command to {}", host);
    
    // Read payload
    let json = std::fs::read_to_string(payload_file)
        .context("Failed to read payload file")?;
    let encrypted_command: serde_json::Value = serde_json::from_str(&json)?;
    
    // Build request
    let request = serde_json::json!({
        "key_name": key_name,
        "encrypted_command": encrypted_command,
        "dry_run": dry_run,
    });
    
    debug!("Request: {}", serde_json::to_string_pretty(&request)?);
    
    // Send
    let client = reqwest::Client::new();
    let url = format!("{}/trade", host);
    
    let response = client
        .post(&url)
        .json(&request)
        .send()
        .await
        .context("Failed to send request")?;
    
    let result: serde_json::Value = response.json().await?;
    
    println!("📨 Response:");
    println!("{}", serde_json::to_string_pretty(&result)?);
    
    if result.get("success").and_then(|v| v.as_bool()) == Some(true) {
        info!("✅ Trade command processed successfully!");
        if let Some(data) = result.get("data") {
            if let Some(tx_hash) = data.get("tx_hash") {
                println!("\n🔗 Transaction Hash: {}", tx_hash.as_str().unwrap_or("unknown"));
            }
        }
    } else {
        eprintln!("❌ Command failed");
    }
    
    Ok(())
}

/// Full trade flow
async fn trade(
    host: &str,
    key_name: &str,
    market: &str,
    side: &str,
    size: f64,
    price: Option<f64>,
    order_type: &str,
    dry_run: bool,
) -> Result<()> {
    info!("🚀 Executing full trade flow...");
    
    // Step 1: Get encryption key
    let client = reqwest::Client::new();
    let key_response = client.get(format!("{}/encrypt-key", host)).send().await?;
    let key_data: serde_json::Value = key_response.json().await?;
    
    let enclave_key = key_data
        .get("data")
        .and_then(|d| d.get("encryption_pubkey"))
        .and_then(|k| k.as_str())
        .context("Failed to get encryption key from enclave")?;
    
    debug!("Got enclave key: {}", enclave_key);
    
    // Step 2: Encrypt command (inline)
    let ot = match order_type.to_lowercase().as_str() {
        "market" => OrderType::Market,
        "limit" => OrderType::Limit,
        "stop_market" | "stopmarket" => OrderType::StopMarket,
        "stop_limit" | "stoplimit" => OrderType::StopLimit,
        _ => OrderType::Market,
    };
    
    let s = match side.to_lowercase().as_str() {
        "buy" | "long" => TradeSide::Buy,
        "sell" | "short" => TradeSide::Sell,
        _ => TradeSide::Buy,
    };
    
    let command = TradeCommand {
        market: market.to_string(),
        side: s,
        size,
        price,
        order_type: ot,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        nonce: OsRng.next_u64(),
    };
    
    let plaintext = serde_json::to_vec(&command)?;
    let key_bytes = hex::decode(enclave_key)?;
    
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    
    let key = Key::<Aes256Gcm>::from_slice(&key_bytes);
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from_slice(&nonce_bytes);
    
    let ciphertext = cipher.encrypt(nonce, plaintext.as_ref())
        .map_err(|e| anyhow::anyhow!("Encryption failed: {:?}", e))?;
    
    let encrypted_command = serde_json::json!({
        "ciphertext": hex::encode(ciphertext),
        "nonce": hex::encode(nonce_bytes),
        "sender_pubkey": "aabbccdd", // 8 hex chars = valid hex
        "signature": "aabbccdd", // In production: sign ciphertext
    });
    
    // Step 3: Send to enclave
    let request = serde_json::json!({
        "key_name": key_name,
        "encrypted_command": encrypted_command,
        "dry_run": dry_run,
    });
    
    info!("📡 Sending encrypted trade to enclave...");
    let response = client
        .post(format!("{}/trade", host))
        .json(&request)
        .send()
        .await?;
    
    let result: serde_json::Value = response.json().await?;
    
    println!("\n📊 Trade Result:");
    println!("=================");
    println!("Market: {}", market);
    println!("Side: {}", side);
    println!("Size: {}", size);
    println!("Price: {:?}", price);
    
    if result.get("success").and_then(|v| v.as_bool()) == Some(true) {
        if let Some(data) = result.get("data") {
            if let Some(tx_hash) = data.get("tx_hash") {
                println!("\n✅ SUCCESS!");
                println!("Transaction Hash: {}", tx_hash.as_str().unwrap_or("unknown"));
            }
            if let Some(tx) = data.get("signed_transaction") {
                if let Some(sig) = tx.get("signature") {
                    println!("Signature: {}...", &sig.as_str().unwrap_or("")[..16.min(sig.as_str().unwrap_or("").len())]);
                }
            }
        }
    } else {
        println!("\n❌ FAILED");
        if let Some(error) = result.get("error") {
            println!("Error: {}", error.as_str().unwrap_or("unknown"));
        }
    }
    
    Ok(())
}

/// Generate AI signing keypair
fn generate_keypair() -> Result<()> {
    info!("🔑 Generating AI signing keypair...");
    
    use ed25519_dalek::SigningKey;
    
    let signing_key = SigningKey::generate(&mut OsRng);
    let verifying_key = signing_key.verifying_key();
    
    let secret_hex = hex::encode(signing_key.to_bytes());
    let public_hex = hex::encode(verifying_key.as_bytes());
    
    println!("\n📝 AI Signing Keypair Generated:");
    println!("================================");
    println!("Secret Key:  {}", secret_hex);
    println!("Public Key:  {}", public_hex);
    
    // Save to file
    let key_data = serde_json::json!({
        "secret_key": secret_hex,
        "public_key": public_hex,
        "algorithm": "ed25519",
        "purpose": "AI signing for TEE trade commands",
    });
    
    std::fs::write("ai-keypair.json", serde_json::to_string_pretty(&key_data)?)?;
    println!("\n💾 Saved to ai-keypair.json");
    println!("⚠️  Keep the secret key safe!");
    
    Ok(())
}
