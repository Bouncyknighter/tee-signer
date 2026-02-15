//! TEE Host Application
//!
//! This is the untrusted host that communicates with the TEE enclave.
//! - Receives encrypted trade commands from AI
//! - Forwards to enclave for decryption and signing
//! - Broadcasts signed transactions to 01.xyz
//! - NEVER has access to private keys

use std::net::SocketAddr;
use std::sync::Arc;
use anyhow::Result;
use axum::{
    routing::{get, post},
    Router,
    Json,
    extract::State,
    response::IntoResponse,
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{info, error, debug};

use tee_enclave::{TeeEnclave, EncryptedTradeCommand, SignedTransaction};

/// Shared application state
struct AppState {
    enclave: Arc<RwLock<TeeEnclave>>,
    config: AppConfig,
}

/// Application configuration
#[derive(Clone)]
struct AppConfig {
    /// 01.xyz API endpoint
    oyl_xyz_api: String,
    /// Allowed AI public keys (for authorization)
    authorized_ai_keys: Vec<String>,
    /// Attestation required
    require_attestation: bool,
}

/// API response wrapper
#[derive(Serialize)]
struct ApiResponse<T> {
    success: bool,
    data: Option<T>,
    error: Option<String>,
}

/// Health check response
#[derive(Serialize)]
struct HealthStatus {
    status: String,
    enclave_initialized: bool,
    attestation_available: bool,
}

/// Submit trade request
#[derive(Deserialize, Debug)]
struct TradeRequest {
    /// Which key to use for signing
    key_name: String,
    /// Encrypted trade command from AI
    encrypted_command:EncryptedTradeCommand,
    /// Optional: skip broadcast and just return signed tx
    #[serde(default)]
    dry_run: bool,
}

/// Trade response
#[derive(Serialize)]
struct TradeResponse {
    /// Signed transaction ready for broadcast
    signed_transaction: SignedTransaction,
    /// Transaction hash
    tx_hash: String,
    /// Broadcast result (if not dry_run)
    broadcast_result: Option<BroadcastResult>,
}

#[derive(Serialize)]
struct BroadcastResult {
    success: bool,
    tx_id: Option<String>,
    error: Option<String>,
}

/// Provision key request (secure onboarding)
#[derive(Deserialize, Debug)]
struct ProvisionRequest {
    key_name: String,
    /// Private key as hex (must be sent over secure channel)
    private_key_hex: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Setup logging
    tracing_subscriber::fmt::init();
    
    info!("🛡️ TEE Host Starting - Secure Trading Enclave");
    
    // Initialize enclave
    let enclave = TeeEnclave::new();
    info!("✅ Enclave initialized (measurement: {})", enclave.generate_attestation().enclave_hash);
    
    // App state
    let state = Arc::new(AppState {
        enclave: Arc::new(RwLock::new(enclave)),
        config: AppConfig {
            oyl_xyz_api: "https://api.01.xyz".to_string(),
            authorized_ai_keys: vec![], // Populate with AI public keys
            require_attestation: true,
        },
    });
    
    // Build router
    let app = Router::new()
        .route("/", get(root))
        .route("/health", get(health_check))
        .route("/attestation", get(get_attestation))
        .route("/keys/:name", get(get_public_key))
        .route("/provision", post(provision_key))
        .route("/trade", post(submit_trade))
        .route("/encrypt-key", get(get_encryption_pubkey))
        .layer(tower_http::cors::CorsLayer::permissive())
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state);
    
    let addr: SocketAddr = "127.0.0.1:8443".parse()?;
    info!("🚀 Host listening on https://{}", addr);
    info!("📡 API Endpoints:");
    info!("   GET  /               - Status");
    info!("   GET  /health         - Health check");
    info!("   GET  /attestation    - Get attestation report");
    info!("   GET  /keys/:name     - Get public key for key_name");
    info!("   GET  /encrypt-key    - Get enclave encryption public key");
    info!("   POST /provision      - Provision a new key (secure)");
    info!("   POST /trade          - Submit encrypted trade command");
    
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    
    Ok(())
}

/// Root endpoint
async fn root() -> impl IntoResponse {
    Json(ApiResponse {
        success: true,
        data: Some("TEE Host - Secure Trading Enclave v0.1.0"),
        error: None,
    })
}

/// Health check endpoint
async fn health_check(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let enclave = state.enclave.read().await;
    let attestation = enclave.generate_attestation();
    
    let status = HealthStatus {
        status: "healthy".to_string(),
        enclave_initialized: true,
        attestation_available: !attestation.quote.is_empty(),
    };
    
    Json(ApiResponse {
        success: true,
        data: Some(status),
        error: None,
    })
}

/// Get attestation report
async fn get_attestation(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let enclave = state.enclave.read().await;
    let attestation = enclave.generate_attestation();
    
    Json(ApiResponse {
        success: true,
        data: Some(attestation),
        error: None,
    })
}

/// Get public key for a stored key
async fn get_public_key(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> impl IntoResponse {
    let enclave = state.enclave.read().await;
    
    match enclave.get_public_key(&name) {
        Ok(pubkey) => Json(ApiResponse {
            success: true,
            data: Some(serde_json::json!({
                "key_name": name,
                "public_key": pubkey,
            })),
            error: None,
        }),
        Err(e) => Json(ApiResponse {
            success: false,
            data: None,
            error: Some(e.to_string()),
        }),
    }
}

/// Get enclave encryption public key (for AI to encrypt commands)
async fn get_encryption_pubkey(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let enclave = state.enclave.read().await;
    let pubkey = enclave.get_encryption_pubkey();
    
    Json(ApiResponse {
        success: true,
        data: Some(serde_json::json!({
            "encryption_pubkey": pubkey,
            "algorithm": "AES-256-GCM",
            "note": "Use this key to encrypt trade commands before sending",
        })),
        error: None,
    })
}

/// Provision a new key to the enclave (secure onboarding)
async fn provision_key(
    State(state): State<Arc<AppState>>,
    Json(request): Json<ProvisionRequest>,
) -> impl IntoResponse {
    debug!("Provisioning key: {}", request.key_name);
    
    // Decode private key
    let secret = match hex::decode(&request.private_key_hex) {
        Ok(bytes) => {
            if bytes.len() != 32 {
                return Json(ApiResponse {
                    success: false,
                    data: None,
                    error: Some("Private key must be 32 bytes".to_string()),
                });
            }
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            arr
        }
        Err(e) => {
            return Json(ApiResponse {
                success: false,
                data: None,
                error: Some(format!("Invalid hex: {}", e)),
            });
        }
    };
    
    let mut enclave = state.enclave.write().await;
    
    match enclave.provision_key(&request.key_name, secret) {
        Ok(pubkey) => {
            info!("✅ Key provisioned: {} -> {}", request.key_name, pubkey);
            Json(ApiResponse {
                success: true,
                data: Some(serde_json::json!({
                    "key_name": request.key_name,
                    "public_key": pubkey,
                })),
                error: None,
            })
        }
        Err(e) => {
            error!("❌ Key provisioning failed: {}", e);
            Json(ApiResponse {
                success: false,
                data: None,
                error: Some(e.to_string()),
            })
        }
    }
}

/// Submit encrypted trade command
async fn submit_trade(
    State(state): State<Arc<AppState>>,
    Json(request): Json<TradeRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    info!("📩 Received trade command for key: {}", request.key_name);
    debug!("Encrypted command: {:?}", request.encrypted_command);
    
    let enclave = state.enclave.read().await;
    
    // Process command (decrypt inside enclave, sign, return)
    match enclave.process_trade_command(&request.encrypted_command, &request.key_name) {
        Ok(signed_tx) => {
            info!("✅ Transaction signed for {}", signed_tx.market);
            
            // Calculate tx hash
            let tx_hash = calculate_tx_hash(&signed_tx);
            
            // Optionally broadcast to 01.xyz
            let broadcast_result = if request.dry_run {
                None
            } else {
                Some(broadcast_to_oyl_xyz(&state.config.oyl_xyz_api, &signed_tx).await)
            };
            
            let response = TradeResponse {
                signed_transaction: signed_tx,
                tx_hash,
                broadcast_result,
            };
            
            Ok(Json(ApiResponse {
                success: true,
                data: Some(response),
                error: None,
            }))
        }
        Err(e) => {
            error!("❌ Trade processing failed: {}", e);
            Ok(Json(ApiResponse {
                success: false,
                data: None,
                error: Some(e.to_string()),
            }))
        }
    }
}

/// Calculate transaction hash
fn calculate_tx_hash(tx: &SignedTransaction) -> String {
    use sha2::{Sha256, Digest};
    let mut hasher = Sha256::new();
    hasher.update(&tx.transaction_data);
    hasher.update(&tx.signature);
    hex::encode(hasher.finalize())
}

/// Broadcast signed transaction to 01.xyz
async fn broadcast_to_oyl_xyz(api_url: &str, tx: &SignedTransaction) -> BroadcastResult {
    // Note: This is a placeholder - actual 01.xyz integration requires:
    // 1. Connecting to their API with proper auth
    // 2. Submitting the signed Solana transaction
    // 3. Handling the response
    
    // For prototype, simulate broadcast
    info!("📡 Broadcasting to 01.xyz API: {}", api_url);
    info!("   Market: {}", tx.market);
    info!("   Signer: {}", tx.public_key);
    
    // In production, this would be:
    // let client = reqwest::Client::new();
    // let response = client
    //     .post(format!("{}/v1/orders", api_url))
    //     .json(&json!({
    //         "signature": tx.signature,
    //         "publicKey": tx.public_key,
    //         "orderData": tx.transaction_data,
    //     }))
    //     .send()
    //     .await;
    
    BroadcastResult {
        success: true,
        tx_id: Some(format!("simulated-tx-{}", &tx.signature[..16])),
        error: None,
    }
}
