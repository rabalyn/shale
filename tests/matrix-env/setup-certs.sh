#!/bin/sh
# Makes a throw-away certificate authority and a server certificate for the Matrix test stack into ./certs (git-ignored). Run by
# matrix-env.sh up; safe to run again (it does nothing if the files exist and name the stack's hosts). The CA is only for this test
# environment: never trust it for anything else, and delete the folder when you are done.
# certs/ca-bundle.crt is the CA alone, a file the fence of the UI tests can put over the system's bundle: the Matrix add-on's helper
# gets no SSL_CERT_FILE (src/extension/chat/broker.rs clears its environment), so it trusts the system's bundle only (DEV-177).
set -eu
# SHALE_MATRIX_ENV_DIR names another folder for the certificates (a second copy of the stack, matrix-env.sh)
dir=${SHALE_MATRIX_ENV_DIR:-$(dirname "$0")}
mkdir -p "$dir/certs"
cd "$dir"
if [ -f certs/ca.crt ] && [ -f certs/tls.crt ] && [ -f certs/tls.key ] && [ -f certs/ca-bundle.crt ] && openssl x509 -noout -ext subjectAltName -in certs/tls.crt | grep -q "DNS:matrix.shale.test"; then
  exit 0
fi
umask 077
# authorityKeyIdentifier (below): Python 3.13 and newer, which seeds this stack from the host (scripts/perf-memory/seed), refuses a certificate without it
openssl req -x509 -newkey rsa:3072 -nodes -days 365 -subj "/CN=Shale Matrix test CA" \
  -addext "basicConstraints=critical,CA:TRUE,pathlen:0" -addext "keyUsage=critical,keyCertSign,cRLSign" \
  -keyout certs/ca.key -out certs/ca.crt
openssl req -newkey rsa:3072 -nodes -subj "/CN=matrix.shale.test" -keyout certs/tls.key -out certs/tls.csr
printf 'subjectAltName=DNS:matrix.shale.test,DNS:shale.test,DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid\n' > certs/ext.cnf
openssl x509 -req -in certs/tls.csr -CA certs/ca.crt -CAkey certs/ca.key -CAcreateserial -days 365 -extfile certs/ext.cnf -out certs/tls.crt
cp certs/ca.crt certs/ca-bundle.crt
rm -f certs/tls.csr certs/ext.cnf certs/ca.srl
# the Synapse container reads these as another user
chmod 755 certs
chmod 644 certs/ca.crt certs/ca-bundle.crt certs/tls.crt certs/tls.key
echo "certificates written to $(pwd)/certs (CA: certs/ca.crt)"
