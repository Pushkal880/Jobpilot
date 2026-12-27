import { useState, type ReactNode } from "react";
import { useAppStore } from "../store/useAppStore";

export function AuthGate({ children }: { children: ReactNode }) {
  const authStatus = useAppStore((s) => s.authStatus);
  const isLoading = useAppStore((s) => s.isLoading);
  const error = useAppStore((s) => s.error);
  const signUp = useAppStore((s) => s.signUp);
  const unlock = useAppStore((s) => s.unlock);
  const importBackupAndUnlock = useAppStore((s) => s.importBackupAndUnlock);
  const lock = useAppStore((s) => s.lock);
  const clearError = useAppStore((s) => s.clearError);

  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [showRecoveryPrompt, setShowRecoveryPrompt] = useState(false);
  const [validationMessage, setValidationMessage] = useState<string | null>(null);
  const [showImportForm, setShowImportForm] = useState(false);
  const [backupPassphrase, setBackupPassphrase] = useState("");

  if (!authStatus) {
    return (
      <div className="flex h-screen items-center justify-center text-sm text-slate-500">
        Loading…
      </div>
    );
  }

  if (authStatus.state === "first_run" || authStatus.state === "sign_up") {
    return (
      <div className="flex h-screen items-center justify-center bg-slate-50">
        <div className="w-full max-w-sm rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
          <h1 className="mb-1 text-xl font-semibold text-slate-900">Create your JobPilot vault</h1>
          <p className="mb-4 text-sm text-slate-500">
            Choose a master passphrase. JobPilot never sees or stores it in the clear — write
            it down and keep it safe. Losing it without an encrypted recovery backup makes the
            vault unrecoverable.
          </p>
          <form
            className="space-y-3"
            onSubmit={async (e) => {
              e.preventDefault();
              clearError();
              setValidationMessage(null);
              if (passphrase.length < 8) {
                setValidationMessage("Passphrase must be at least 8 characters.");
                return;
              }
              if (passphrase !== confirmPassphrase) {
                setValidationMessage("Passphrases don't match.");
                return;
              }
              try {
                await signUp(passphrase);
                setShowRecoveryPrompt(true);
              } catch {
                // error is already surfaced via the store's `error` field.
              }
              setPassphrase("");
              setConfirmPassphrase("");
            }}
          >
            <input
              type="password"
              required
              minLength={8}
              placeholder="Master passphrase (min 8 characters)"
              value={passphrase}
              onChange={(e) => setPassphrase(e.currentTarget.value)}
              className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm focus:border-slate-500 focus:outline-none"
            />
            <input
              type="password"
              required
              placeholder="Confirm passphrase"
              value={confirmPassphrase}
              onChange={(e) => setConfirmPassphrase(e.currentTarget.value)}
              className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm focus:border-slate-500 focus:outline-none"
            />
            {validationMessage && <p className="text-xs text-red-600">{validationMessage}</p>}
            {error && <p className="text-xs text-red-600">{error}</p>}
            <button
              type="submit"
              disabled={isLoading}
              className="w-full rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-50"
            >
              {isLoading ? "Creating…" : "Create vault"}
            </button>
          </form>
          {showRecoveryPrompt && (
            <div className="mt-4 rounded-md bg-amber-50 p-3 text-xs text-amber-800">
              Go to the Vault tab and export an encrypted recovery backup now, before you add
              real credentials. Store the file somewhere safe outside this app (OneDrive, a USB
              drive, etc.).
            </div>
          )}
        </div>
      </div>
    );
  }

  if (authStatus.state === "locked") {
    return (
      <div className="flex h-screen items-center justify-center bg-slate-50">
        <div className="w-full max-w-sm rounded-xl border border-slate-200 bg-white p-6 shadow-sm">
          <h1 className="mb-1 text-xl font-semibold text-slate-900">JobPilot is locked</h1>
          <p className="mb-4 text-sm text-slate-500">Enter your master passphrase to unlock.</p>
          <form
            className="space-y-3"
            onSubmit={async (e) => {
              e.preventDefault();
              clearError();
              try {
                await unlock(passphrase);
              } catch {
                // error is already surfaced via the store's `error` field.
              }
              setPassphrase("");
            }}
          >
            <input
              type="password"
              required
              autoFocus
              placeholder="Master passphrase"
              value={passphrase}
              onChange={(e) => setPassphrase(e.currentTarget.value)}
              className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm focus:border-slate-500 focus:outline-none"
            />
            {error && <p className="text-xs text-red-600">{error}</p>}
            <button
              type="submit"
              disabled={isLoading}
              className="w-full rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800 disabled:opacity-50"
            >
              {isLoading ? "Unlocking…" : "Unlock"}
            </button>
          </form>

          <button
            type="button"
            onClick={() => {
              clearError();
              setShowImportForm((v) => !v);
            }}
            className="mt-3 w-full text-center text-xs text-slate-500 underline hover:text-slate-700"
          >
            {showImportForm ? "Cancel recovery import" : "Can't unlock? Restore from a .jpvault backup"}
          </button>

          {showImportForm && (
            <form
              className="mt-3 space-y-2 border-t border-slate-200 pt-3"
              onSubmit={async (e) => {
                e.preventDefault();
                clearError();
                try {
                  const { open } = await import("@tauri-apps/plugin-dialog");
                  const filePath = await open({
                    multiple: false,
                    filters: [{ name: "JobPilot Vault Backup", extensions: ["jpvault"] }],
                  });
                  if (!filePath || Array.isArray(filePath)) return;
                  await importBackupAndUnlock(filePath, backupPassphrase, passphrase);
                  setShowImportForm(false);
                } catch {
                  // error is already surfaced via the store's `error` field.
                }
                setBackupPassphrase("");
                setPassphrase("");
              }}
            >
              <p className="text-xs text-slate-500">
                Select your <code>.jpvault</code> file, then enter the backup passphrase you set
                when exporting it, and your master passphrase.
              </p>
              <input
                type="password"
                required
                placeholder="Backup file passphrase"
                value={backupPassphrase}
                onChange={(e) => setBackupPassphrase(e.currentTarget.value)}
                className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm focus:border-slate-500 focus:outline-none"
              />
              <input
                type="password"
                required
                placeholder="Master passphrase"
                value={passphrase}
                onChange={(e) => setPassphrase(e.currentTarget.value)}
                className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm focus:border-slate-500 focus:outline-none"
              />
              <button
                type="submit"
                disabled={isLoading}
                className="w-full rounded-md border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50"
              >
                {isLoading ? "Restoring…" : "Restore & Unlock"}
              </button>
            </form>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-screen flex-col">
      <div className="flex items-center justify-between border-b border-slate-200 bg-white px-4 py-2">
        <span className="flex items-center gap-2 text-sm font-medium text-emerald-700">
          <span className="h-2 w-2 rounded-full bg-emerald-500" aria-hidden />
          Unlocked
        </span>
        <button
          onClick={() => void lock()}
          className="rounded-md border border-slate-300 px-3 py-1 text-xs font-medium text-slate-700 hover:bg-slate-100"
        >
          Lock Now
        </button>
      </div>
      <div className="flex-1 overflow-auto">{children}</div>
    </div>
  );
}
