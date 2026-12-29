#!/bin/sh
# Makes a throw-away certificate authority and a server certificate for the names of the feeds stack into <dir>/certs
# (default: $SHALE_FEEDS_ENV_DIR/certs, git-ignored). Run by feeds-env.sh up; safe to run again (it does nothing if the files exist).
# The names: social.shale.test (the Mastodon server), bsky.shale.test (Bluesky), and plc.directory and video.bsky.app, which
# Shale's program has fixed in its code (DID documents, the video service: see README.md, "What the program fixes"); they are only
# names INSIDE the UI tests' fence, where they lead to this stack and nowhere else. localhost and 127.0.0.1 are in it too.
# The CA is only for this test environment: never trust it for anything else, and delete the folder when you are done.
set -eu
dir=${1:-${SHALE_FEEDS_ENV_DIR:-$(cd "$(dirname "$0")" && pwd)/data}}
mkdir -p "$dir/certs"
cd "$dir/certs"
if [ -f ca.crt ] && [ -f tls.crt ] && [ -f tls.key ] && openssl x509 -noout -ext subjectAltName -in tls.crt | grep -q "DNS:video.bsky.app" && openssl x509 -noout -ext subjectAltName -in tls.crt | grep -q "DNS:social.shale.test" && openssl x509 -noout -ext authorityKeyIdentifier -in tls.crt 2>/dev/null | grep -q "Authority Key"; then
  exit 0
fi
umask 077
# authorityKeyIdentifier: Python 3.13 and newer (the seed) refuse a certificate without it
openssl req -x509 -newkey rsa:3072 -nodes -days 365 -subj "/CN=Shale feeds test CA" \
  -addext "basicConstraints=critical,CA:TRUE,pathlen:0" -addext "keyUsage=critical,keyCertSign,cRLSign" \
  -keyout ca.key -out ca.crt
openssl req -newkey rsa:3072 -nodes -subj "/CN=social.shale.test" -keyout tls.key -out tls.csr
printf 'subjectAltName=DNS:social.shale.test,DNS:bsky.shale.test,DNS:plc.directory,DNS:video.bsky.app,DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid\n' > ext.cnf
openssl x509 -req -in tls.csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 365 -extfile ext.cnf -out tls.crt
rm -f tls.csr ext.cnf ca.srl
# the front container reads these as another user
chmod 755 .
chmod 644 ca.crt tls.crt tls.key
echo "certificates written to $dir/certs (CA: ca.crt)"
