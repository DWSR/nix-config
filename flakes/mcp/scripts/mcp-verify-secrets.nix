{ pkgs }:
# The Rust CLI keeps decrypted values in process memory. Its wrapper supplies
# the absolute sops store path (sudo resets PATH) and the non-secret runtime tools.
import ./mcp-verify-secrets/package.nix { inherit pkgs; }
