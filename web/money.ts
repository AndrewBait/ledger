/** Avoid rounding through a floating-point major-unit value, even at MAX_SAFE_INTEGER. */
export function money(minor: number, currency: string): string {
  if (!Number.isSafeInteger(minor)) throw Error("Unsafe minor-unit value");
  const value = BigInt(Math.abs(minor));
  return (
    (minor < 0 ? "−" : "") +
    currency +
    " " +
    (value / 100n).toLocaleString("en-US") +
    "." +
    (value % 100n).toString().padStart(2, "0")
  );
}

export function parseMinor(input: string, allowZero = false): number {
  const match = /^([0-9]+)(?:[.,]([0-9]{1,2}))?$/.exec(input);
  if (!match) throw Error("Enter an amount with up to two decimal places.");
  const minor = Number(match[1] + (match[2] ?? "").padEnd(2, "0"));
  if (!Number.isSafeInteger(minor))
    throw Error("Amount exceeds the supported range.");
  if (!allowZero && minor === 0) throw Error("Amount must be positive.");
  return minor;
}
