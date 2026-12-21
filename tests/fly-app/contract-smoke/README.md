# Fly contract smoke

Build and run with Rust and Cargo from the repository root. Use only an existing
**disposable** Fly app; the check deploys Machines and leaves them running.

```sh
FLY_API_TOKEN=... FLY_SMOKE_CONFIRM_APP=my-app \
  cargo run --manifest-path tests/fly-app/contract-smoke/Cargo.toml -- \
  my-app registry.fly.io/my-app:smoke

FLY_API_TOKEN=... FLY_SMOKE_CONFIRM_APP=my-app \
  cargo run --manifest-path tests/fly-app/contract-smoke/Cargo.toml -- \
  --spec fly-app-spec.json --deploy fly-app-deploy my-app

# Add --failures before my-app to exercise missing-image and Fly rejection paths.
```

Image mode confirms the app, checks registry access, deploys the requested
image, then waits for a new or updated Machine to boot it. Module mode runs the
deployment program twice with isolated publication state and checks the live
Machine and app configurations after both runs. `FLY_SMOKE_CONFIRM_APP` must
match the app exactly; tokens are sent only in API headers or child-process
environments and are redacted from captured diagnostics.
