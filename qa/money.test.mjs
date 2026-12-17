import { test } from "node:test";
import assert from "node:assert/strict";
import { money, parseMinor } from "../web/money.ts";
test("dot and comma decimal separators map to exact minor units", () => {
  assert.equal(parseMinor("10.5"), 1050);
  assert.equal(parseMinor("000.01"), 1);
  assert.equal(parseMinor("12,34"), 1234);
  assert.equal(parseMinor("0", true), 0);
  assert.equal(parseMinor("90071992547409.91"), Number.MAX_SAFE_INTEGER);
});
test("invalid amounts and unsafe numeric coercions are rejected", () => {
  for (const value of [
    "",
    "0",
    "-1",
    "0.00",
    "1.234",
    "1,000.00",
    "1e2",
    "123.",
    "90071992547409.92",
  ]) {
    assert.throws(() => parseMinor(value));
  }
});
test("wallets and statements share exact cents, including large values", () => {
  assert.equal(
    money(Number.MAX_SAFE_INTEGER, "BRL"),
    "BRL 90,071,992,547,409.91",
  );
  assert.equal(money(-1, "USD"), "−USD 0.01");
  assert.equal(money(0, "EUR"), "EUR 0.00");
});
