import { describe, it } from "node:test";
import assert from "node:assert/strict";

import {
  clampIdx,
  formatLabel,
  niceMax,
  sliceLabels,
  sliceSeries,
  tickIndices,
} from "../src/components/charts/chart-utils.ts";

describe("chart-utils", () => {
  it("niceMax rounds up to 1/2/5/10 steps", () => {
    assert.deepEqual(niceMax(0), 1);
    assert.deepEqual(niceMax(7), 10);
    assert.deepEqual(niceMax(13), 20);
    assert.deepEqual(niceMax(42), 50);
  });

  it("clampIdx keeps index within range", () => {
    assert.deepEqual(clampIdx(-3, 5), 0);
    assert.deepEqual(clampIdx(9, 5), 4);
  });

  it("slices labels and series by zoom range", () => {
    const zoom = { start: 1, end: 2 };
    assert.deepEqual(sliceLabels(["a", "b", "c", "d"], zoom), ["b", "c"]);
    assert.deepEqual(sliceSeries([{ values: [1, 2, 3, 4] }], zoom)[0].values, [2, 3]);
    assert.deepEqual(sliceLabels(["a"], null), ["a"]);
  });

  it("formats ISO dates to MM-DD", () => {
    assert.deepEqual(formatLabel("2026-12-31"), "12-31");
    assert.deepEqual(formatLabel(""), "—");
  });

  it("tickIndices includes last index", () => {
    assert.deepEqual(tickIndices(3, 3, 6), [0, 1, 2]);
    assert.deepEqual(tickIndices(1, 0, 6), []);
    const t = tickIndices(30, 30, 6);
    assert.deepEqual(t[0], 0);
    assert.deepEqual(t[t.length - 1], 29);
  });
});
