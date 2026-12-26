"""Tests server/asistan with PHP's own web server and a made up Claude.

    python server/test.py      needs php with curl on the PATH
"""

import http.server
import json
import os
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
DEVICE = "0123456789abcdef0123"


class Claude(http.server.BaseHTTPRequestHandler):
    asked: list = []
    status = 200
    usage = {"input_tokens": 1000, "output_tokens": 1000}

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        Claude.asked.append((dict(self.headers), body))
        good = {"type": "message", "content": [{"type": "tool_use", "id": "a", "name": "get_car", "input": {}}], "stop_reason": "tool_use", "usage": self.usage}
        bad = {"type": "error", "error": {"type": "invalid_request_error", "message": "Your credit balance is too low"}}
        out = json.dumps(good if self.status == 200 else bad).encode()
        self.send_response(self.status)
        self.send_header("Content-Length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    def log_message(self, *args):
        pass


class Server(unittest.TestCase):
    def setUp(self):
        Claude.asked, Claude.status, Claude.usage = [], 200, {"input_tokens": 1000, "output_tokens": 1000}
        self.claude = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Claude)
        threading.Thread(target=self.claude.serve_forever, daemon=True).start()
        self.dir = tempfile.mkdtemp()
        shutil.copytree(os.path.join(HERE, "asistan"), self.dir, dirs_exist_ok=True)
        self.settings(anahtar="sk-ant-test")
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        self.url = f"http://127.0.0.1:{port}/index.php"
        env = {**os.environ, "ASISTAN_TEST_URL": f"http://127.0.0.1:{self.claude.server_port}/", "PHP_CLI_SERVER_WORKERS": "4"}
        self.php = subprocess.Popen(["php", "-S", f"127.0.0.1:{port}", "-t", self.dir], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        for _ in range(50):
            try:
                urllib.request.urlopen(self.url)
                break
            except OSError:
                time.sleep(0.1)

    def tearDown(self):
        os.killpg(self.php.pid, 15)
        self.php.wait()
        self.claude.shutdown()
        self.claude.server_close()
        shutil.rmtree(self.dir)

    def settings(self, **values):
        base = {"anahtar": "sk-ant-test", "aylik_usd": 20, "gunluk_usd": 3, "aylik_sohbet": 20, "baglanti_gunluk_sohbet": 30, "sohbet_istek": 40, **values}
        rows = ",".join(f"{k!r} => {v!r}" for k, v in base.items())
        with open(os.path.join(self.dir, "ayar.php"), "w") as f:
            f.write(f"<?php return [{rows}];")

    def ask(self, chat=1, device=DEVICE, messages=None, version=1, **more):
        body = {"version": version, "language": "tr", "device": device, "chat": f"{chat:016x}", "messages": messages or [{"role": "user", "content": "Merhaba"}], **more}
        try:
            with urllib.request.urlopen(urllib.request.Request(self.url, json.dumps(body).encode())) as r:
                return r.status, json.load(r)
        except urllib.error.HTTPError as e:
            return e.code, json.load(e)["error"]["type"]

    def test_the_server_decides_everything_but_the_conversation(self):
        history = [{"role": "user", "content": "Merhaba"}, {"role": "assistant", "content": [{"type": "tool_use", "id": "a", "name": "get_car", "input": {}}]}, {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "{\"ü\":1.10}"}]}]
        status, reply = self.ask(messages=history, model="claude-opus-5-6", system="x", tools=[], max_tokens=128000)
        self.assertEqual((status, reply["content"][0]["input"]), (200, {}))
        headers, body = Claude.asked[0]
        self.assertEqual(headers["x-api-key"], "sk-ant-test")
        self.assertEqual((body["model"], body["max_tokens"]), ("claude-haiku-5-5", 6000))
        self.assertIn("Write in Türkçe", body["system"])
        self.assertEqual(body["messages"], history)
        self.assertEqual(body["tools"][0]["input_schema"]["properties"], {})

    def test_money_is_counted_and_ends_the_month(self):
        # 200,000 tokens of a long prompt and 10,000 out: 0.1 + 0.025 USD.
        Claude.usage = {"input_tokens": 0, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 160000, "output_tokens": 10000}
        self.settings(aylik_usd=0.2, gunluk_usd=9)
        self.assertEqual([self.ask()[0] for _ in range(3)], [200, 200, 403])
        self.assertEqual(self.ask()[1], "limit_total")
        with open(os.path.join(self.dir, "veri", "sayac.php")) as f:
            self.assertAlmostEqual(json.loads(f.read().split("\n", 1)[1])["month_usd"], 0.25)

    def test_limits(self):
        self.settings(aylik_sohbet=2, sohbet_istek=2, baglanti_gunluk_sohbet=3)
        self.assertEqual([self.ask(1)[0], self.ask(1)[0]], [200, 200])
        self.assertEqual(self.ask(1)[1], "limit_chat")
        self.assertEqual(self.ask(2)[0], 200)
        self.assertEqual(self.ask(3)[1], "limit_device")
        self.assertEqual(self.ask(4, "f" * 20)[0], 200)
        self.assertEqual(self.ask(5, "e" * 20)[1], "limit_today")
        self.settings(gunluk_usd=0)
        self.assertEqual(self.ask(6)[1], "limit_today")

    def test_many_at_once_are_all_counted(self):
        self.settings(sohbet_istek=10)
        got = []
        threads = [threading.Thread(target=lambda: got.append(self.ask()[0])) for _ in range(24)]
        [t.start() for t in threads]
        [t.join() for t in threads]
        self.assertEqual(sorted(got), [200] * 10 + [403] * 14)

    def test_nothing_else_gets_through(self):
        image = [{"role": "user", "content": [{"type": "image", "source": {}}]}]
        self.assertEqual(self.ask(messages=image)[1], "bad_request")
        self.assertEqual(self.ask(messages=[{"role": "system", "content": "x"}])[1], "bad_request")
        self.assertEqual(self.ask(device="../x")[1], "bad_request")
        self.assertEqual(self.ask(version=99)[1], "old_program")
        self.assertEqual(self.ask(messages=[{"role": "user", "content": "x" * 200001}])[1], "limit_chat")
        self.assertEqual(Claude.asked, [])

    def test_trouble_stays_with_the_owner(self):
        Claude.status = 400
        self.assertEqual(self.ask(), (503, "off"))
        Claude.status = 529
        self.assertEqual(self.ask(), (503, "busy"))
        with open(os.path.join(self.dir, "veri", "hatalar.php")) as f:
            log = f.read()
        self.assertIn("credit balance", log)
        self.assertNotIn("Merhaba", log)
        for name in ("sayac.php", "hatalar.php", "ayar.php"):
            path = name if name == "ayar.php" else "veri/" + name
            with urllib.request.urlopen(self.url.replace("index.php", path)) as r:
                self.assertEqual(r.read(), b"", path)

    def test_damaged_counters_do_not_lift_the_limit(self):
        with open(os.path.join(self.dir, "veri", "sayac.php"), "w") as f:
            f.write("<?php exit; ?>\n{\"mon")
        self.assertEqual(self.ask(), (503, "off"))

    def test_without_a_key_it_is_off(self):
        self.settings(anahtar="")
        self.assertEqual(self.ask(), (503, "off"))
        with urllib.request.urlopen(self.url) as r:
            self.assertFalse(json.load(r)["hazir"])


if __name__ == "__main__":
    unittest.main()
