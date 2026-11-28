"""Drive the debug desktop fixture through a loopback chat/completions server."""

import argparse
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import tempfile
import threading
import time
import wave


def bundle(album):
    field = "album" if album else "artist"
    label = "专辑" if album else "歌手"
    action_id = "fixture.archive." + field
    return {
        "name": f"按{label}归档", "file_mode": "required",
        "runtime_inputs": [{"id": "archive_root", "label": "归档目录", "kind": "folder", "required": True}],
        "steps": [{"action_id": action_id, "parameters": {}}],
        "actions": [{"id": action_id, "name": f"按{label}复制", "inputs": [], "required_capabilities": ["copy"],
                     "source": "function run(ctx,item,input){return {kind:'copy',destination:item.inputs.archive_root+'/'+(item." + field + "||'未知" + label + "')};}"}],
    }


def main():
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=root / "target/debug/musicdesk.exe")
    args = parser.parse_args()
    target = root / "target/workbench-ai-acceptance"
    target.mkdir(parents=True, exist_ok=True)
    errors, received = [], []

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                assert self.path == "/v1/chat/completions"
                assert self.headers.get("Authorization") is None
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                assert body["model"] == "musicdesk-fixture"
                messages = body["messages"]
                assert "private-test-recording" not in str(messages)
                assert "unselected-recording" not in str(messages)
                if messages[-1]["content"] == "Reply OK.":
                    received.append("probe")
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(b'{"choices":[{"message":{"content":"OK"}}]}')
                    return
                user = json.loads(messages[-1]["content"])
                assert "copy" in user["context"]["capabilities"]
                prompt = user["request"]
                received.append(prompt)
                if "断流" in prompt:
                    self.send_response(200)
                    self.send_header("Content-Length", "1024")
                    self.end_headers()
                    self.wfile.write(b'{"choices":')
                    return
                if "取消" in prompt:
                    time.sleep(1.2)
                if "慢回复" in prompt:
                    time.sleep(.35)
                if "专辑" in prompt:
                    assert user["context"]["flow"]["steps"][0]["action_id"] == "fixture.archive.artist"
                reply = json.dumps({"message": "已准备好归档步骤", "bundle": bundle("专辑" in prompt)}, ensure_ascii=False)
                body = json.dumps({"choices": [{"message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass
            except Exception as exc:
                errors.append(str(exc) or type(exc).__name__)
                self.send_error(400)

    with tempfile.TemporaryDirectory(dir=target) as directory, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        fixture = Path(directory)
        (fixture / "inputs").mkdir()
        selected = fixture / "inputs/private-test-recording.wav"
        unselected = fixture / "inputs/unselected-recording.wav"
        for index, name in enumerate((selected, unselected), 1):
            with wave.open(str(name), "wb") as track:
                track.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
                track.writeframes(bytes([index, 0]) * 8000)
        originals = {path: path.read_bytes() for path in (selected, unselected)}
        threading.Thread(target=server.serve_forever, daemon=True).start()
        startup = None
        if os.name == "nt":
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = 0
        env = dict(os.environ, MUSICDESK_TEST_DATA_DIR=directory, MUSICDESK_TEST_PAGE="workbench-ai-e2e",
                   MUSICDESK_TEST_WINDOW_SIZE="1100x700", MUSICDESK_AI_TEST_PORT=str(server.server_port))
        app = subprocess.Popen([str(args.exe.resolve())], env=env, startupinfo=startup)
        try:
            marker = fixture / "ai-result.json"
            deadline = time.monotonic() + 90
            while not marker.exists():
                if app.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f"UI fixture terminated or timed out, exit={app.poll()}, requests={len(received)}")
                time.sleep(.2)
            report = json.loads(marker.read_text(encoding="utf-8"))
            report.update(request_count=len(received), protocol_errors=errors, evidence="debug GPUI callbacks + loopback HTTP + SQLite reload + disk copy")
            if not report["success"]:
                report["fixture_files"] = [str(item.relative_to(fixture)) for item in fixture.rglob("*") if item.is_file() and item.parent.name != "tracks"]
                if (fixture / "workbench-runs.jsonl").exists():
                    report["runs"] = (fixture / "workbench-runs.jsonl").read_text(encoding="utf-8")
            assert report["success"] and len(received) == 6 and not errors, report
            assert all(path.read_bytes() == content for path, content in originals.items())
            assert list((fixture / "archive").rglob("*.wav")) == [fixture / "archive/未知歌手/private-test-recording.wav"]
            report.update(work_files=2, selected_files=1, archived_files=1, empty_selection_blocked=True)
            (target / "latest.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
            print(target / "latest.json")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)
            server.shutdown()


if __name__ == "__main__":
    main()
