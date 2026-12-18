import { describe, expect, test } from "bun:test";
import { SlipwayClient, base64ToBytes, bytesToBase64, textToBase64, type Transport } from "./protocol";

function fake() {
  const sent: any[] = [];
  let line: (l: string) => void = () => {};
  let close: (r: string) => void = () => {};
  const t: Transport = {
    send: (l) => void sent.push(JSON.parse(l)),
    onLine: (cb) => void (line = cb),
    onClose: (cb) => void (close = cb),
    close: () => {},
  };
  return { t, sent, push: (o: unknown) => line(JSON.stringify(o)), drop: (r: string) => close(r) };
}

describe("client", () => {
  test("requests carry ids and resolve by id, out of order", async () => {
    const f = fake();
    const c = new SlipwayClient(f.t);
    const a = c.request({ method: "snapshot" });
    const b = c.request({ method: "fold", params: { key: "all", folded: false } });
    expect(f.sent).toEqual([
      { id: 1, method: "snapshot" },
      { id: 2, method: "fold", params: { key: "all", folded: false } },
    ]);
    f.push({ id: 2, ok: true, result: { x: 2 } });
    f.push({ id: 1, ok: true, result: "one" });
    expect(await b).toEqual({ x: 2 });
    expect(await a).toBe("one");
  });
  test("an error response rejects with the server's text", async () => {
    const f = fake();
    const c = new SlipwayClient(f.t);
    const p = c.request({ method: "send_notes", params: { session: "s", force: false } });
    f.push({ id: 1, ok: false, error: "session is working" });
    await expect(p).rejects.toThrow("session is working");
  });
  test("events go to listeners, not to requests; junk lines are ignored", () => {
    const f = fake();
    const c = new SlipwayClient(f.t);
    const got: unknown[] = [];
    const off = c.onEvent((e) => got.push(e));
    f.push({ event: "changed", what: ["sessions"] });
    f.push({ event: "output", what: [], pane: "%3", data: "aGk=" });
    off();
    f.push({ event: "changed", what: ["prs"] });
    expect(got).toEqual([
      { event: "changed", what: ["sessions"] },
      { event: "output", what: [], pane: "%3", data: "aGk=" },
    ]);
  });
  test("a request times out", async () => {
    const f = fake();
    const c = new SlipwayClient(f.t, 20);
    await expect(c.request({ method: "stats" })).rejects.toThrow("no answer to stats");
  });
  test("closing rejects what is pending and later requests", async () => {
    const f = fake();
    const c = new SlipwayClient(f.t);
    let reason = "";
    c.onClose((r) => (reason = r));
    const p = c.request({ method: "refresh" });
    f.drop("connection closed");
    await expect(p).rejects.toThrow("connection closed");
    expect(reason).toBe("connection closed");
    await expect(c.request({ method: "refresh" })).rejects.toThrow("not connected");
  });
});

describe("base64", () => {
  test("bytes round trip, including non-UTF-8 and large input", () => {
    const bytes = new Uint8Array([0, 27, 91, 65, 255, 128]);
    expect(Array.from(base64ToBytes(bytesToBase64(bytes)))).toEqual(Array.from(bytes));
    const big = new Uint8Array(100000).map((_, i) => i % 256);
    expect(base64ToBytes(bytesToBase64(big)).length).toBe(100000);
  });
  test("typed text goes as UTF-8", () => {
    expect(textToBase64("é\r")).toBe("w6kN");
    expect(new TextDecoder().decode(base64ToBytes("w6kN"))).toBe("é\r");
  });
});
