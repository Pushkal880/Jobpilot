import { create } from "zustand";
import { api, IpcError } from "../lib/ipc";
import type { AuthStatus, CandidateProfile } from "../types/ipc";

const IDLE_TIMEOUT_MS = 10 * 60 * 1000;

interface AppStore {
  authStatus: AuthStatus | null;
  profile: CandidateProfile | null;
  isLoading: boolean;
  error: string | null;

  refreshAuthStatus: () => Promise<void>;
  signUp: (passphrase: string) => Promise<void>;
  unlock: (passphrase: string) => Promise<void>;
  importBackupAndUnlock: (filePath: string, backupPassphrase: string, masterPassphrase: string) => Promise<void>;
  lock: () => Promise<void>;
  loadProfile: () => Promise<void>;
  saveProfile: (profile: CandidateProfile) => Promise<void>;
  clearError: () => void;
}

function describeError(e: unknown): string {
  if (e instanceof IpcError) {
    switch (e.code) {
      case "locked":
        return "The vault is locked.";
      case "invalid_input":
        return "That input isn't valid.";
      case "origin_blocked":
        return "That origin isn't an official, allowed domain.";
      case "crypto_failure":
        return "Incorrect passphrase, or the data is corrupted.";
    }
  }
  return "Something went wrong.";
}

export const useAppStore = create<AppStore>((set, get) => ({
  authStatus: null,
  profile: null,
  isLoading: false,
  error: null,

  refreshAuthStatus: async () => {
    try {
      const status = await api.authStatus();
      set({ authStatus: status });
    } catch (e) {
      set({ error: describeError(e) });
    }
  },

  signUp: async (passphrase) => {
    set({ isLoading: true, error: null });
    try {
      await api.authSignUp(passphrase);
      await get().refreshAuthStatus();
    } catch (e) {
      set({ error: describeError(e) });
      throw e;
    } finally {
      set({ isLoading: false });
    }
  },

  unlock: async (passphrase) => {
    set({ isLoading: true, error: null });
    try {
      await api.authUnlock(passphrase);
      await get().refreshAuthStatus();
    } catch (e) {
      set({ error: describeError(e) });
      throw e;
    } finally {
      set({ isLoading: false });
    }
  },

  importBackupAndUnlock: async (filePath, backupPassphrase, masterPassphrase) => {
    set({ isLoading: true, error: null });
    try {
      await api.vaultImportBackup(filePath, backupPassphrase);
      await api.authUnlock(masterPassphrase);
      await get().refreshAuthStatus();
    } catch (e) {
      set({ error: describeError(e) });
      throw e;
    } finally {
      set({ isLoading: false });
    }
  },

  lock: async () => {
    try {
      await api.authLock();
    } finally {
      // Drop any in-memory profile view the instant we lock, out of caution.
      set({ profile: null });
      await get().refreshAuthStatus();
    }
  },

  loadProfile: async () => {
    try {
      const profile = await api.profileGet();
      set({ profile });
    } catch (e) {
      set({ error: describeError(e) });
    }
  },

  saveProfile: async (profile) => {
    await api.profileSave(profile);
    set({ profile });
  },

  clearError: () => set({ error: null }),
}));

// --- Idle auto-lock watchdog ----------------------------------------------
// Mirrors the Rust session's 10-minute inactivity timeout on the UI side, so the
// frontend proactively calls auth_lock rather than waiting for a failed command.

let idleTimer: ReturnType<typeof setTimeout> | null = null;

function resetIdleTimer() {
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
  if (useAppStore.getState().authStatus?.state === "unlocked") {
    idleTimer = setTimeout(() => {
      void useAppStore.getState().lock();
    }, IDLE_TIMEOUT_MS);
  }
}

/** Call once at app startup; returns a cleanup function. */
export function installIdleAutoLockListener(): () => void {
  const activityEvents = ["mousedown", "keydown", "scroll", "touchstart"] as const;
  activityEvents.forEach((event) => window.addEventListener(event, resetIdleTimer));
  const unsubscribe = useAppStore.subscribe(resetIdleTimer);
  resetIdleTimer();

  return () => {
    activityEvents.forEach((event) => window.removeEventListener(event, resetIdleTimer));
    if (idleTimer) clearTimeout(idleTimer);
    unsubscribe();
  };
}
