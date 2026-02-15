# Setup Guide - TEE Signer for 01.xyz

## System Requirements

### Current Setup: Software TEE Simulation
- Linux 6.8.0 or newer
- 4GB RAM minimum
- Rust 1.70+
- OpenSSL for key generation

### For Production Hardware TEE

#### Intel SGX Requirements
- Intel CPU with SGX support (6th gen+ vPro recommended)
- SGX enabled in BIOS
- Intel SGX driver installed
- Intel SGX SDK

```bash
# Check SGX support
cat /proc/cpuinfo | grep sgx
# Look for: sgx, sgx_lc, sgx1, sgx2

# Install SGX SDK
wget https://download.01.org/intel-sgx/latest/linux-latest/distro/ubuntu22.04-server/sgx_linux_x64_sdk_2.22.100.3.bin
chmod +x sgx_linux_x64_sdk_2.22.100.3.bin
sudo ./sgx_linux_x64_sdk_2.22.100.3.bin
source /opt/intel/sgxsdk/environment
```

#### AMD SEV Requirements
- AMD EPYC processor (Naples/Rome/Milan)
- SEV enabled in BIOS
- Linux kernel 5.19+ with SEV-SNP support

```bash
# Check SEV support
cat /proc/cpuinfo | grep sev
# Look for: sev, sev_es, sev_snp

# Check kernel support
ls /dev/sev*  # Should show /dev/sev, /dev/sev-guest
```

#### AWS Nitro Enclaves
- AWS Nitro-based instance (m5, m6i, c6i, etc.)
- Nitro Enclaves enabled
- Nitro CLI installed

```bash
# Enable Nitro Enclaves on EC2 instance
sudo amazon-linux-extras install aws-nitro-enclaves-cli -y
sudo systemctl enable --now nitro-enclaves-allocator.service
```

## Installation

### 1. Clone and Build

```bash
git clone <repo>
cd tee-signer

# Install Rust if not present
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env

# Build all components
cargo build --release
```

### 2. Verify Installation

```bash
# Check binaries exist
ls -la target/release/
# Should see: tee-host, ai-encryptor

# Test host
cargo run --bin tee-host -- --help

# Test encryptor
cargo run --bin ai-encryptor -- --help
```

### 3. Generate Keys

```bash
# Generate a Solana keypair (for testing - DO NOT USE REAL FUNDS)
solana-keygen new --no-outfile --force 2>&1 | grep "pubkey"

# Or use the AI encryptor to generate signing keys
./target/release/ai-encryptor generate-key
# Saves to: ai-keypair.json
```

## Configuration

### Host Configuration

Create `config.json`:
```json
{
  "oyl_xyz_api": "https://api.01.xyz",
  "require_attestation": true,
  "authorized_ai_keys": [
    "<your-ai-public-key-hex>"
  ],
  "log_level": "info",
  "bind_address": "127.0.0.1:8443"
}
```

Run with config:
```bash
export TEE_CONFIG=/path/to/config.json
./target/release/tee-host
```

### Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `TEE_HOST_BIND` | `127.0.0.1:8443` | Host bind address |
| `TEE_LOG_LEVEL` | `info` | Logging level |
| `OYL_API_KEY` | - | 01.xyz API key |
| `OYL_API_SECRET` | - | 01.xyz API secret |

## Secure Key Provisioning

### Method 1: Local Provisioning (Development)

```bash
# Generate test key
export SECRET_KEY=$(openssl rand -hex 32)

# Provision via API (localhost only!)
curl -X POST http://localhost:8443/provision \
  -H "Content-Type: application/json" \
  -d '{
    "key_name": "trading-key",
    "private_key_hex": "'$SECRET_KEY'"
  }'
```

### Method 2: Secure Envelope (Production)

For production, use encrypted provisioning:

```bash
# Generate ephemeral keypair for provisioning
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out provision.key
openssl pkey -in provision.key -pubout -out provision.pub

# Encrypt private key with enclave's provision key
# ... (implementation depends on TEE type)
```

### Method 3: HSM Integration

Connect to hardware HSM for key generation:
- AWS KMS
- Azure Key Vault
- HashiCorp Vault
- YubiHSM

## Running the System

### Development Mode (Software TEE)

```bash
# Terminal 1: Start host
./target/release/tee-host

# Terminal 2: Run demo
cd tee-signer
./test-demo.sh
```

### Production Mode

```bash
# Enable SGX/SEV build
cargo build --release --features sgx

# Run with proper isolation
docker run --device=/dev/sgx_enclave \
  --device=/dev/sgx_provision \
  -v /var/run/aesmd:/var/run/aesmd \
  tee-host:latest
```

## Connecting to 01.xyz

### 1. Get API Credentials
1. Sign up at https://01.xyz
2. Generate API keys in dashboard
3. Enable trading permissions

### 2. Configure API

```bash
export OYL_API_KEY="your-api-key"
export OYL_API_SECRET="your-api-secret"
```

### 3. Test Connection

```bash
# Dry run to test (no real trades)
./target/release/ai-encryptor trade \
  --host http://localhost:8443 \
  --key-name trading-key \
  --market SOL-PERP \
  --side buy \
  --size 0.1 \
  --dry-run
```

### 4. Live Trading

```bash
# Remove --dry-run for real trades
./target/release/ai-encryptor trade \
  --host http://localhost:8443 \
  --key-name trading-key \
  --market SOL-PERP \
  --side buy \
  --size 0.1 \
  --price 105.50 \
  --order-type limit
```

## Troubleshooting

### Build Issues

```bash
# Missing OpenSSL
sudo apt-get install libssl-dev pkg-config

# Missing build tools
sudo apt-get install build-essential cmake

# Clean and rebuild
cargo clean
cargo build --release
```

### Runtime Issues

**Host won't start:**
```bash
# Check port 8443 is free
sudo lsof -i :8443

# Check permissions
ls -la target/release/tee-host
chmod +x target/release/tee-host
```

**Encryption fails:**
```bash
# Verify enclave key format
./target/release/ai-encryptor get-key

# Check for hex encoding
# Should be 64 hex characters = 32 bytes
```

**Attestation failures:**
```bash
# Check system time (attestation requires accurate time)
ntpq -p

# For software TEE, attestation is simulated
# Real TEE requires proper driver/SDK
```

### Performance Tuning

```bash
# Release build optimizations
cargo build --release

# Profile-guided optimization (advanced)
cargo build --profile release-lto
```

## Security Checklist

Before production deployment:

- [ ] Hardware TEE enabled (SGX/SEV/Nitro)
- [ ] Keys provisioned securely
- [ ] AI public keys whitelisted
- [ ] Rate limiting configured
- [ ] Audit logging enabled
- [ ] API credentials rotated
- [ ] Firewall rules in place
- [ ] TLS/SSL configured
- [ ] Monitoring enabled
- [ ] Backup procedures documented

## Testing

### Unit Tests

```bash
cargo test
```

### Integration Tests

```bash
# Run full test suite
cargo test --features integration-tests

# Or use test script
./test-demo.sh
```

### Security Tests

```bash
# Test encryption/decryption
cargo test -- test_encryption

# Test signing
cargo test -- test_signing

# Test attestation
cargo test -- test_attestation
```

## Next Steps

1. **Read the README.md** for usage examples
2. **Review the code** in `tee-enclave/src/lib.rs`
3. **Run the demo** with `./test-demo.sh`
4. **Integrate with 01.xyz** using your API credentials
5. **Deploy on hardware TEE** for production security

---

For support, open an issue or refer to the main README.
