import runpy
import signal
import sys
from contextlib import suppress
from unittest.mock import Mock, patch

main = runpy.run_path(sys.argv[1])["main"]

for release, uid, stat, expected in [
    ("15.7", 0, "Ss", signal.SIGSTOP),
    ("26.5", 501, "Ts", signal.SIGCONT),
    ("26.6.1", 0, "Ss", None),
    ("27.0", 0, "Ss", None),
    ("27.0.1", 0, "Ss", signal.SIGSTOP),
    ("27.2.1", 501, "Ts", signal.SIGCONT),
]:
    with (
        patch("platform.mac_ver", return_value=(release, (), "arm64")),
        patch("signal.signal") as register,
        patch("os.kill") as kill,
        patch("time.sleep", side_effect=SystemExit),
        patch.dict(main.__globals__, {
            "get_console_uid": Mock(return_value=uid),
            "get_audiomxd_pid_and_stat": Mock(return_value=(42, stat)),
        }),
    ):
        if expected is None:
            main()
            kill.assert_not_called()
            register.assert_not_called()
        else:
            with suppress(SystemExit):
                main()
            kill.assert_called_once_with(42, expected)
            register.assert_called_once_with(signal.SIGTERM, main.__globals__["resume_on_shutdown"])
            if stat.startswith("T"):
                kill.reset_mock()
                with suppress(SystemExit):
                    register.call_args.args[1](signal.SIGTERM, None)
                kill.assert_called_once_with(42, signal.SIGCONT)
