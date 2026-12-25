"""A fake recognizer for Rust: malformed replies for the process-boundary probes, and a
working one for the pipeline's tests (scenario "pipeline")."""

import json
import os
import struct
import sys
import time

MAX_HEADER = 65_536


def send(kind: str, request_id: str | None, **fields: object) -> None:
    header = json.dumps(
        {"v": 1, "kind": kind, "request_id": request_id, "payload_bytes": 0, **fields}
    ).encode("utf-8")
    sys.stdout.buffer.write(struct.pack("<I", len(header)) + header)
    sys.stdout.buffer.flush()


def read_request() -> dict:
    prefix = sys.stdin.buffer.read(4)
    if len(prefix) != 4:
        raise SystemExit(2)
    size = struct.unpack("<I", prefix)[0]
    header = json.loads(sys.stdin.buffer.read(size))
    if header["payload_bytes"]:
        sys.stdin.buffer.read(header["payload_bytes"])
    return header


def wait_while(path: str) -> None:
    while os.path.exists(path):
        time.sleep(0.01)


def next_answer(folder: str, kind: str) -> dict:
    """The next scripted answer to a request of this kind, taken from the test's folder
    (so a restarted recognizer goes on with the script); empty when there is none."""
    answers = os.path.join(folder, "answers")
    names = sorted(name for name in os.listdir(answers)
                   if name.startswith(f"{kind}-") and not name.endswith(".tmp"))
    if not names:
        return {}
    path = os.path.join(answers, names[0])
    with open(path, encoding="utf-8") as file:
        answer = json.load(file)
    os.remove(path)
    return answer


def note_request(folder: str, request: dict) -> None:
    """What the test can check afterwards: the request without its audio."""
    kept = {
        "kind": request["kind"],
        "samples": request.get("sample_count"),
        "hints": request.get("dictionary_hints"),
        "context": request.get("context"),
        "topics": request.get("topics"),
        "language": request.get("language"),
        "device": request.get("device"),
    }
    with open(os.path.join(folder, "requests"), "a", encoding="utf-8") as file:
        file.write(json.dumps(kept, ensure_ascii=False) + "\n")


def serve_pipeline(folder: str) -> None:
    """A recognizer for the pipeline's tests (Rust). Every recording reads as the same
    fixed words, and no part is ready while speaking, unless the test wrote an answer:
    a file `answers/<kind>-<number>` with the reply's fields, or
    - `"error": "CODE"` for a refused request, `"exit": true` for a crash,
    - `"hold": true` to keep the answer back while the file `hold_answer` exists.
    A preparation waits while the file `hold_prepare` exists (a slow model load); the
    recording right after it is the app's readiness check, which hears nothing.
    The file `recognizer` holds its process id."""
    with open(os.path.join(folder, "recognizer"), "w", encoding="utf-8") as file:
        file.write(str(os.getpid()))
    checking = False
    while True:
        request = read_request()
        kind = request["kind"]
        request_id = request["request_id"]
        if kind == "shutdown":
            send("bye", request_id)
            return
        if kind == "transcribe" and checking:
            checking = False
            send("result", request_id, session_id=request["session_id"], raw_text="")
            continue
        note_request(folder, request)
        answer = next_answer(folder, kind)
        if answer.pop("hold", False):
            wait_while(os.path.join(folder, "hold_answer"))
        if answer.pop("exit", False):
            raise SystemExit(5)
        if "error" in answer:
            send("error", request_id, code=answer["error"])
        elif kind in ("prepare", "prepare_english"):
            wait_while(os.path.join(folder, "hold_prepare"))
            checking = checking or kind == "prepare"
            send("ready", request_id, device=request.get("device", "cpu"))
        elif kind == "transcribe":
            text = answer.pop("text", FIXED_TEXT)
            send("result", request_id, session_id=request["session_id"], raw_text=text, **answer)
        elif kind == "stream_step":
            send("stream_result", request_id, session_id=request["session_id"], **answer)
        else:
            raise SystemExit(4)


FIXED_TEXT = "試験の文章です"


def main() -> None:
    scenario = sys.argv[1]
    if scenario == "bad_hello":
        send("hello", None)
        return
    if scenario == "hello_hang":
        time.sleep(30)
        return
    send("hello", None, worker_version="fake-1")
    if scenario == "eof":
        return
    if scenario == "pipeline":
        serve_pipeline(sys.argv[2])
        return
    request = read_request()
    if scenario in ("transcribe_eof", "transcribe_recover", "transcribe_measured"):
        if request["kind"] != "prepare":
            raise SystemExit(4)
        send("ready", request["request_id"])
        request = read_request()
        if request["kind"] != "transcribe":
            raise SystemExit(4)
        if scenario == "transcribe_eof":
            return
        send(
            "result",
            request["request_id"],
            session_id=request["session_id"],
            raw_text="",
            **({"elapsed_ms": 9000, "frontend_ms": 200, "decode_ms": 8800}
               if scenario == "transcribe_measured" else {}),
        )
        request = read_request()
        if request["kind"] != "shutdown":
            raise SystemExit(4)
        send("bye", request["request_id"])
        return
    if scenario == "wrong_id":
        send("bye", "another-request")
    elif scenario == "oversize":
        sys.stdout.buffer.write(struct.pack("<I", MAX_HEADER + 1))
        sys.stdout.buffer.flush()
    elif scenario == "shutdown_hang":
        time.sleep(30)
    elif scenario == "stderr_flood":
        sys.stderr.buffer.write(b"x" * 1_000_000)
        sys.stderr.buffer.flush()
        send("bye", request["request_id"])
    else:
        raise SystemExit(3)


if __name__ == "__main__":
    main()
