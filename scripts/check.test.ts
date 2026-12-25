import { expect, test } from "bun:test";
import { keysFor, reusable } from "./check";

const baseline = keysFor(new Map(), "stable");
const stages = Object.keys(baseline) as (keyof typeof baseline)[];

function affected(path: string) {
  const changed = keysFor(new Map([[path, "new content"]]), "stable");
  return stages.filter((stage) => baseline[stage] !== changed[stage]);
}

test("documentation and CI changes skip Rust tests", () => {
  expect(affected("README.md")).toEqual(["docs"]);
  expect(affected(".github/workflows/coverage.yml")).toEqual(["fast"]);
  expect(affected("bench_history.jsonl")).toEqual([]);
});

test("HTTP changes require coverage but leave CLI-only tests reusable", () => {
  for (const path of [
    "crates/cep-http/src/routes.rs",
    "tests/server_tests.rs",
  ]) {
    const changed = affected(path);
    expect(changed).toContain("coverage");
    expect(changed).not.toContain("cli");
    expect(changed).not.toContain("data");
  }
});

test("shared inputs invalidate both test configurations", () => {
  for (const path of [
    "src/main.rs",
    "crates/cep-core/src/lookup.rs",
    "tests/fixtures/new.tsv",
    "data/rows.zst",
    "data/rows.zst:mtime",
    "Cargo.lock",
  ]) {
    const changed = affected(path);
    expect(changed).toContain("cli");
    expect(changed).toContain("coverage");
  }
  expect(affected("data/rows.zst")).toContain("data");
  expect(affected("scripts/generate_bitmap.ts")).toEqual(["data"]);
  expect(affected("deny.toml")).toEqual(["security"]);
});

test("tool and orchestration changes invalidate all checks", () => {
  const updated = keysFor(new Map(), "new compiler");
  for (const stage of stages) {
    expect(updated[stage]).not.toBe(baseline[stage]);
  }
  expect(affected("mise.toml")).toEqual(stages);
  expect(affected("scripts/check.ts")).toEqual(stages);
});

test("reject missing, mismatched, expired and future results", () => {
  const current = { key: "a", passedAt: Date.now() };
  expect(reusable(current, "a", 60_000)).toBe(true);
  expect(reusable(undefined, "a")).toBe(false);
  expect(reusable(current, "b")).toBe(false);
  expect(
    reusable({ key: "a", passedAt: Date.now() - 60_000 }, "a", 60_000),
  ).toBe(false);
  expect(reusable({ key: "a", passedAt: Date.now() + 60_000 }, "a")).toBe(
    false,
  );
});
