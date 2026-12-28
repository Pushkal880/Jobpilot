import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/ipc";
import type { CompanionStatus } from "../types/ipc";

interface Props {
  showPanel: boolean;
}

export function CompanionManager({ showPanel }: Props) {
  const [status, setStatus] = useState<CompanionStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [extIdInput, setExtIdInput] = useState("");
  const [showApprovalModal, setShowApprovalModal] = useState(false);
  const prevPending = useRef(false);

  const refresh = useCallback(async () => {
    try {
      const s = await api.companionStatus();
      setStatus(s);
      if (s.pending_confirmation && !prevPending.current) {
        setShowApprovalModal(true);
      }
      if (!s.pending_confirmation) {
        setShowApprovalModal(false);
      }
      prevPending.current = s.pending_confirmation;
    } catch {
      // silent — status unavailable
    }
  }, []);

  useEffect(() => {
    void refresh();
    const id = setInterval(() => void refresh(), 750);
    return () => clearInterval(id);
  }, [refresh]);

  const handleSetExtensionId = async () => {
    setError(null);
    try {
      await api.companionSetExtensionId(extIdInput.trim().toLowerCase());
      setExtIdInput("");
      await refresh();
    } catch {
      setError("Invalid extension ID. Must be exactly 32 lowercase letters from chrome://extensions.");
    }
  };

  const handleApprove = async () => {
    setError(null);
    try {
      await api.companionConfirmConnection();
      setShowApprovalModal(false);
      await refresh();
    } catch {
      setError("Failed to approve connection.");
    }
  };

  const handleReject = async () => {
    setError(null);
    try {
      await api.companionDisconnect();
      setShowApprovalModal(false);
      await refresh();
    } catch {
      setError("Failed to reject connection.");
    }
  };

  const handleDisconnect = async () => {
    setError(null);
    try {
      await api.companionDisconnect();
      await refresh();
    } catch {
      setError("Failed to disconnect.");
    }
  };

  // Approval modal appears even when the Companion tab is not active
  const approvalModal = showApprovalModal && (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40">
      <div className="w-full max-w-sm rounded-lg bg-white p-6 shadow-xl">
        <h3 className="text-lg font-semibold text-slate-900">
          Approve Chrome Companion?
        </h3>
        <p className="mt-2 text-sm text-slate-600">
          A Chrome extension is requesting access to JobPilot. This will allow
          read-only form scanning and individually approved field filling on
          supported ATS pages.
        </p>
        {status?.extension_id && (
          <p className="mt-2 text-xs font-mono text-slate-500">
            Extension ID: {status.extension_id}
          </p>
        )}
        <div className="mt-4 flex gap-3">
          <button
            onClick={handleApprove}
            className="flex-1 rounded bg-emerald-600 px-3 py-2 text-sm font-medium text-white hover:bg-emerald-700"
          >
            Approve
          </button>
          <button
            onClick={handleReject}
            className="flex-1 rounded bg-red-100 px-3 py-2 text-sm font-medium text-red-700 hover:bg-red-200"
          >
            Reject
          </button>
        </div>
      </div>
    </div>
  );

  if (!showPanel) return <>{approvalModal}</>;

  return (
    <>
      {approvalModal}
      <div className="mx-auto max-w-lg space-y-6">
        <h2 className="text-xl font-bold text-slate-900">Chrome Companion</h2>

        {error && (
          <div className="rounded bg-red-50 px-3 py-2 text-sm text-red-700">
            {error}
          </div>
        )}

        {/* Status */}
        <div className="rounded-lg border border-slate-200 bg-white p-4 space-y-2">
          <div className="flex items-center justify-between">
            <span className="text-sm font-medium text-slate-700">Status</span>
            <span
              className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium ${
                status?.connected
                  ? "bg-emerald-100 text-emerald-700"
                  : status?.pending_confirmation
                    ? "bg-amber-100 text-amber-700"
                    : "bg-slate-100 text-slate-600"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  status?.connected
                    ? "bg-emerald-500"
                    : status?.pending_confirmation
                      ? "bg-amber-500"
                      : "bg-slate-400"
                }`}
              />
              {status?.connected
                ? "Connected"
                : status?.pending_confirmation
                  ? "Awaiting Approval"
                  : "Disconnected"}
            </span>
          </div>

          {status?.extension_id && (
            <div className="flex items-center justify-between">
              <span className="text-sm text-slate-500">Extension ID</span>
              <span className="text-xs font-mono text-slate-500">
                {status.extension_id}
              </span>
            </div>
          )}

          {status?.connected && (
            <button
              onClick={handleDisconnect}
              className="mt-2 w-full rounded bg-red-100 px-3 py-2 text-sm font-medium text-red-700 hover:bg-red-200"
            >
              Disconnect Companion
            </button>
          )}
        </div>

        {/* Extension ID configuration */}
        {!status?.configured && (
          <div className="rounded-lg border border-slate-200 bg-white p-4 space-y-3">
            <h3 className="text-sm font-medium text-slate-700">
              Configure Extension ID
            </h3>
            <p className="text-xs text-slate-500">
              Copy the 32-character Extension ID from{" "}
              <span className="font-mono">chrome://extensions</span> (Developer Mode must
              be enabled).
            </p>
            <div className="flex gap-2">
              <input
                type="text"
                value={extIdInput}
                onChange={(e) => setExtIdInput(e.target.value)}
                placeholder="abcdefghijklmnop..."
                maxLength={32}
                className="flex-1 rounded border border-slate-300 px-3 py-1.5 text-sm font-mono focus:border-slate-500 focus:outline-none"
              />
              <button
                onClick={handleSetExtensionId}
                disabled={extIdInput.trim().length !== 32}
                className="rounded bg-slate-800 px-3 py-1.5 text-sm font-medium text-white hover:bg-slate-900 disabled:opacity-40"
              >
                Save
              </button>
            </div>
          </div>
        )}

        {/* Instructions */}
        <div className="rounded-lg border border-slate-200 bg-white p-4 space-y-2">
          <h3 className="text-sm font-medium text-slate-700">Setup Steps</h3>
          <ol className="list-decimal list-inside space-y-1 text-xs text-slate-500">
            <li>Load the companion extension from <span className="font-mono">apps/companion-extension/.output/chrome-mv3</span></li>
            <li>Copy the Extension ID and paste it above</li>
            <li>Register the native messaging host using <span className="font-mono">register-native-host.ps1</span></li>
            <li>Click the extension toolbar icon in Chrome and press Connect</li>
            <li>Approve the connection here when prompted</li>
          </ol>
        </div>
      </div>
    </>
  );
}
