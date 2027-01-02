# Talos: physical Beelink U59 running the iii software factory

`nixosConfigurations.Talos` reuses the U59 hardware profile and the physical
A/B dm-verity, LUKS2 state, TPM2 enrollment, and systemd-sysupdate modules used
by hephaestus. As with hephaestus, the signed systemd-boot binaries and UKIs
are produced outside NixOS and use the enrolled Secure Boot keys.

Talos and Hephaestus share an ext4 `/var` project-quota migration in the
initrd. Before mounting `/var`, it enables the ext4 project/quota features and
quota inode when absent; it is a no-op once enabled and also handles a freshly
formatted state partition after reflashing.

Build the signed, compressed system disk image (and its sysupdate artifacts)
with the builder-area command. This routes Linux closure builds to the
configured remote builders and leaves the local builder VM for image signing:

```sh
external_builders="$(nix config show external-builders | jq -c 'map(.systems = [])')"
NIX_CONFIG="external-builders = $external_builders" \
  nix run ./flakes/builders#build-image -- talos \
    --op-ref 'op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password' \
    --sops-age-ref op://Private/sops-age-key-talos/notesPlain \
    --pki-ref 'op://Infrastructure/Hephaestus Secure Boot PKI' \
    --output "$PWD/talos.img.zst"
```

The output path must not already exist. The PKI item must match the Secure Boot
keys enrolled in Talos firmware. The build writes the three compressed
sysupdate artifacts, `Uapi16Manifest`, and `IMAGE-INFO.txt` beside the output.
`Uapi16Manifest` is a signed PKCS#7 UAPI.16 manifest recording the three
artifact sizes and SHA-256 digests plus the source commit in its root
`xNixConfigSourceCommit` extension. The same commit is set as
`system.configurationRevision` and as `IMAGE_SOURCE_COMMIT` in the signed UKI
and `/etc/os-release`.

To build an image from the current checkout, copy its sysupdate artifacts to
Talos, and install them without restarting the running system, run from the
repository root:

```sh
./scripts/talos-update.sh
```

The new root slot and UKI are staged for the next boot; this script does not
reboot or kexec the host. Override the defaults with `TALOS_HOST`,
`TALOS_OP_REF`, `TALOS_SOPS_AGE_REF`, or `TALOS_PKI_REF`.

The iii engine, software-factory workers, and LiteLLM proxy run locally. The
proxy is exposed as `svc:litellm` at `litellm.tuxedo-musical.ts.net`; the
factory and ADE console are exposed privately as `svc:iii` and
`svc:iii-console` over Tailscale. Their credentials are in `secrets/Talos.yaml`,
encrypted to Talos's dedicated age recipient. After the first deployment,
initialize the ChatGPT subscription with `sudo litellm-chatgpt-login` on Talos;
the login state is stored under `/var/lib/litellm` and is not part of the Nix
store.

Refresh the store from 1Password:

```sh
nix run .#sync-sops-nix-from-1password -- Talos
```

### Remote iii workers

Local workers still use the trusted `ws://127.0.0.1:49134` listener. `svc:iii`
now forwards to the authenticated listener on `127.0.0.1:49135` at the same
`wss://iii.tuxedo-musical.ts.net/` URL. Anonymous connections are rejected.
`svc:iii-console` is unchanged.

Before connecting the Fly worker, generate a dedicated random bearer token
(for example, `openssl rand -hex 32`). Install it on Talos at
`/var/lib/iii-remote-auth/token` (root-owned, mode `0400`, in a root-owned `0700`
directory on encrypted `/var`) and restart `iii-remote-auth.service`. Add the
same value to Fly secrets as `III_TOKEN`; iii SDK 0.26.x uses it for the
`Authorization: Bearer` WebSocket header. Keep `svc:iii` private to the tailnet.
Without a provisioned token and running auth worker the listener denies all
remote workers; local workers are unaffected.

The remote worker can call `webhook::ingest` in `software-factory` once an
on-prem worker registers it. This change does not implement the ingest
function. Remote workers cannot register functions or observers.

## Observability

`services.opentelemetry-collector` runs the contrib collector to scrape the
host's local Prometheus exporters (`node` on `:9100`, `systemd` on `:9558`,
`smartctl` on `:9633`, and `process` on `:9256`) plus the local systemd journal,
then exports both metrics and logs over OTLP HTTP to the Grafana Cloud gateway
(`https://otlp-gateway-prod-ca-east-0.grafana.net/otlp`). Basic-auth
credentials are decrypted by sops-nix from `secrets/Talos.yaml` to root-only
files. systemd passes private copies via `LoadCredential=`; the collector
reads them as files, not as environment variables. Changes to either secret
restart the collector so it picks up the new credentials. Batches are queued in
the file-backed `file_storage` extension under `/var/lib/opentelemetry-collector`
so telemetry survives reboots and connectivity outages. Both pipelines run the
resource-detection processor's `system` detector with `hostname_sources = [ "os" ]`
so only the short OS hostname is emitted as the `host.name` resource attribute.
