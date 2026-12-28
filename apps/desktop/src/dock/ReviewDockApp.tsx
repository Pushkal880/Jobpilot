import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/ipc";
import type {
  AnswerBankItem,
  ApplicationStatus,
  CandidateProfile,
  CompanionStatus,
  DockSessionInfo,
  DocumentRef,
  Experience,
  Project,
  ScanResult,
} from "../types/ipc";
import { APPLICATION_STATUSES, parseCompanionMessage } from "../types/ipc";
import { DetectedFieldsPanel, type FieldEntry, type FieldTransactionState } from "./DetectedFieldsPanel";

async function copyToClipboard(value: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    return false;
  }
}

function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      onClick={async () => {
        const ok = await copyToClipboard(value);
        if (ok) {
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        }
      }}
      className="shrink-0 rounded border border-slate-300 bg-white px-2 py-0.5 text-xs text-slate-700 hover:bg-slate-50"
      title={`Copy ${label}`}
    >
      {copied ? "Copied!" : "Copy"}
    </button>
  );
}

function FieldRow({ label, value }: { label: string; value: string }) {
  if (!value) return null;
  return (
    <div className="flex items-start justify-between gap-2 border-b border-slate-100 py-1.5 last:border-b-0">
      <div className="min-w-0 flex-1">
        <div className="text-[11px] font-medium uppercase tracking-wide text-slate-400">{label}</div>
        <div className="truncate text-sm text-slate-800" title={value}>
          {value}
        </div>
      </div>
      <CopyButton value={value} label={label} />
    </div>
  );
}

type ScanState = "idle" | "scanning" | "success" | "empty" | "unsupported" | "error";

export function ReviewDockApp() {
  const [session, setSession] = useState<DockSessionInfo | null>(null);
  const [profile, setProfile] = useState<CandidateProfile | null>(null);
  const [hostConfirmed, setHostConfirmed] = useState(false);
  const [loading, setLoading] = useState(true);
  const [companion, setCompanion] = useState<CompanionStatus | null>(null);

  // Scan state
  const [scanState, setScanState] = useState<ScanState>("idle");
  const [scanError, setScanError] = useState<string | null>(null);
  const [scanResult, setScanResult] = useState<ScanResult | null>(null);
  const [fieldEntries, setFieldEntries] = useState<FieldEntry[]>([]);
  const activeScanRequestId = useRef<string | null>(null);
  const activeSessionId = useRef<string | null>(null);

  // Receive loop control
  const pollingRef = useRef(false);
  const mountedRef = useRef(true);

  async function refresh() {
    try {
      const [s, p, c] = await Promise.all([
        api.dockGetSession(),
        api.profileGet(),
        api.companionStatus(),
      ]);
      setSession(s);
      setProfile(p);
      setCompanion(c);

      // Detect session changes — invalidate scan state
      const newSessionId = s?.application_id ?? null;
      if (activeSessionId.current && activeSessionId.current !== newSessionId) {
        invalidateAllLocal();
      }
      activeSessionId.current = newSessionId;

      // Detect companion disconnect — invalidate
      if (!c.connected && scanState !== "idle") {
        invalidateAllLocal();
      }
    } finally {
      setLoading(false);
    }
  }

  function invalidateAllLocal() {
    setScanState("idle");
    setScanError(null);
    setScanResult(null);
    setFieldEntries([]);
    activeScanRequestId.current = null;
  }

  useEffect(() => {
    mountedRef.current = true;
    void refresh();
    const interval = setInterval(() => void refresh(), 3000);
    return () => {
      mountedRef.current = false;
      clearInterval(interval);
    };
  }, []);

  // --- Inbound message receive loop ---
  const startPolling = useCallback(() => {
    if (pollingRef.current) return;
    pollingRef.current = true;

    async function poll() {
      while (pollingRef.current && mountedRef.current) {
        try {
          const raw = await api.companionReceiveMessage();
          if (!mountedRef.current) break;
          if (raw) {
            inboundHandlerRef.current(raw);
            continue;
          }
        } catch {
          // IPC error — back off
        }
        await new Promise((r) => setTimeout(r, 250));
      }
    }

    void poll();
  }, []);

  const stopPolling = useCallback(() => {
    pollingRef.current = false;
  }, []);

  // Start/stop polling based on session and companion state
  useEffect(() => {
    const shouldPoll = !!session && !!companion?.connected;
    if (shouldPoll) {
      startPolling();
    } else {
      stopPolling();
    }
    return () => stopPolling();
  }, [session?.application_id, companion?.connected, startPolling, stopPolling]);

  function handleInboundMessage(raw: string) {
    const msg = parseCompanionMessage(raw);
    if (!msg) return;

    if (msg.kind === "scan_result") {
      // Reject stale scan results
      if (activeScanRequestId.current && msg.scan_request_id !== activeScanRequestId.current) {
        return;
      }
      setScanResult(msg);
      const entries: FieldEntry[] = msg.fields.map((f) => ({
        field: f,
        txState: "detected" as FieldTransactionState,
        proposedValue: "",
        writeError: null,
        revertError: null,
        finalValue: null,
      }));
      setFieldEntries(entries);
      setScanState(msg.fields.length > 0 ? "success" : "empty");
      setScanError(null);
    } else if (msg.kind === "field_write_result") {
      setFieldEntries((prev) =>
        prev.map((e) => {
          if (e.field.stable_id !== msg.stable_id) return e;
          if (msg.success) {
            return { ...e, txState: "written", finalValue: msg.final_value, writeError: null };
          }
          return { ...e, txState: "write_failed", writeError: msg.error ?? "unknown error" };
        }),
      );
    } else if (msg.kind === "field_revert_result") {
      setFieldEntries((prev) =>
        prev.map((e) => {
          if (e.field.stable_id !== msg.stable_id) return e;
          if (msg.success) {
            return { ...e, txState: "reverted", revertError: null };
          }
          return { ...e, revertError: msg.error ?? "unknown error" };
        }),
      );
    }
  }

  const scanStateRef = useRef<ScanState>("idle");
  scanStateRef.current = scanState;

  // --- Scan action ---
  async function handleScan() {
    if (!session || !companion?.connected || !hostConfirmed) return;
    setScanState("scanning");
    setScanError(null);
    setFieldEntries([]);
    setScanResult(null);
    activeScanRequestId.current = null;

    try {
      await api.companionSendCommand(JSON.stringify({ kind: "request_scan" }));
      setTimeout(() => {
        if (scanStateRef.current === "scanning") {
          setScanState("error");
          setScanError("Scan timed out — no response from browser. Check the extension connection.");
        }
      }, 15000);
    } catch {
      setScanState("error");
      setScanError("Failed to send scan request. Check companion connection.");
    }
  }

  function handleInboundMessageWrapped(raw: string) {
    const msg = parseCompanionMessage(raw);
    if (!msg) return;
    if (msg.kind === "scan_result" && scanStateRef.current === "scanning") {
      activeScanRequestId.current = msg.scan_request_id;
    }
    handleInboundMessage(raw);
  }

  const inboundHandlerRef = useRef(handleInboundMessageWrapped);
  inboundHandlerRef.current = handleInboundMessageWrapped;

  // --- Field actions ---
  async function handleApprove(stableId: string, proposedValue: string) {
    if (!session || !companion?.connected || !scanResult) return;

    setFieldEntries((prev) =>
      prev.map((e) =>
        e.field.stable_id === stableId ? { ...e, txState: "writing" } : e,
      ),
    );

    try {
      await api.companionSendCommand(
        JSON.stringify({
          kind: "approve_field",
          stable_id: stableId,
          proposed_value: proposedValue,
        }),
      );
    } catch {
      setFieldEntries((prev) =>
        prev.map((e) =>
          e.field.stable_id === stableId
            ? { ...e, txState: "write_failed", writeError: "Failed to send command" }
            : e,
        ),
      );
    }
  }

  async function handleRevert(stableId: string) {
    if (!session || !companion?.connected) return;

    setFieldEntries((prev) =>
      prev.map((e) =>
        e.field.stable_id === stableId ? { ...e, txState: "reverting" } : e,
      ),
    );

    try {
      await api.companionSendCommand(
        JSON.stringify({
          kind: "revert_field",
          stable_id: stableId,
        }),
      );
    } catch {
      setFieldEntries((prev) =>
        prev.map((e) =>
          e.field.stable_id === stableId
            ? { ...e, revertError: "Failed to send revert command" }
            : e,
        ),
      );
    }
  }

  function handleSkip(stableId: string) {
    setFieldEntries((prev) =>
      prev.map((e) =>
        e.field.stable_id === stableId ? { ...e, txState: "skipped" } : e,
      ),
    );
  }

  function handleProposalChange(stableId: string, value: string) {
    setFieldEntries((prev) =>
      prev.map((e) =>
        e.field.stable_id === stableId
          ? { ...e, proposedValue: value, txState: value.trim() ? "proposal_ready" : "detected" }
          : e,
      ),
    );
  }

  async function handleStopLock() {
    invalidateAllLocal();
    await api.globalAbortSession();
    setSession(null);
  }

  async function handleStatusChange(newStatus: ApplicationStatus) {
    await api.dockUpdateApplicationStatus(session!.application_id, newStatus);
    await refresh();
  }

  async function handleOpenResume() {
    if (!resumeVariant) return;
    try {
      const { openPath } = await import("@tauri-apps/plugin-opener");
      await openPath(resumeVariant.file_path);
    } catch {
      // Best-effort reveal only
    }
  }

  if (loading) {
    return <div className="flex h-screen items-center justify-center text-sm text-slate-400">Loading…</div>;
  }

  if (!session) {
    return (
      <div className="flex h-screen flex-col items-center justify-center gap-2 bg-slate-50 p-4 text-center">
        <p className="text-sm text-slate-500">No active application session.</p>
        <p className="text-xs text-slate-400">Open "Apply" on a job in the main window to start one.</p>
      </div>
    );
  }

  const resumeVariant: DocumentRef | undefined = profile?.resume_variants.find(
    (r) => r.id === session.resume_variant_id,
  );
  const selectedExperiences: Experience[] =
    profile?.experience.filter((e) => session.context_pack.selected_experience_ids.includes(e.id)) ?? [];
  const selectedProjects: Project[] =
    profile?.projects.filter((p) => session.context_pack.selected_project_ids.includes(p.id)) ?? [];
  const selectedAnswers: AnswerBankItem[] =
    profile?.answer_bank.filter((a) => session.context_pack.selected_answer_ids.includes(a.id)) ?? [];

  const isWorkday = session.source_ats === "workday";

  // Scan button conditions
  const canScan =
    !!session &&
    !!companion?.connected &&
    hostConfirmed &&
    scanState !== "scanning";

  let scanDisabledReason: string | null = null;
  if (!companion?.connected) scanDisabledReason = "Companion extension not connected";
  else if (!hostConfirmed) scanDisabledReason = "Confirm the browser host first";
  else if (scanState === "scanning") scanDisabledReason = "Scan in progress...";

  return (
    <div className="flex h-screen flex-col bg-slate-50">
      {/* Verified host badge */}
      <div className="border-b border-slate-200 bg-white px-3 py-2">
        <div className="flex items-center gap-2">
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              session.host_status === "verified_before_open" ? "bg-emerald-500" : "bg-amber-500"
            }`}
            aria-hidden
          />
          <span className="truncate text-xs font-medium text-slate-700" title={session.verified_host}>
            {session.verified_host}
          </span>
        </div>
        <p className="mt-0.5 text-[11px] text-slate-400">
          {session.host_status === "verified_before_open"
            ? "Verified before opening — confirm the address bar in your browser matches."
            : "Unverified host, opened after your confirmation — double-check your browser's address bar."}
        </p>
        {!hostConfirmed && (
          <button
            onClick={() => setHostConfirmed(true)}
            className="mt-1 text-[11px] text-blue-600 underline"
          >
            I confirmed this host in my browser
          </button>
        )}
        {hostConfirmed && (
          <p className="mt-1 text-[11px] font-medium text-emerald-600">✓ Host confirmed by you</p>
        )}
      </div>

      <div className="flex-1 space-y-3 overflow-y-auto p-3">
        {/* Job title/company */}
        <div>
          <h1 className="text-sm font-semibold text-slate-900">{session.job_title}</h1>
          <p className="text-xs text-slate-500">{session.company_name}</p>
        </div>

        {/* Workday Resume-Upload-First reminder */}
        {isWorkday && (
          <div className="rounded-md border border-amber-300 bg-amber-50 p-2">
            <p className="text-xs font-medium text-amber-800">Workday: Upload your resume FIRST</p>
            <p className="mt-0.5 text-[11px] text-amber-700">
              Workday auto-fills far more fields correctly when the resume is uploaded before
              any manual entry. Upload it as your very first step in the application.
            </p>
            {resumeVariant ? (
              <button
                onClick={handleOpenResume}
                className="mt-1.5 rounded border border-amber-400 bg-white px-2 py-0.5 text-[11px] font-medium text-amber-800 hover:bg-amber-100"
              >
                Quick-reveal: {resumeVariant.label}
              </button>
            ) : (
              <p className="mt-1 text-[11px] text-amber-600">No resume variant selected for this session.</p>
            )}
          </div>
        )}

        {/* Selected resume (non-Workday too, for context) */}
        {!isWorkday && resumeVariant && (
          <div className="rounded-md border border-slate-200 bg-white p-2">
            <div className="text-[11px] font-medium uppercase tracking-wide text-slate-400">
              Selected resume
            </div>
            <div className="mt-0.5 flex items-center justify-between gap-2">
              <span className="truncate text-sm text-slate-800">{resumeVariant.label}</span>
              <button
                onClick={handleOpenResume}
                className="shrink-0 rounded border border-slate-300 bg-white px-2 py-0.5 text-xs text-slate-700 hover:bg-slate-50"
              >
                Open
              </button>
            </div>
          </div>
        )}

        {/* Scoped Context Pack fields with one-click copy */}
        <div className="rounded-md border border-slate-200 bg-white p-2">
          <div className="mb-1 text-[11px] font-medium uppercase tracking-wide text-slate-400">
            Context Pack
          </div>
          <FieldRow label="Full name" value={profile?.full_name ?? ""} />
          <FieldRow label="Email" value={profile?.email ?? ""} />
          {selectedExperiences.map((exp) => (
            <FieldRow
              key={exp.id}
              label={`Experience — ${exp.company}`}
              value={`${exp.title} at ${exp.company}${exp.bullet_points.length ? ": " + exp.bullet_points.join(" ") : ""}`}
            />
          ))}
          {selectedProjects.map((proj) => (
            <FieldRow key={proj.id} label={`Project — ${proj.name}`} value={proj.description} />
          ))}
          {session.context_pack.free_text_notes && (
            <FieldRow label="Notes" value={session.context_pack.free_text_notes} />
          )}
          {selectedExperiences.length === 0 &&
            selectedProjects.length === 0 &&
            !session.context_pack.free_text_notes && (
              <p className="py-1 text-xs text-slate-400">No context items were selected for this session.</p>
            )}
        </div>

        {/* Tailored answer-bank snippets */}
        {selectedAnswers.length > 0 && (
          <div className="rounded-md border border-slate-200 bg-white p-2">
            <div className="mb-1 text-[11px] font-medium uppercase tracking-wide text-slate-400">
              Answer Bank
            </div>
            {selectedAnswers.map((a) => (
              <div key={a.id} className="border-b border-slate-100 py-1.5 last:border-b-0">
                <div className="text-xs font-medium text-slate-600">{a.question_pattern}</div>
                <div className="mt-0.5 flex items-start justify-between gap-2">
                  <p className="min-w-0 flex-1 text-sm text-slate-800">{a.answer}</p>
                  <CopyButton value={a.answer} label="answer" />
                </div>
              </div>
            ))}
          </div>
        )}

        {/* --- SCAN PAGE BUTTON --- */}
        <div className="rounded-md border border-slate-200 bg-white p-2">
          <button
            onClick={() => void handleScan()}
            disabled={!canScan}
            className="w-full rounded-md bg-blue-600 px-3 py-2 text-sm font-semibold text-white hover:bg-blue-700 disabled:opacity-40 disabled:cursor-not-allowed"
          >
            {scanState === "scanning" ? "Scanning..." : "Scan Page"}
          </button>
          {scanDisabledReason && (
            <p className="mt-1 text-center text-[11px] text-slate-400">{scanDisabledReason}</p>
          )}
        </div>

        {/* --- SCAN RESULTS --- */}
        {scanState === "idle" && (
          <div className="rounded-md border border-slate-200 bg-white p-2">
            <p className="text-xs text-slate-400">No scan performed yet.</p>
            <p className="text-[11px] text-slate-400">Click Scan Page to identify application fields.</p>
          </div>
        )}

        {scanState === "scanning" && (
          <div className="rounded-md border border-blue-200 bg-blue-50 p-2">
            <p className="text-xs text-blue-700">Scanning the current application page...</p>
          </div>
        )}

        {scanState === "empty" && (
          <div className="rounded-md border border-amber-200 bg-amber-50 p-2">
            <p className="text-xs text-amber-700">No supported form fields detected on this page.</p>
          </div>
        )}

        {scanState === "error" && (
          <div className="rounded-md border border-red-200 bg-red-50 p-2">
            <p className="text-xs text-red-700">{scanError ?? "An error occurred during scanning."}</p>
            <p className="mt-1 text-[11px] text-red-500">You can try scanning again.</p>
          </div>
        )}

        {scanState === "success" && scanResult && (
          <DetectedFieldsPanel
            fields={fieldEntries}
            provider={scanResult.provider}
            stepLabel={scanResult.step_label}
            pageOrigin={scanResult.page_origin}
            onApprove={handleApprove}
            onRevert={handleRevert}
            onSkip={handleSkip}
            onProposalChange={handleProposalChange}
          />
        )}

        {/* Application status selector */}
        <div className="rounded-md border border-slate-200 bg-white p-2">
          <div className="mb-1 text-[11px] font-medium uppercase tracking-wide text-slate-400">
            Application status
          </div>
          <select
            value={session.application_status}
            onChange={(e) => void handleStatusChange(e.target.value as ApplicationStatus)}
            className="w-full rounded border border-slate-300 px-2 py-1 text-sm"
          >
            {APPLICATION_STATUSES.map((s) => (
              <option key={s} value={s}>
                {s.replace("_", " ")}
              </option>
            ))}
          </select>
        </div>
      </div>

      {/* Persistent Stop/Lock control */}
      <div className="border-t border-slate-200 bg-white p-3">
        <button
          onClick={() => void handleStopLock()}
          className="w-full rounded-md bg-red-600 px-3 py-2 text-sm font-semibold text-white hover:bg-red-700"
        >
          ■ Stop / Lock
        </button>
      </div>
    </div>
  );
}

export default ReviewDockApp;
