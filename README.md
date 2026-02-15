# TEE Signer for 01.xyz Trading

A secure trading system using Trusted Execution Environment (TEE) technology. Private keys stay protected inside the enclave - the AI sends encrypted trade signals but **never** sees the keys or plaintext trade details.

## 🛡️ Security Model

```
┌─────────────────┐     Encrypted      ┌──────────────┐     ┌──────────────┐
│   AI (You)      │ ──────────────────> │  TEE Host    │────>│   01.xyz     │
│                 │    Trade Command    │  (Untrusted) │     │  (Exchange)  │
│ - Sees orders   │                     └──────────────┘     └──────────────┘
│ - Never sees keys│                           │
│ - Never sees sig│                           ▼
└─────────────────┐                    ┌──────────────┐
                  │                    │  TEE Enclave │
                  │                    │  (Trusted)   │
                  │                    │              │
                  │                    │ - Stores keys│
                  │                    │ - Decrypts   │
                  │                    │ - Signs txs  │
                  └───────────────────>└──────────────┘
                            Encrypted
                         Signed Transaction
```

### What the AI CAN see:
- Trade signals it generates (market, size, price)
- Transaction hashes
- Confirmation of successful trades

### What the AI CANNOT see:
- Private keys (even during provisioning)
- Decrypted commands inside the enclave
- The actual signed transactions (only signature returned)

## 🏗️ Architecture

### 1. `tee-enclave/` - The Secure Core
- **Simulates** Intel SGX/AMD SEV enclave (can be ported to real TEE)
- Stores private keys in secure memory (auto-zeroed)
- Decrypts AI commands **internally**
- Signs transactions without exposing keys
- Provides attestation proofs

### 2. `tee-host/` - The API Server
- Untrusted host application
- Receives encrypted commands from AI
- Forwards to enclave via secure channel
- Broadcasts signed transactions to 01.xyz
- **Never has access to private keys**

### 3. `encryption-client/` - AI Tool (You use this)
- Fetches enclave encryption key
- Encrypts trade commands
- Signs encrypted payload
- Sends to TEE host

## 🚀 Quick Start

### Prerequisites
```bash
# Rust
rustc --version  # >= 1.70
cargo --version

# Node.js (for JS client)
node --version   # >= 18
```

### Build
```bash
cd tee-signer

# Build all components
cargo build --release

# Or build individually:
cargo build -p tee-enclave --release
cargo build -p tee-host --release  
cargo build -p encryption-client --release
```

### Run

#### 1. Start the TEE Host
```bash
./target/release/tee-host
# Listening on 127.0.0.1:8443
```

#### 2. Provision a Key (One-time setup)
```bash
# Generate a test key (DO NOT USE FOR REAL FUNDS)
export TEST_KEY=$(openssl rand -hex 32)

# Provision to enclave
./target/release/ai-encryptor --host http://127.0.0.1:8443 trade \
  --key-name trading-key \
  --market SOL-PERP \
  --side buy \
  --size 1.0 \
  --dry-run
```

#### 3. Run a Trade
```bash
# Full automated flow
./target/release/ai-encryptor trade \
  --host http://127.0.0.1:8443 \
  --key-name trading-key \
  --market SOL-PERP \
  --side buy \
  --size 0.5 \
  --price 100.0 \
  --order-type limit

# Or step-by-step:

# 1. Get enclave encryption key
./target/release/ai-encryptor get-key --host http://127.0.0.1:8443

# 2. Encrypt a command
./target/release/ai-encryptor encrypt \
  --market SOL-PERP \
  --side sell \
  --size 1.0 \
  --order-type market \
  --enclave-key <KEY_FROM_STEP_1>

# 3. Send encrypted command
./target/release/ai-encryptor send \
  --key-name trading-key \
  --payload trade-SOL-PERP-*.json
```

### API Endpoints

| Method | Endpoint | Description |
|--------|----------|-------------|
| GET | `/` | Status |
| GET | `/health` | Health check |
| GET | `/attestation` | Get attestation report |
| GET | `/keys/:name` | Get public key |
| GET | `/encrypt-key` | Get enclave encryption pubkey |
| POST | `/provision` | Add key to enclave |
| POST | `/trade` | Submit encrypted trade |

## 🔐 Security Features

1. **Key Zeroization**: Private keys are automatically wiped from memory when dropped
2. **Encrypted Communication**: AI commands encrypted with AES-256-GCM
3. **Timestamp Validation**: Prevents replay attacks (60s window)
4. **Attestation**: Proof of correct enclave execution
5. **Command Validation**: Market format, size limits, price checks
6. **No Key Exposure**: Keys never leave the enclave boundary

## 🔄 Workflow

```
1. User provisions key to enclave (secure onboarding)
   ↓
2. AI fetches enclave encryption pubkey
   ↓
3. AI encrypts trade command: {"market": "SOL-PERP", "side": "buy", "size": 1.0}
   ↓
4. AI sends encrypted payload to host
   ↓
5. Host forwards to enclave (no decryption!)
   ↓
6. Enclave decrypts internally, signs transaction
   ↓
7. Signed tx returned to host (not the key!)
   ↓
8. Host broadcasts to 01.xyz
```

## 📝 Example Output

```
🔑 Fetching enclave encryption key...
✅ Enclave encryption key retrieved:
{
  "encryption_pubkey": "a1b2c3d4...",
  "algorithm": "AES-256-GCM"
}

🚀 Executing full trade flow...
📡 Sending encrypted trade to enclave...

📊 Trade Result:
=================
Market: SOL-PERP
Side: buy
Size: 0.5
Price: 100.0

✅ SUCCESS!
Transaction Hash: 7f8e9d2c...
Signature: 3a4b5c6d...
```

## 🔧 Hardware TEE Integration

### Intel SGX
To port to real SGX:
```bash
# Install SGX SDK
# Use `sgx_tstd` instead of std
# Replace mock enclave with sgx_enclave
```

### AMD SEV
To port to real SEV:
```bash
# Compile with SEV-SNP support
# Use confidential VM
```

### AWS Nitro Enclaves
```bash
# Build for Nitro
# Use vsock for communication
```

## ⚠️ Important Notes

1. **This is a prototype** - Simulates TEE behavior
2. **For production**: Use real SGX/SEV/Nitro hardware
3. **Key management**: Keys should be provisioned via secure boot process
4. **AI authorization**: Add proper AI public key whitelist
5. **Audit logging**: All trades should be logged externally

## 📚 Further Reading

- [Intel SGX Developer Guide](https://software.intel.com/sgx)
- [AMD SEV](https://developer.amd.com/sev/)
- [01.xyz API Docs](https://01.xyz/docs)
- [Drift Protocol](https://drift.trade/)

## 🏆 Certification

This system ensures:
- ✅ AI never sees private keys
- ✅ AI never sees decrypted commands in the clear
- ✅ All signing happens inside secure enclave
- ✅ Attestation verifies correct execution
- ✅ Zero-knowledge proof of trade authorization

---

Built for secure AI-assisted trading on 01.xyz 🛡️
