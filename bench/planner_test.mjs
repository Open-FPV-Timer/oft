#!/usr/bin/env node
// Checks the channel planner in web/timer.html (the block between "planner:begin" and
// "planner:end"), which has no page state and so runs here as it is.
//   node bench/planner_test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const src = readFileSync(new URL("../web/timer.html", import.meta.url), "utf8");
const block = src.slice(src.indexOf("// ---- planner:begin"), src.indexOf("// ---- planner:end"));
assert.ok(block.length > 1000, "planner block not found");
const P = new Function(block + "; return { planChannels, SYSTEMS, PLAN, surveyBatches, noiseAt, sampleStats, positions };")();
const names = (r) => r.picks.map((c) => c.name).join(" ");
const analog = (n) => Array(n).fill("analog");

// Up to four pilots fit on Raceband with nothing mixing onto anyone.
assert.equal(names(P.planChannels(analog(1))), "R1");
for (let n = 2; n <= 4; n++) {
  const r = P.planChannels(analog(n));
  assert.ok(r.picks.every((c) => c.raceband), `${n} pilots: ${names(r)}`);
  assert.equal(r.score, 100);
  assert.equal(r.mixes.length, 0);
  assert.equal(r.overlaps.length, 0);
}
assert.equal(names(P.planChannels(analog(4))), "R1 R3 R6 R8");

// Every plan: one channel each, in rising order, none overlapping, within the search budget's time.
for (let n = 1; n <= 8; n++) for (const prefer of ["prefer", "only", "any"]) {
  const t = performance.now(), r = P.planChannels(analog(n), { prefer });
  assert.ok(performance.now() - t < 2000, "too slow");
  assert.equal(r.picks.length, n);
  assert.equal(new Set(r.picks.map((c) => c.f)).size, n);
  assert.deepEqual(r.picks.map((c) => c.f), r.picks.map((c) => c.f).sort((a, b) => a - b));
  assert.equal(r.overlaps.length, 0, `${n} ${prefer}: ${names(r)}`);
  if (prefer === "only") assert.ok(r.picks.every((c) => c.raceband));
}
// From five pilots Raceband alone always has a mixing product on a pilot; leaving it does better.
for (let n = 5; n <= 8; n++) assert.ok(P.planChannels(analog(n)).score > P.planChannels(analog(n), { prefer: "only" }).score, `${n} pilots`);
assert.equal(names(P.planChannels(analog(8), { prefer: "only" })), "R1 R2 R3 R4 R5 R6 R7 R8");

// Each system only gets channels it has.
const mixed = P.planChannels(["analog", "analog", "hdzero", "hdzero", "walksnail", "dji"]);
for (const c of mixed.picks) assert.ok(P.SYSTEMS[c.sys].ch.some((x) => x.f === c.f), `${c.sys} on ${c.name}`);
assert.deepEqual(mixed.picks.map((c) => c.sys).sort(), ["analog", "analog", "dji", "hdzero", "hdzero", "walksnail"]);
assert.match(P.planChannels(Array(4).fill("dji")).error, /3 channels/);
assert.ok(P.planChannels([]).error);
assert.match(P.planChannels(analog(3), { range: [5700, 5760], prefer: "only" }).error, /1 channel /);
// A Node's tuning range limits the choice.
assert.ok(P.planChannels(analog(4), { range: [5700, 5900] }).picks.every((c) => c.f >= 5700 && c.f <= 5900));

// The survey covers every analog frequency once, eight neighbours at a time.
const batches = P.surveyBatches(null, 8), all = batches.flat();
assert.equal(all.length, 39);
assert.equal(new Set(all).size, 39);
assert.ok(batches.every((b) => b.length <= 8));
assert.deepEqual(all, [...all].sort((a, b) => a - b));
assert.ok(P.surveyBatches([5700, 5800], 4).flat().every((f) => f >= 5700 && f <= 5800));

// Noise: a quiet band costs nothing; a busy stretch (10 dB up, bursts to 20) is avoided.
const quiet = all.map((f) => ({ f, med: -60 + (f % 3) * 0.3, peak: -58 }));
assert.equal(names(P.planChannels(analog(4), { noise: quiet })), "R1 R3 R6 R8");
const busy = all.map((f) => ({ f, med: f >= 5745 && f <= 5825 ? -50 : -60, peak: f >= 5745 && f <= 5825 ? -40 : -58 }));
assert.equal(P.noiseAt(busy, 5658, 30), 0);
assert.ok(P.noiseAt(busy, 5806, 30) >= 10);
assert.equal(P.noiseAt(null, 5806, 30), null);
for (let n = 1; n <= 4; n++) assert.ok(P.planChannels(analog(n), { noise: busy }).picks.every((c) => c.noise <= P.PLAN.quiet), `${n} pilots in the noise`);
// Bursts alone count too: a steady level at the base, peaks 20 dB up.
const bursty = all.map((f) => ({ f, med: -60, peak: f >= 5790 && f <= 5820 ? -40 : -58 }));
assert.ok(P.noiseAt(bursty, 5806, 30) > P.PLAN.quiet);

assert.deepEqual(P.sampleStats([5, 1, 3, 2, 4]), { med: 3, peak: 5 });
assert.equal(P.positions([5658, 5695, 5732, 5769]), 2);
console.log("planner ok");
