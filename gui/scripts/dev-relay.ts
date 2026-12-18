// Dev only: a WebSocket on 127.0.0.1 that runs `slipway connect` per client, so the
// front end can be checked in a plain browser (no Tauri). Environment:
//   SLIPWAY_BIN     the slipway binary (default ~/projects/slipway/target/release/slipway)
//   RELAY_PORT    default 7421
//   FAKE_PANES=1  answer watch/unwatch/keys/resize here (a fake terminal), for when
//                 the server has no pane streaming yet
import { spawn, type ServerWebSocket, type Subprocess } from "bun";

const bin = process.env.SLIPWAY_BIN ?? `${process.env.HOME}/projects/slipway/target/release/slipway`;
const port = Number(process.env.RELAY_PORT ?? 7421);
const fake = process.env.FAKE_PANES === "1";
const b64 = (s: string) => Buffer.from(s).toString("base64");

type Data = { proc: Subprocess<"pipe", "pipe", "inherit"> };

const screen =
  [
    "\x1b[1;38;2;196;167;231m ╭─ fake pane ────────────────────────╮\x1b[0m",
    "\x1b[38;2;156;207;216m $\x1b[0m echo streaming is not built yet",
    " streaming is not built yet",
    "\x1b[38;2;246;193;119m $\x1b[0m ",
  ].join("\n") + "\n";

/** Answers the pane calls itself; true when it did. */
function fakeCall(ws: ServerWebSocket<Data>, line: string): boolean {
  const req = JSON.parse(line);
  const reply = (result: unknown) => ws.send(JSON.stringify({ id: req.id, ok: true, result }));
  switch (req.method) {
    case "watch":
      reply({ pane: req.params.pane, cols: 80, rows: 24, cursor_x: 3, cursor_y: 3, screen });
      return true;
    case "unwatch":
    case "resize":
      reply({});
      return true;
    case "keys": {
      reply({});
      const text = Buffer.from(req.params.data, "base64").toString().replace(/\r/g, "\r\n");
      ws.send(JSON.stringify({ event: "output", what: [], pane: req.params.pane, data: b64(text) }));
      return true;
    }
    default:
      return false;
  }
}

Bun.serve<Data>({
  hostname: "127.0.0.1",
  port,
  fetch(req, server) {
    const proc = spawn([bin, "connect"], { stdin: "pipe", stdout: "pipe", stderr: "inherit" });
    return server.upgrade(req, { data: { proc } }) ? undefined : new Response("websocket only", { status: 426 });
  },
  websocket: {
    async open(ws) {
      const dec = new TextDecoder();
      let buf = "";
      for await (const chunk of ws.data.proc.stdout) {
        buf += dec.decode(chunk);
        const lines = buf.split("\n");
        buf = lines.pop() ?? "";
        for (const l of lines) ws.send(l);
      }
      ws.close();
    },
    message(ws, raw) {
      const line = String(raw);
      if (fake && fakeCall(ws, line)) return;
      ws.data.proc.stdin.write(line + "\n");
      ws.data.proc.stdin.flush();
    },
    close(ws) {
      ws.data.proc.kill();
    },
  },
});
console.log(`dev relay on ws://127.0.0.1:${port} -> ${bin} connect${fake ? " (fake panes)" : ""}`);
