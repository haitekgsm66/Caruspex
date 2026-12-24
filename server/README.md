# The server of the assistant

`asistan/` is the part of the chat that runs on the web space of the publisher (PHP 8.0 or newer with curl; no
database, no Composer). The program sends the conversation to `asistan/index.php`, which adds the key, the model
(Claude Haiku 5.5), the instructions and the tools, and counts what it costs. Its address is `assistant` in
`brand.json`.

- `ayar.php`: the key and the limits. Never commit a key.
- `asistan-1.json`: instructions and tools for programs of version 1 (`VERSION` in `app/src/assistant/claude.ts`).
  A change here reaches every program at once, but breaks off conversations that run at that moment. A new or changed
  tool needs a new version and a new file; the old file stays for the old programs.
- `veri/`: the counters and the errors of the service. No conversation, no address, no frame number.

Opened in a browser, the address says whether everything is in place. `python server/test.py` runs the tests.
