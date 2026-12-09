# Shared fixed-package overrides for the repository's stable package set.
# Root exports this overlay as `outputs.overlays.fixed-packages`; consumers
# apply it before `unstable-packages` and `custom-packages`, exactly as the
# pre-area composite did.
{ inputs }:
final: prev: {
  # https://github.com/NixOS/nixpkgs/issues/507531
  direnv = prev.direnv.overrideAttrs (_: {
    doCheck = false;
  });

  inherit ((import inputs.nixpkgs-unstable { inherit (final.stdenv.hostPlatform) system; })) mas;

  # The `mcp` Python SDK (1.26.0, pulled in by the mcp-server-time and
  # ast-grep-mcp overlay packages) has a flaky stdio test that fails under the
  # Nix sandbox + xdist parallelism: `test_stdio_client_bad_path` races the
  # intentionally-broken subprocess's immediate exit and raises
  # BrokenResourceError out of the task group instead of handling it. nixpkgs
  # already disables ~13 sibling stdio/process-lifecycle tests for this package
  # (test_basic_child_process_cleanup, test_early_parent_exit,
  # test_stdin_close_triggers_cleanup, ...); this is the same class of flake.
  # pythonPackagesExtensions applies the override to every python3XPackages set
  # (python312 → mcp-server-time, python313 → ast-grep-mcp).
  pythonPackagesExtensions = (prev.pythonPackagesExtensions or [ ]) ++ [
    (_pyfinal: pyprev: {
      mcp = pyprev.mcp.overridePythonAttrs (
        old:
        {
          disabledTests = (old.disabledTests or [ ]) ++ [ "test_stdio_client_bad_path" ];
        }
        // final.lib.optionalAttrs final.stdenv.hostPlatform.isDarwin {
          # Individual server tests pass in isolation, but the full upstream
          # suite accumulates process-cleanup failures until later localhost
          # servers miss their fixed startup deadlines.
          doCheck = false;
        }
      );
      # These timing tests expect exactly two pings; Kqueue can schedule three
      # while still delivering the complete five-event stream.
      sse-starlette = pyprev.sse-starlette.overridePythonAttrs (old: {
        disabledTests = (old.disabledTests or [ ]) ++ [
          "test_response_send_whenValidInput_thenGeneratesExpectedOutput"
          "test_eventSourceResponse_whenUsingMemoryChannel_thenHandlesAsyncQueueCorrectly"
        ];
      });
      # `watchfiles` (reached through fastapi's standard extras in the MCP
      # toolchain) asserts the exact event set in `test_add_non_recursive`.
      # On macOS, FSEvents can report a Metadata(Extended) modification for
      # the new file before the Create event, so the watch window records both
      # `(2, path)` and `(1, path)` and the test fails nondeterministically.
      # Keep the suite on Linux, where the inotify stream matches exactly.
      watchfiles = pyprev.watchfiles.overridePythonAttrs (old: {
        disabledTests =
          (old.disabledTests or [ ])
          ++ final.lib.optionals final.stdenv.hostPlatform.isDarwin [
            "test_add_non_recursive"
          ];
      });
      # nixpkgs gates this disable on pythonAtLeast "3.14" because of a py3.14
      # pickling restriction, but the identical pickle error
      # (Can't pickle local object 'FastAPI.setup.<locals>.openapi') also fires
      # on py3.13 for the two e2e variants in
      # tests/e2e/push_notifications/test_default_push_notification_support.py,
      # failing the a2a-sdk build and taking pkgs.litellm (which pulls in
      # a2a-sdk as an extra_proxy dependency) down with it. Make the disable
      # unconditional; `-k` substring matching also deselects the e2e variants.
      a2a-sdk = pyprev.a2a-sdk.overridePythonAttrs (old: {
        disabledTests = (old.disabledTests or [ ]) ++ [
          "test_notification_triggering"
          "test_trace_function_sync_attribute_extractor_error_logged"
        ];
      });
      # `httpcore2`'s two HTTP/2 cancellation tests wrap `conn.request` in a
      # 10 ms `anyio.move_on_after` and then assert the multiplexed connection
      # is still open. Under the saturation of a full host build, that window
      # can expire during the connection handshake instead of the request or
      # response, so the connection is already closed and
      # `test_h2_timeout_during_request` / `test_h2_timeout_during_response`
      # fail. nixpkgs already skips both on riscv64 for the same reason;
      # extend the skip to every platform.
      httpcore2 = pyprev.httpcore2.overridePythonAttrs (old: {
        disabledTests = (old.disabledTests or [ ]) ++ [
          "test_h2_timeout_during_request"
          "test_h2_timeout_during_response"
        ];
      });
      # This integration test runs many subprocesses after tagging, then
      # asserts the tag timestamp is less than a minute old. Under parallel
      # builds, the test can outlast that wall-clock window.
      dunamai = pyprev.dunamai.overridePythonAttrs (old: {
        patches = (old.patches or [ ]) ++ [
          (final.writeText "dunamai-tag-timestamp-window.patch" ''
            diff --git a/tests/integration/test_dunamai.py b/tests/integration/test_dunamai.py
            --- a/tests/integration/test_dunamai.py
            +++ b/tests/integration/test_dunamai.py
            @@ -90,6 +90,9 @@
             @pytest.mark.skipif(shutil.which("git") is None, reason="Requires Git")
             def test__version__from_git__with_annotated_tags(tmp_path) -> None:
                 run = make_run_callback(tmp_path)
                 from_vcs = make_from_callback(Version.from_git)
            +    # This test performs many subprocess checks after creating its first tag.
            +    # Keep the VCS assertions without imposing a one-minute wall-clock limit.
            +    from_explicit_vcs = make_from_callback(Version.from_vcs, chronological=False)
                 b = "master"
                 legacy = is_git_legacy()
          '')
        ];
      });
    })
  ];
}
