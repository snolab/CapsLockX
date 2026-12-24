#!/bin/bash
# Create the "CapsLockX Dev" code signing certificate in the login keychain.
#
# macOS ties Accessibility and Screen Recording to an app's signature. An ad hoc
# signature changes with every build; one made with a fixed certificate does
# not, so the permissions survive a rebuild. For development builds on this Mac
# only: the certificate is self-signed and nothing is told to trust it.
#
# Undo: security delete-identity -c "CapsLockX Dev"
set -euo pipefail
NAME="${CLX_SIGN_IDENTITY:-CapsLockX Dev}"
KEYCHAIN="$(security login-keychain | sed 's/^ *"//; s/"$//')"

if security find-certificate -c "$NAME" "$KEYCHAIN" >/dev/null 2>&1; then
    echo "\"$NAME\" already exists in $KEYCHAIN"
    exit 0
fi

umask 077
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/cert.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -config "$TMP/cert.cnf" -keyout "$TMP/key.pem" -out "$TMP/cert.pem" 2>/dev/null
# The password only protects the file between these two commands.
PW="$(/usr/bin/openssl rand -hex 16)"
PW="$PW" /usr/bin/openssl pkcs12 -export -name "$NAME" \
    -inkey "$TMP/key.pem" -in "$TMP/cert.pem" -out "$TMP/id.p12" -passout env:PW
security import "$TMP/id.p12" -k "$KEYCHAIN" -P "$PW" -T /usr/bin/codesign >/dev/null
echo "created \"$NAME\" in $KEYCHAIN"
