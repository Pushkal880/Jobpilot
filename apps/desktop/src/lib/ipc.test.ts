import { describe, expect, it } from "vitest";
import { IpcError } from "./ipc";
import { isCoreErrorCode } from "../types/ipc";

describe("isCoreErrorCode", () => {
  it("accepts every known stable error code", () => {
    expect(isCoreErrorCode("invalid_input")).toBe(true);
    expect(isCoreErrorCode("origin_blocked")).toBe(true);
    expect(isCoreErrorCode("crypto_failure")).toBe(true);
    expect(isCoreErrorCode("locked")).toBe(true);
  });

  it("rejects anything else, including a generic JS error or undefined", () => {
    expect(isCoreErrorCode("some_other_string")).toBe(false);
    expect(isCoreErrorCode(new Error("boom"))).toBe(false);
    expect(isCoreErrorCode(undefined)).toBe(false);
  });
});

describe("IpcError", () => {
  it("carries the stable code and never a secret value", () => {
    const err = new IpcError("locked");
    expect(err.code).toBe("locked");
    expect(err.message).toBe("locked");
    expect(err).toBeInstanceOf(Error);
  });
});
