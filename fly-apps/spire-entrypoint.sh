#!/bin/sh
set -eu

mkdir -p /etc/spire/server /run/spire/server/private /tmp/spire-server/private /var/lib/spire/server

: "${SPIRE_SSH_HOST_CA_PUB_B64:?set the SPIRE_SSH_HOST_CA_PUB_B64 Fly secret}"
: "${SPIRE_TPM_DEVID_CA_B64:?set the SPIRE_TPM_DEVID_CA_B64 Fly secret}"
: "${SPIRE_TPM_ENDORSEMENT_CA_B64:?set the SPIRE_TPM_ENDORSEMENT_CA_B64 Fly secret}"

printf '%s' "$SPIRE_SSH_HOST_CA_PUB_B64" | base64 -d > /etc/spire/server/ssh-host-ca.pub
printf '%s' "$SPIRE_TPM_DEVID_CA_B64" | base64 -d > /etc/spire/server/tpm-devid-ca.pem
printf '%s' "$SPIRE_TPM_ENDORSEMENT_CA_B64" | base64 -d > /etc/spire/server/tpm-endorsement-ca.pem

unset SPIRE_SSH_HOST_CA_PUB_B64 SPIRE_TPM_DEVID_CA_B64 SPIRE_TPM_ENDORSEMENT_CA_B64

exec /bin/spire-server run -config /bin/mc-spire-server.conf
