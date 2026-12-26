# Talos: physical Beelink U59 running the iii software factory

`nixosConfigurations.Talos` reuses the U59 hardware profile and the physical
A/B dm-verity, LUKS2 state, TPM2 enrollment, and systemd-sysupdate modules used
by hephaestus. As with hephaestus, the signed systemd-boot binaries and UKIs
are produced outside NixOS and use the enrolled Secure Boot keys.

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
keys enrolled in Talos firmware.

The iii engine and software-factory workers run locally. They use the existing
LiteLLM service at `litellm.tuxedo-musical.ts.net`; the factory and ADE console
are exposed privately as `svc:iii` and `svc:iii-console` over Tailscale. Their
credentials are in `secrets/Talos.yaml`, encrypted to Talos's dedicated age
recipient.

Refresh the store from 1Password:

```sh
nix run .#sync-sops-nix-from-1password -- Talos
```
