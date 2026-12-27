import { useEffect, useState } from "react";
import { api, IpcError } from "../lib/ipc";
import type { CredentialMetadata } from "../types/ipc";

interface FormState {
  credentialId: string | null;
  companyName: string;
  canonicalTenantOrigin: string;
  allowedSsoOrigins: string;
  username: string;
  password: string;
}

const EMPTY_FORM: FormState = {
  credentialId: null,
  companyName: "",
  canonicalTenantOrigin: "",
  allowedSsoOrigins: "",
  username: "",
  password: "",
};

export function VaultManager() {
  const [credentials, setCredentials] = useState<CredentialMetadata[]>([]);
  const [form, setForm] = useState<FormState>(EMPTY_FORM);
  const [error, setError] = useState<string | null>(null);
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);
  const [backupPassphrase, setBackupPassphrase] = useState("");
  const [backupMessage, setBackupMessage] = useState<string | null>(null);

  async function refresh() {
    try {
      setCredentials(await api.vaultListMetadata());
    } catch (e) {
      setError(describeError(e));
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    try {
      await api.vaultUpsertCredential({
        credential_id: form.credentialId,
        company_name: form.companyName,
        canonical_tenant_origin: form.canonicalTenantOrigin,
        allowed_sso_origins: form.allowedSsoOrigins
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
        username: form.username,
        password: form.password,
      });
      // Always clear the password input after submission; it is never redisplayed.
      setForm(EMPTY_FORM);
      await refresh();
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function handleDelete(id: string) {
    setError(null);
    try {
      await api.vaultDeleteCredential(id);
      setPendingDeleteId(null);
      await refresh();
    } catch (e) {
      setError(describeError(e));
    }
  }

  async function handleImport() {
    setBackupMessage(null);
    setError(null);
    if (backupPassphrase.length === 0) {
      setError("Enter the backup file's passphrase first.");
      return;
    }
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const path = await open({
        multiple: false,
        filters: [{ name: "JobPilot Vault Backup", extensions: ["jpvault"] }],
      });
      if (typeof path === "string") {
        await api.vaultImportBackup(path, backupPassphrase);
        setBackupMessage("Recovery backup restored. Unlock with your original master passphrase.");
      }
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBackupPassphrase("");
    }
  }

  async function handleExport() {
    setBackupMessage(null);
    setError(null);
    if (backupPassphrase.length < 8) {
      setError("Backup passphrase must be at least 8 characters.");
      return;
    }
    try {
      const { save } = await import("@tauri-apps/plugin-dialog");
      const path = await save({
        defaultPath: "jobpilot-recovery.jpvault",
        filters: [{ name: "JobPilot Vault Backup", extensions: ["jpvault"] }],
      });
      if (path) {
        await api.vaultExportBackup(backupPassphrase, path);
        setBackupMessage("Recovery backup exported. Store it somewhere safe outside this app.");
      }
    } catch (e) {
      setError(describeError(e));
    } finally {
      setBackupPassphrase("");
    }
  }

  return (
    <div className="mx-auto max-w-3xl space-y-6 p-6">
      <section>
        <h2 className="mb-1 text-lg font-semibold text-slate-900">Workday credentials</h2>
        <p className="mb-4 text-sm text-slate-500">
          Stored passwords are never shown here again. Credentials are only ever usable while
          the vault is unlocked.
        </p>

        <form onSubmit={handleSubmit} className="space-y-2 rounded-lg border border-slate-200 p-4">
          <input
            required
            placeholder="Company name"
            value={form.companyName}
            onChange={(e) => setForm({ ...form, companyName: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
          <input
            required
            placeholder="Canonical tenant origin (https://company.myworkdayjobs.com/careers)"
            value={form.canonicalTenantOrigin}
            onChange={(e) => setForm({ ...form, canonicalTenantOrigin: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
          <input
            placeholder="Allowed SSO origins, comma-separated (https://company.workday.com/sso)"
            value={form.allowedSsoOrigins}
            onChange={(e) => setForm({ ...form, allowedSsoOrigins: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
          <input
            required
            placeholder="Username"
            value={form.username}
            onChange={(e) => setForm({ ...form, username: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
          <input
            required
            type="password"
            placeholder="Password"
            value={form.password}
            onChange={(e) => setForm({ ...form, password: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
          {error && <p className="text-xs text-red-600">{error}</p>}
          <button
            type="submit"
            className="rounded-md bg-slate-900 px-3 py-2 text-sm font-medium text-white hover:bg-slate-800"
          >
            Save credential
          </button>
        </form>

        <ul className="mt-4 space-y-2">
          {credentials.map((cred) => (
            <li
              key={cred.id}
              className="flex items-center justify-between rounded-lg border border-slate-200 px-3 py-2"
            >
              <div>
                <p className="text-sm font-medium text-slate-900">{cred.company_name}</p>
                <p className="text-xs text-slate-500">{cred.canonical_tenant_origin}</p>
                <p className="text-xs text-slate-400">last result: {cred.last_result}</p>
              </div>
              {pendingDeleteId === cred.id ? (
                <div className="flex items-center gap-2">
                  <span className="text-xs text-red-600">Delete this credential?</span>
                  <button
                    onClick={() => void handleDelete(cred.id)}
                    className="rounded-md bg-red-600 px-2 py-1 text-xs font-medium text-white hover:bg-red-700"
                  >
                    Confirm
                  </button>
                  <button
                    onClick={() => setPendingDeleteId(null)}
                    className="rounded-md border border-slate-300 px-2 py-1 text-xs text-slate-700"
                  >
                    Cancel
                  </button>
                </div>
              ) : (
                <button
                  onClick={() => setPendingDeleteId(cred.id)}
                  className="rounded-md border border-slate-300 px-2 py-1 text-xs text-slate-700 hover:bg-slate-100"
                >
                  Delete
                </button>
              )}
            </li>
          ))}
          {credentials.length === 0 && (
            <li className="text-sm text-slate-400">No credentials saved yet.</li>
          )}
        </ul>
      </section>

      <section className="rounded-lg border border-amber-200 bg-amber-50 p-4">
        <h2 className="mb-1 text-sm font-semibold text-amber-900">Recovery backup</h2>
        <p className="mb-3 text-xs text-amber-800">
          Losing your master passphrase without an encrypted recovery backup may make the
          vault permanently unrecoverable. Export one now and store it outside this app.
        </p>
        <div className="flex gap-2">
          <input
            type="password"
            placeholder="Backup file passphrase (min 8 characters)"
            value={backupPassphrase}
            onChange={(e) => setBackupPassphrase(e.currentTarget.value)}
            className="flex-1 rounded-md border border-amber-300 px-3 py-2 text-sm"
          />
          <button
            onClick={() => void handleExport()}
            className="rounded-md bg-amber-600 px-3 py-2 text-sm font-medium text-white hover:bg-amber-700"
          >
            Export backup
          </button>
          <button
            onClick={() => void handleImport()}
            className="rounded-md border border-amber-300 px-3 py-2 text-sm font-medium text-amber-800 hover:bg-amber-100"
          >
            Restore backup
          </button>
        </div>
        {backupMessage && <p className="mt-2 text-xs text-amber-800">{backupMessage}</p>}
      </section>
    </div>
  );
}

function describeError(e: unknown): string {
  if (e instanceof IpcError) {
    switch (e.code) {
      case "locked":
        return "The vault is locked.";
      case "origin_blocked":
        return "That origin isn't an official, allowed Workday domain.";
      case "invalid_input":
        return "That input isn't valid.";
      case "crypto_failure":
        return "Encryption failed, or the backup passphrase was wrong.";
    }
  }
  return "Something went wrong.";
}
