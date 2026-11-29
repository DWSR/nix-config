# Option schema for the exported Fabro server module's deployment-owned
# values. Kept beside `fabro.nix` so the area owns the schema and consumers
# (including the standalone fixture) supply their own public URL and GitHub
# sign-in allowlist.
{
  lib,
  ...
}:
{
  options.fabro.server = {
    webUrl = lib.mkOption {
      type = lib.types.str;
      description = "Public URL the Fabro web UI redirects to (the tailnet service endpoint).";
    };

    githubAllowedUsernames = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "GitHub usernames allowed to sign in to the Fabro web UI.";
    };
  };
}
