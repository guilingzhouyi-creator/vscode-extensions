/* Reproduce the ordered bucket-probe comparison in next-optimization-roadmap.md. */
'use strict';

const assert = require('node:assert/strict');

const X_PRIME = 73856093n;
const Y_PRIME = 19349663n;
const Z_PRIME = 83492791n;
const PERIOD = 32;
const LOW_MASK = BigInt(PERIOD - 1);
const Z_INVERSE = 7n;
const BOXES = 600;

let state = 281047n;

function next(bound) {
  state = (1664525n * state + 1013904223n) & 0xffffffffn;
  return Number(state >> 16n) % bound;
}

function gridKey(x, y, z) {
  return (BigInt(x) * X_PRIME) ^ (BigInt(y) * Y_PRIME) ^ (BigInt(z) * Z_PRIME);
}

function makeOccupiedKeys() {
  const aliased = gridKey(1, 1, 0);
  assert.equal(aliased, gridKey(-1, -1, 0));
  const occupied = new Set([aliased]);
  const extraKeys = next(50);
  for (let i = 0; i < extraKeys; i++) {
    occupied.add(gridKey(next(21) - 10, next(21) - 10, next(121) - 60));
  }
  return occupied;
}

function makeBox() {
  const minX = next(21) - 14;
  const minY = next(21) - 14;
  const minZ = next(121) - 100;
  return {
    minX,
    minY,
    minZ,
    maxX: minX + next(7),
    maxY: minY + next(7),
    maxZ: minZ + next(100),
  };
}

function scanRow(occupied, residues, xyKey, box, counts) {
  const baseline = [];
  const filtered = [];
  const firstResidue = BigInt(box.minZ) & LOW_MASK;
  const xyResidue = xyKey & LOW_MASK;
  const offsets = Array.from(residues, hashResidue =>
    Number(((hashResidue ^ xyResidue) * Z_INVERSE - firstResidue) & LOW_MASK),
  ).sort((a, b) => a - b);

  for (let z = box.minZ; z <= box.maxZ; z++) {
    counts.baselineProbes++;
    const key = xyKey ^ (BigInt(z) * Z_PRIME);
    if (occupied.has(key)) baseline.push(key);
  }
  for (let periodStart = box.minZ; periodStart <= box.maxZ; periodStart += PERIOD) {
    for (const offset of offsets) {
      const z = periodStart + offset;
      if (z > box.maxZ) break;
      counts.filteredProbes++;
      const key = xyKey ^ (BigInt(z) * Z_PRIME);
      if (occupied.has(key)) filtered.push(key);
    }
  }
  assert.deepEqual(filtered, baseline);
  counts.nonemptyVisits += baseline.length;
}

assert.equal((Z_PRIME * Z_INVERSE) & LOW_MASK, 1n);
const counts = { baselineProbes: 0, filteredProbes: 0, nonemptyVisits: 0 };
for (let round = 0; round < BOXES; round++) {
  const occupied = makeOccupiedKeys();
  const box = makeBox();
  const residues = new Set(Array.from(occupied, key => key & LOW_MASK));
  for (let x = box.minX; x <= box.maxX; x++) {
    for (let y = box.minY; y <= box.maxY; y++) {
      scanRow(occupied, residues, gridKey(x, y, 0), box, counts);
    }
  }
}
assert.deepEqual(counts, {
  baselineProbes: 479451,
  filteredProbes: 255661,
  nonemptyVisits: 317,
});
console.log(JSON.stringify({ boxes: BOXES, ...counts }));
