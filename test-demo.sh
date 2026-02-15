#!/bin/bash
# TEE Signer Demo Script
# Tests the full flow: host -> provision -> trade

set -e

HOST="http://127.0.0.1:8443"
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

echo -e "${BLUE}╔════════════════════════════════════════════════════╗${NC}"
echo -e "${BLUE}║                                                    ║${NC}"
echo -e "${BLUE}║   🛡️  TEE SIGNER - 01.xyz Trading Demo            ║${NC}"
echo -e "${BLUE}║                                                    ║${NC}"
echo -e "${BLUE}╚════════════════════════════════════════════════════╝${NC}"
echo ""

# Check if binaries exist
if [ ! -f "./target/release/tee-host" ]; then
    echo -e "${YELLOW}Building release binaries...${NC}"
    . "$HOME/.cargo/env"
    cargo build --release
fi

# Generate test key
export TEST_KEY=$(openssl rand -hex 32)
echo -e "${BLUE}Generated test key:${NC} ${TEST_KEY:0:16}...${TEST_KEY:48:16}"
echo ""

# Step 1: Start host in background
echo -e "${YELLOW}[1/6] Starting TEE Host on port 8443...${NC}"
./target/release/tee-host &
HOST_PID=$!
sleep 2

# Cleanup on exit
cleanup() {
    echo -e "\n${YELLOW}Stopping host (PID: $HOST_PID)...${NC}"
    kill $HOST_PID 2>/dev/null || true
    echo "Done!"
}
trap cleanup EXIT

# Step 2: Health check
echo -e "${YELLOW}[2/6] Health check...${NC}"
curl -s $HOST/health | jq . || echo "(No jq installed, raw response below)" && curl -s $HOST/health
echo ""

# Step 3: Get attestation
echo -e "${YELLOW}[3/6] Getting enclave attestation...${NC}"
ATTESTATION=$(curl -s $HOST/attestation | jq -r '.data.quote // .data // .')
echo "Attestation: ${ATTESTATION:0:32}..."
echo ""

# Step 4: Get encryption key
echo -e "${YELLOW}[4/6] Fetching enclave encryption key...${NC}"
ENCLAVE_KEY=$(curl -s $HOST/encrypt-key | jq -r '.data.encryption_pubkey')
echo "Encryption Key: ${ENCLAVE_KEY:0:32}..."
echo ""

# Step 5: Provision a key
echo -e "${YELLOW}[5/6] Provisioning trading key to enclave...${NC}"
PAYLOAD='{"key_name": "demo-trading-key", "private_key_hex": "'$TEST_KEY'"}'
PROVISION_RESULT=$(curl -s -X POST -H "Content-Type: application/json" -d "$PAYLOAD" $HOST/provision)
echo "$PROVISION_RESULT" | jq . || echo "$PROVISION_RESULT"
echo ""

# Step 6: Execute encrypted trade
echo -e "${YELLOW}[6/6] Submitting encrypted trade command...${NC}"
echo ""

# Create encrypted trade
./target/release/ai-encryptor --host $HOST trade \
    --key-name demo-trading-key \
    --market "SOL-PERP" \
    --side buy \
    --size 0.5 \
    --price 100.0 \
    --order-type limit \
    --dry-run

echo ""
echo -e "${GREEN}✅ Demo complete!${NC}"
echo ""
echo "To view real results, check the host logs above."
echo ""
echo "Next steps:"
echo "  1. Provision a real Solana key"
echo "  2. Connect to 01.xyz API"
echo "  3. Remove --dry-run for live trading"

# Keep host running for manual inspection
echo ""
echo -e "${YELLOW}Host will run for 30 more seconds...${NC}"
sleep 30
