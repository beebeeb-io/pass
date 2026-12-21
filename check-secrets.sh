#!/usr/bin/env bash
# Pre-commit guard: blocks staged secrets, private material and build artifacts.
# Install: cp check-secrets.sh .git/hooks/pre-commit && chmod +x .git/hooks/pre-commit
# .gitleaks.toml holds the gitleaks rules for a full-tree scan run by hand; this is the fast local check.

set -euo pipefail

RED='\033[0;31m'
NC='\033[0m'
BLOCKED=0

STAGED=$(git diff --cached --name-only --diff-filter=ACM 2>/dev/null || true)
[ -z "$STAGED" ] && exit 0

# 1. Forbidden file names (private keys, signing material, env files, private dirs)
FORBIDDEN_FILES=(
    '(^|/)\.env'
    '\.pem$'
    '\.key$'
    '\.p8$'
    '\.p12$'
    '\.pfx$'
    '\.jks$'
    '\.keystore$'
    '\.mobileprovision$'
    '\.provisionprofile$'
    'credentials\.json'
    'service.account\.json'
    'id_rsa'
    'id_ed25519'
    'token\.json'
    '^board/'
    '^\.claude/'
    '(^|/)evidence/'
    '^private/'
    '^test-results/'
)
SAFE_FILE_ALLOWLIST='\.example$'

for pattern in "${FORBIDDEN_FILES[@]}"; do
    MATCHES=$(echo "$STAGED" | grep -iE "$pattern" | grep -vE "$SAFE_FILE_ALLOWLIST" || true)
    if [ -n "$MATCHES" ]; then
        echo -e "${RED}BLOCKED: private or secret file staged:${NC}"
        echo "$MATCHES"
        BLOCKED=1
    fi
done

# 2. Build artifacts
VENDOR_DIRS=(
    '(^|/)node_modules/'
    '^target/'
    '^store-dist/'
    '(^|/)dist/'
    '\.map$'
    '\.tsbuildinfo$'
)

for pattern in "${VENDOR_DIRS[@]}"; do
    MATCHES=$(echo "$STAGED" | grep -E "$pattern" || true)
    if [ -n "$MATCHES" ]; then
        echo -e "${RED}BLOCKED: build files staged:${NC}"
        echo "$MATCHES" | head -5
        BLOCKED=1
    fi
done

# 3. Secret patterns in contents (names only are printed, never the matched value)
SECRET_PATTERNS=(
    '[-]{5}BEGIN [A-Z0-9 ]*PRIVATE KEY[-]{5}'
    'AWS_SECRET_ACCESS_KEY'
    'AKIA[0-9A-Z]{16}'
    'sk_live_'
    'ghp_[a-zA-Z0-9]{36}'
    'gho_[a-zA-Z0-9]{36}'
    'github_pat_'
    'xox[bps]-'
    'DATABASE_URL=postgres://[^@]+:[^@]+@'
)

for file in $STAGED; do
    case "$file" in
        *.lock|*.png|*.jpg|*.woff2|*check-secrets*|*.example) continue ;;
    esac
    [ -f "$file" ] || continue
    for pattern in "${SECRET_PATTERNS[@]}"; do
        if grep -qEi "$pattern" "$file" 2>/dev/null; then
            echo -e "${RED}BLOCKED: possible secret in $file (pattern: $pattern)${NC}"
            BLOCKED=1
        fi
    done
done

if [ "$BLOCKED" -eq 1 ]; then
    echo ""
    echo -e "${RED}Commit blocked. Remove secrets and private files first.${NC}"
    echo "False positive: for a test fixture add its path to .gitleaks.toml, do not bypass the hook."
    exit 1
fi
exit 0
