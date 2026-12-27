import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../lib/ipc", () => {
  class IpcError extends Error {
    code: string;
    constructor(code: string) {
      super(code);
      this.code = code;
    }
  }
  return {
    IpcError,
    api: {
      authStatus: vi.fn(),
      authSignUp: vi.fn(),
      authUnlock: vi.fn(),
      authLock: vi.fn(),
      profileGet: vi.fn(),
      profileSave: vi.fn(),
    },
  };
});

import { api } from "../lib/ipc";
import { useAppStore } from "./useAppStore";

function resetStore() {
  useAppStore.setState({ authStatus: null, profile: null, isLoading: false, error: null });
}

describe("useAppStore", () => {
  beforeEach(() => {
    resetStore();
    vi.clearAllMocks();
  });

  it("refreshAuthStatus populates authStatus from the IPC call", async () => {
    vi.mocked(api.authStatus).mockResolvedValue({ state: "locked", has_user: true });
    await useAppStore.getState().refreshAuthStatus();
    expect(useAppStore.getState().authStatus).toEqual({ state: "locked", has_user: true });
  });

  it("signUp calls auth_sign_up then refreshes status, and surfaces no error on success", async () => {
    vi.mocked(api.authSignUp).mockResolvedValue(undefined);
    vi.mocked(api.authStatus).mockResolvedValue({ state: "unlocked", has_user: true });

    await useAppStore.getState().signUp("correct horse battery staple");

    expect(api.authSignUp).toHaveBeenCalledWith("correct horse battery staple");
    expect(useAppStore.getState().authStatus?.state).toBe("unlocked");
    expect(useAppStore.getState().error).toBeNull();
    expect(useAppStore.getState().isLoading).toBe(false);
  });

  it("lock clears any in-memory profile and refreshes status", async () => {
    useAppStore.setState({ profile: { id: "x" } as never });
    vi.mocked(api.authLock).mockResolvedValue(undefined);
    vi.mocked(api.authStatus).mockResolvedValue({ state: "locked", has_user: true });

    await useAppStore.getState().lock();

    expect(useAppStore.getState().profile).toBeNull();
    expect(useAppStore.getState().authStatus?.state).toBe("locked");
  });

  it("unlock surfaces a human-readable error and rethrows on failure", async () => {
    const { IpcError } = await import("../lib/ipc");
    vi.mocked(api.authUnlock).mockRejectedValue(new IpcError("crypto_failure"));

    await expect(useAppStore.getState().unlock("wrong")).rejects.toThrow();
    expect(useAppStore.getState().error).toMatch(/incorrect passphrase/i);
    expect(useAppStore.getState().isLoading).toBe(false);
  });

  it("clearError resets the error field", () => {
    useAppStore.setState({ error: "boom" });
    useAppStore.getState().clearError();
    expect(useAppStore.getState().error).toBeNull();
  });
});
