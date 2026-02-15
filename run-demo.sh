#!/bin/bash
# Full demo of TEE Signer
set -e

cd /home/mubuntu/clawd/tee-signer
HOST="http://127.0.0.1:8443"

# Start host in background
./target/release/tee-host &
HOST_PID=$!

# Wait for startup
sleep 2

echo ""
echo "╔══════════════════════════════════════════════════════════════╗"
echo "║         🛡️  TEE SIGNER DEMO FOR 01.XYZ TRADING             ║"
echo "╚══════════════════════════════════════════════════════════════╝"
echo ""

# 1. Health check
echo "[1/6] Health Check..."
curl -s $HOST/health | jq -c . 2>/dev/null || curl -s $HOST/health
echo ""

# 2. Get attestation
echo ""
echo "[2/6] Attestation Report..."
curl -s $HOST/attestation | jq -c . 2>/dev/null || curl -s $HOST/attestation
echo ""

# 3. Get encryption key
echo ""
echo "[3/6] Enclave Encryption Key..."
ENCLAVE_KEY=$(curl -s $HOST/encrypt-key | jq -r '.data.encryption_pubkey')
echo "Key: ${ENCLAVE_KEY:0:32}...${ENCLAVE_KEY: -16}"
echo ""

# 4. Provision a test key
echo "[4/6] Provisioning Key..."
TEST_KEY=$(openssl rand -hex 32)
echo "Test key generated: ${TEST_KEY:0:16}...${TEST_KEY: -16}"
curl -s -X POST -H "Content-Type: application/json" \
  -d "{\"key_name\": \"demo-key\", \"private_key_hex\": \"$TEST_KEY\"}" \
  $HOST/provision | jq -c . 2>/dev/null || echo "Provisioning response received"
echo ""

# 5. Execute encrypted trade
echo "[5/6] Executing Encrypted Trade..."
./target/release/ai-encryptor --host $HOST trade \
  --key-name demo-key \
  --market "SOL-PERP" \
  --side buy \
  --size 0.5 \
  --price 100.0 \
  --order-type limit \
  --dry-run 2>&1 || true

echo ""
echo "[6/6] Demo Complete!"
echo ""
echo "Stopping host..."
kill $HOST_PID 2>/dev/null || true
echo "Done!"
