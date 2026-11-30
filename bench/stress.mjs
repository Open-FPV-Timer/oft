#!/usr/bin/env node
// Load a Timer and report how it held up. Read-only: GETs, streams and TCP connects.
//
//   node bench/stress.mjs <host[:port]> [options]
//
//   --secs N        how long to run (default 60)
//   --streams N     stream clients at full rate, as race software holds one (default 0)
//   --pages N       Timer pages: a stream at decimate 5, the page fetched at the start and
//                   /info every 15 s, as web/timer.html does (default 0)
//   --old-pages     pages subscribe as the page did before it asked only for the seat on show
//   --churn R       extra short GETs per second, each on a new connection (default 0)
//   --hold N        idle connections held open, reopened when the Timer closes them (default 0)
//   --stall N       stream clients that subscribe and then stop reading (default 0)
//   --probe-ms N    the referee's period (default 1000)
//   --label TEXT    printed with the result
//   --json          print the result as one JSON line as well
//
// The referee is what the verdict rests on: every period it reads /config and /info, each
// on a new connection with a 3 s limit, and opens a bare TCP connection. Every stream is
// watched for drops, silences, missing samples and missing crossings.
import http from "node:http";
import net from "node:net";

const args = process.argv.slice(2);
const target = args.find((a) => !a.startsWith("--") && args[args.indexOf(a) - 1]?.startsWith("--") !== true) || args[0];
if (!target || target.startsWith("--")) { console.error("usage: stress.mjs <host[:port]> [--secs N] [--streams N] [--pages N] [--churn R] [--hold N] [--stall N]"); process.exit(2); }
const opt = (name, dflt) => { const i = args.indexOf("--" + name); return i < 0 ? dflt : Number(args[i + 1]); };
const flag = (name) => args.includes("--" + name);
const text = (name, dflt) => { const i = args.indexOf("--" + name); return i < 0 ? dflt : args[i + 1]; };
const [host, port = "7270"] = target.split(":");
const SECS = opt("secs", 60), STREAMS = opt("streams", 0), PAGES = opt("pages", 0), CHURN = opt("churn", 0), HOLD = opt("hold", 0), STALL = opt("stall", 0), PROBE_MS = opt("probe-ms", 1000);
const API = "/oft/v1", LIMIT_MS = 3000;
const now = () => performance.now();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let running = true;

// One GET on a new connection. Resolves to {ok, ms, kind, status, body}.
function get(path, limit = LIMIT_MS) {
  return new Promise((resolve) => {
    const t0 = now();
    let done = false, status = 0;
    const end = (kind, body) => { if (done) return; done = true; clearTimeout(timer); req.destroy(); resolve({ ok: kind === "ok", ms: now() - t0, kind, status, body }); };
    const req = http.get({ host, port, path, agent: false, headers: { Connection: "close" } }, (res) => {
      status = res.statusCode;
      const parts = [];
      res.on("data", (d) => parts.push(d));
      res.on("end", () => end(status === 200 ? "ok" : "http " + status, Buffer.concat(parts).toString()));
      res.on("error", (e) => end(kindOf(e, true)));
    });
    req.on("error", (e) => end(kindOf(e, status !== 0)));
    const timer = setTimeout(() => end(status ? "timeout after headers" : "timeout"), limit);
  });
}
const kindOf = (e, afterHeaders) => (e.code === "ECONNREFUSED" ? "refused" : e.code === "ECONNRESET" || e.code === "EPIPE" || /socket hang up|aborted/.test(e.message) ? (afterHeaders ? "reset after headers" : "reset") : e.code === "ETIMEDOUT" ? "timeout" : e.code || e.message);

function connect(limit = LIMIT_MS) {
  return new Promise((resolve) => {
    const t0 = now(), s = net.connect({ host, port: Number(port) });
    const end = (kind) => { clearTimeout(timer); s.destroy(); resolve({ ok: kind === "ok", ms: now() - t0, kind }); };
    s.once("connect", () => end("ok"));
    s.once("error", (e) => end(kindOf(e, false)));
    const timer = setTimeout(() => end("timeout"), limit);
  });
}

// ---- tallies
class Tally {
  constructor() { this.n = 0; this.failed = 0; this.kinds = {}; this.ms = []; }
  add(r) { this.n++; if (r.ok) this.ms.push(r.ms); else { this.failed++; this.kinds[r.kind] = (this.kinds[r.kind] || 0) + 1; } }
  pct(p) { if (!this.ms.length) return null; const s = [...this.ms].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(s.length * p))]; }
  summary() { return { n: this.n, failed: this.failed, kinds: this.kinds, p50_ms: round(this.pct(0.5)), p99_ms: round(this.pct(0.99)), max_ms: round(this.ms.length ? Math.max(...this.ms) : null) }; }
}
const round = (v) => (v == null ? null : Math.round(v));
const reads = new Tally(), connects = new Tally(), churn = new Tally(), pageLoads = new Tally();

// ---- stream clients
class Stream {
  constructor(name, sub) { Object.assign(this, { name, sub, drops: 0, refused: 0, messages: 0, samples: 0, lost: 0, crossings: 0, crossingsMissed: 0, maxGapMs: 0, statusMaxGapMs: 0, up: false, lastSeq: 0, next: {}, lastMsg: 0, lastStatus: 0, bootIds: new Set(), connectedMs: 0 }); this.open(); }
  open() {
    if (!running) return;
    const ws = (this.ws = new WebSocket(`ws://${host}:${port}${API}/stream`));
    let since = 0;
    ws.onopen = () => { this.up = true; since = now(); this.lastMsg = now(); this.lastStatus = 0; this.next = {}; ws.send(JSON.stringify({ type: "sub", ...this.sub, ...(this.sub.crossings ? { crossings: { since: this.lastSeq } } : {}) })); };
    ws.onmessage = (e) => {
      const t = now();
      this.messages++;
      this.maxGapMs = Math.max(this.maxGapMs, t - this.lastMsg);
      this.lastMsg = t;
      let m;
      try { m = JSON.parse(e.data); } catch { this.bad = (this.bad || 0) + 1; return; }
      if (m.type === "samples") {
        // Samples the Timer left out show as a jump in a seat's time.
        const want = this.next[m.seat];
        if (want != null && m.dt_us > 0) { const miss = Math.round((m.t0 - want) / m.dt_us); if (miss > 0) this.lost += miss; }
        this.next[m.seat] = m.t0 + m.p.length * m.dt_us;
        this.samples += m.p.length;
      } else if (m.type === "crossing") {
        if (this.lastSeq && m.seq > this.lastSeq + 1) this.crossingsMissed += m.seq - this.lastSeq - 1;
        if (m.seq > this.lastSeq) { this.lastSeq = m.seq; this.crossings++; }
      } else if (m.type === "status") {
        if (this.lastStatus) this.statusMaxGapMs = Math.max(this.statusMaxGapMs, t - this.lastStatus);
        this.lastStatus = t;
      } else if (m.type === "hello") { if (m.boot_id) this.bootIds.add(m.boot_id); }
    };
    ws.onclose = (e) => {
      if (this.up) { this.connectedMs += now() - since; if (running) this.drops++; } else if (running) this.refused++;
      if (e.code === 1013) this.full = (this.full || 0) + 1;
      this.up = false;
      if (running) setTimeout(() => this.open(), 1000);
    };
    ws.onerror = () => {};
  }
  summary() { return { name: this.name, drops: this.drops, refused: this.refused, full: this.full || 0, messages: this.messages, samples: this.samples, lost_samples: this.lost, crossings: this.crossings, crossings_missed: this.crossingsMissed, max_silence_ms: round(this.maxGapMs), status_max_gap_ms: round(this.statusMaxGapMs), connected_pct: Math.round((100 * (this.connectedMs + (this.up ? now() - this.sinceOpen || 0 : 0))) / (SECS * 1000)) }; }
}

// ---- load
async function refereeLoop() {
  while (running) {
    const t = now();
    const [a, b, c] = await Promise.all([get(API + "/config"), get(API + "/info"), connect()]);
    reads.add(a); reads.add(b); connects.add(c);
    await sleep(Math.max(0, PROBE_MS - (now() - t)));
  }
}
async function churnLoop() {
  const paths = ["/status", "/config", "/info", "/time", "/crossings?since=0"];
  let k = 0;
  while (running) {
    get(API + paths[k++ % paths.length]).then((r) => churn.add(r));
    await sleep(1000 / CHURN);
  }
}
async function pageLoop() {
  // What a browser does with the page: fetch it, then /info and /config, and /info again every 15 s.
  pageLoads.add(await get("/", 10000));
  while (running) {
    churn.add(await get(API + "/info")); churn.add(await get(API + "/config"));
    for (let k = 0; k < 150 && running; k++) await sleep(100);
  }
}
function holdOne(stats) {
  if (!running) return;
  const s = net.connect({ host, port: Number(port) });
  const t0 = now();
  s.once("connect", () => { stats.opened++; });
  s.once("error", (e) => { stats.errors[kindOf(e, false)] = (stats.errors[kindOf(e, false)] || 0) + 1; });
  s.once("close", () => { stats.closed++; stats.heldMs.push(now() - t0); if (running) setTimeout(() => holdOne(stats), 200); });
  stats.socks.add(s);
}
function stallOne(stats) {
  // Upgrade by hand, subscribe to everything, then never read: the Timer's sends back up.
  const s = net.connect({ host, port: Number(port) });
  s.once("connect", () => {
    s.write(`GET ${API}/stream HTTP/1.1\r\nHost: ${host}:${port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n`);
    setTimeout(() => {
      const body = Buffer.from(JSON.stringify({ type: "sub", crossings: {}, samples: { seats: "all", decimate: 1 }, status: true }));
      const mask = Buffer.from([1, 2, 3, 4]), frame = Buffer.alloc(body.length + 8);
      frame[0] = 0x81; frame[1] = 0x80 | 126; frame.writeUInt16BE(body.length, 2); mask.copy(frame, 4);
      for (let i = 0; i < body.length; i++) frame[8 + i] = body[i] ^ mask[i % 4];
      s.write(frame);
      s.pause();
      stats.stalled++;
    }, 300);
  });
  s.once("error", () => {});
  s.once("close", () => { stats.closed++; });
  stats.socks.add(s);
}

// ---- run
const before = await get(API + "/status");
const info = await get(API + "/info");
if (!before.ok || !info.ok) { console.error(`Timer not answering at ${host}:${port}: ${before.kind}`); process.exit(1); }
const st0 = JSON.parse(before.body), inf = JSON.parse(info.body);
const streams = [];
for (let i = 0; i < STREAMS; i++) streams.push(new Stream(`stream${i + 1}`, { crossings: {}, samples: { seats: "all", decimate: 1 }, status: true }));
for (let i = 0; i < PAGES; i++) {
  const seat = (inf.seats[0] || {}).seat ?? 0;
  streams.push(new Stream(`page${i + 1}`, { crossings: {}, samples: flag("old-pages") ? { seats: "all", decimate: 5 } : { seats: [seat], decimate: 5 }, status: true }));
  pageLoop();
}
const hold = { opened: 0, closed: 0, errors: {}, heldMs: [], socks: new Set() }, stall = { stalled: 0, closed: 0, socks: new Set() };
for (let i = 0; i < HOLD; i++) holdOne(hold);
for (let i = 0; i < STALL; i++) stallOne(stall);
await sleep(500);
refereeLoop();
if (CHURN > 0) churnLoop();
await sleep(SECS * 1000);
running = false;
for (const s of streams) { if (s.up) s.connectedMs += 0; try { s.ws.close(); } catch { /* gone */ } }
for (const s of [...hold.socks, ...stall.socks]) s.destroy();
await sleep(1500);

// The Timer's own account, read once the load is off (a few tries: it may need a moment).
let after = null;
for (let k = 0; k < 10 && !(after && after.ok); k++) { after = await get(API + "/status"); if (!after.ok) await sleep(1000); }
const st1 = after.ok ? JSON.parse(after.body) : null;
const info1 = await get(API + "/info");
const boot1 = info1.ok ? JSON.parse(info1.body).boot_id : null;
const link = (st) => st.link || {};
const delta = (k) => (st1 ? (link(st1)[k] ?? 0) - (link(st0)[k] ?? 0) : null);
const result = {
  label: text("label", ""), host, fw: inf.fw, secs: SECS, load: { streams: STREAMS, pages: PAGES, churn_per_s: CHURN, hold: HOLD, stall: STALL },
  seats: inf.seats.length, other_clients: st0.clients,
  reads: reads.summary(), connects: connects.summary(), churn: churn.summary(), page_loads: pageLoads.summary(),
  streams: streams.map((s) => s.summary()),
  hold: HOLD ? { opened: hold.opened, closed_by_timer: hold.closed, errors: hold.errors, held_s: round(hold.heldMs.reduce((a, b) => a + b, 0) / Math.max(1, hold.heldMs.length) / 100) / 10 } : undefined,
  timer: st1 ? { restarted: boot1 !== inf.boot_id, recovered: after.ok, gap_samples: delta("gap_samples"), crc_errors: delta("crc_errors"), uart_errors: delta("uart_errors"), node_overruns: delta("node_overruns"), clock_err_us: st1.clock_err_us, clients_left: st1.clients, problems: st1.problems, load: st1.load ?? undefined } : { recovered: false },
};
const pct = (t) => (t.n ? `${t.failed}/${t.n} (${((100 * t.failed) / t.n).toFixed(1)}%)` : "-");
const kinds = (t) => Object.entries(t.kinds).map(([k, v]) => `${v} ${k}`).join(", ") || "none";
console.log(`\n== ${result.label || "run"}: ${host} fw ${inf.fw}, ${SECS} s, ${STREAMS} streams, ${PAGES} pages, churn ${CHURN}/s, hold ${HOLD}, stall ${STALL}; ${st0.clients} other stream client(s) connected`);
console.log(`reads failed     ${pct(reads)}  [${kinds(reads)}]  p50 ${result.reads.p50_ms} ms, p99 ${result.reads.p99_ms} ms, max ${result.reads.max_ms} ms`);
console.log(`connects failed  ${pct(connects)}  [${kinds(connects)}]  max ${result.connects.max_ms} ms`);
if (churn.n) console.log(`churn failed     ${pct(churn)}  [${kinds(churn)}]  p99 ${result.churn.p99_ms} ms`);
if (pageLoads.n) console.log(`page loads       ${pct(pageLoads)}  [${kinds(pageLoads)}]  max ${result.page_loads.max_ms} ms`);
for (const s of result.streams) console.log(`${s.name.padEnd(8)} drops ${s.drops}, refused ${s.refused}${s.full ? ` (${s.full} "too many streams")` : ""}, longest silence ${s.max_silence_ms} ms, status gap ${s.status_max_gap_ms} ms, samples ${s.samples} (+${s.lost_samples} left out), crossings ${s.crossings} (${s.crossings_missed} missed)`);
if (HOLD) console.log(`held             ${hold.opened} opened, ${hold.closed} closed by the Timer after about ${result.hold.held_s} s, errors ${JSON.stringify(hold.errors)}`);
console.log(st1 ? `timer            ${result.timer.restarted ? "RESTARTED" : "stayed up"}, Node samples missing +${result.timer.gap_samples}, crc +${result.timer.crc_errors}, uart +${result.timer.uart_errors}, Node drops +${result.timer.node_overruns}, clock ${Number(st1.clock_err_us).toFixed(1)} us, stream clients left ${st1.clients}` : "timer            NOT ANSWERING after the run");
if (st1 && st1.load) console.log(`gauges           ${JSON.stringify(st1.load)}`);
if (flag("json")) console.log(JSON.stringify(result));
process.exit(0);
