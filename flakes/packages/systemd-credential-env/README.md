# systemd-credential-env

A standalone Rust binary for programs that accept secrets via environment
variables but cannot read systemd credentials directly.

Build with `cargo build --release --locked` in this directory. Inside a service
where systemd has provided credentials named `api-token` and `db-password`, run:

```sh
systemd-credential-env api-token=API_TOKEN db-password=DB_PASSWORD -- /path/to/app --serve
```

The wrapper reads files from `$CREDENTIALS_DIRECTORY` and replaces itself with
the command. Arguments after `--` are passed unchanged. Variable names must match
`[A-Za-z_][A-Za-z0-9_]*`. Values override existing variables and are copied byte
for byte, including trailing newlines. Missing or
unreadable credentials, invalid mappings, and values containing NUL bytes cause
the wrapper to exit without running the command.

Prefer reading systemd credentials directly when possible. Environment variables
can be exposed to child processes and to tools that can inspect the process.
