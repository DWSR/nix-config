# The LiteLLM version pin both proxies build from: the mac host's launchd
# agent and the fabro-vm guest's systemd unit. nixpkgs (release and unstable
# alike) still packages 1.108.0, so the area carries the bump as a package
# override instead of waiting on the input.
#
# Upstream restructured the tree at 1.111: the Python extension crate moved
# from `litellm-rust/` to `litellm/rust/`, `litellm-proxy-extras` moved from
# its own top-level directory to `litellm/proxy-extras/`, and the proxy extras
# grew the SQL/observability dependencies the 1.113 proxy imports (alembic,
# sqlalchemy, casbin, granian, ldap3, orjson, ...). nixpkgs' own derivation
# shape is kept; only what the tree move and the new extras changed is
# overridden.
#
# The nixpkgs offline cost-map patch is dropped: 1.113 waits on
# `_litellm_import_complete` inside the refreshed-install path itself, which
# is what the patch added.
{ pkgs }:
let
  version = "1.113.2";

  src = pkgs.fetchFromGitHub {
    owner = "BerriAI";
    repo = "litellm";
    tag = "v${version}";
    hash = "sha256-wkSBJkW1L8mg5ph2FQK7okU3kz98Fy5rSoLFiObiNzg=";
  };

  cargoRoot = "litellm/rust";
in
_pyfinal: pyprev: {
  litellm = pyprev.litellm.overridePythonAttrs (old: {
    inherit version src cargoRoot;

    cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
      pname = "litellm";
      inherit version src cargoRoot;
      hash = "sha256-OslTc/HFWWtlmZCUoWpzCtVuC157OKtCpaiuUVgktUE=";
    };

    patches = [ ];

    # The console entry points (`litellm`, `lite`, `litellm-proxy`) import a
    # top-level `litellm_cli`: upstream's wheel build repacks `litellm/cli`
    # into it (`.github/packaging/build_backend.py` + `cli_package.py`),
    # which nixpkgs' maturin hook bypasses. Make the same move in the source
    # so the built wheel matches the released one.
    postPatch = (old.postPatch or "") + ''
      mv litellm/cli litellm_cli
      substituteInPlace pyproject.toml \
        --replace-fail 'python-packages = ["litellm"]' 'python-packages = ["litellm", "litellm_cli"]'
    '';

    # Upstream's release profile is `lto = "fat"` with `codegen-units = 1`.
    # The Python bridge crate is one huge pyo3 cdylib, and fat LTO of it
    # outgrows a 7 GiB aarch64-linux builder: rustc is OOM-killed mid-LTO
    # (thin LTO dies the same way). Build the bridge with per-crate codegen
    # units instead, which the proxy's request path does not depend on.
    env = (old.env or { }) // {
      CARGO_PROFILE_RELEASE_LTO = "false";
      CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
    };

    # `anyio` is imported directly by the proxy modules (keepalive, gzip
    # middleware) instead of only arriving through `httpx`.
    dependencies = old.dependencies ++ [ pyprev.anyio ];

    optional-dependencies = old.optional-dependencies // {
      # `pyroscope-io` and `litellm-enterprise` stay out: neither is packaged
      # in nixpkgs and both are guarded at runtime (the profiler and the
      # private enterprise extensions).
      proxy = old.optional-dependencies.proxy ++ [
        pyprev.alembic
        pyprev.audioop-lts
        pyprev.backports-zstd
        pyprev.casbin
        pyprev.granian
        pyprev.hiredis
        pyprev.ldap3
        pyprev.opentelemetry-instrumentation-fastapi
        pyprev.psycopg
        pyprev.semver
        pyprev.sqlalchemy
        pyprev.tzdata
      ];
    };
  });

  # Built out of the proxy's own source tree, so the source and its directory
  # follow the pin. The extras are a separately versioned distribution
  # (`litellm-proxy-extras==0.4.123` in the 1.113.2 proxy extra), and the
  # metadata check compares that number to the derivation's version.
  litellm-proxy-extras = pyprev.litellm-proxy-extras.overridePythonAttrs (_: {
    version = "0.4.123";
    inherit src;
    sourceRoot = "${src.name}/litellm/proxy-extras";

    # `pytestCheckHook` walks up from `source/litellm/proxy-extras` to
    # `source/litellm` and collects the proxy package itself, whose imports
    # need the proxy's whole dependency set. The install and
    # `pythonImportsCheck` still cover the build; the proxy's generated
    # Prisma client test covers the runtime.
    doCheck = false;
  });
}
