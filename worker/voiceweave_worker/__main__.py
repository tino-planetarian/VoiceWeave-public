"""Start of the worker: one of the bundled installers, or the recognizer (`server`).
Importing this module never downloads a model."""
from __future__ import annotations

import os
import sys

TOOLS = ("--cuda-install", "--model-install")


def _run_tool(name: str, arguments: list[str]) -> int:
    """Explicit, user-triggered installers bundled in the same executable.

    They run before the offline switch below because a download needs the network;
    the recognition loop itself never reaches this code.
    """
    sys.argv = [f"{sys.argv[0]} {name}", *arguments]
    if name == "--cuda-install":
        from voiceweave_worker.cuda_install import main as tool_main
    else:
        from voiceweave_worker.model_install import main as tool_main
    return tool_main()


def main() -> int:
    if len(sys.argv) > 1 and sys.argv[1] in TOOLS:
        return _run_tool(sys.argv[1], sys.argv[2:])
    # Before any recognition library is imported: it never goes online.
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    from voiceweave_worker.server import Server

    server = Server(sys.stdin.buffer, sys.stdout.buffer)
    server.hello()
    if "--self-check" in sys.argv:
        return 0
    return server.serve()


if __name__ == "__main__":
    raise SystemExit(main())
