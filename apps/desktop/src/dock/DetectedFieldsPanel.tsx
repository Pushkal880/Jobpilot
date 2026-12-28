import { useState } from "react";
import type { ScannedField } from "../types/ipc";

export type FieldTransactionState =
  | "detected"
  | "proposal_ready"
  | "writing"
  | "written"
  | "write_failed"
  | "reverting"
  | "reverted"
  | "skipped"
  | "invalidated";

export interface FieldEntry {
  field: ScannedField;
  txState: FieldTransactionState;
  proposedValue: string;
  writeError: string | null;
  revertError: string | null;
  finalValue: string | null;
}

interface Props {
  fields: FieldEntry[];
  provider: string;
  stepLabel: string | null;
  pageOrigin: string;
  onApprove: (stableId: string, proposedValue: string) => void;
  onRevert: (stableId: string) => void;
  onSkip: (stableId: string) => void;
  onProposalChange: (stableId: string, value: string) => void;
}

function fieldTypeSummary(fields: ScannedField[]): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const f of fields) {
    const t = f.field_type;
    counts[t] = (counts[t] || 0) + 1;
  }
  return counts;
}

const FIELD_TYPE_LABELS: Record<string, string> = {
  text: "Text inputs",
  email: "Email inputs",
  tel: "Phone inputs",
  url: "URL inputs",
  number: "Number inputs",
  date: "Date inputs",
  textarea: "Textareas",
  select: "Select controls",
  radio: "Radio controls",
  checkbox: "Checkbox controls",
  aria_combobox: "ARIA comboboxes",
  file: "File inputs",
  submit: "Submit controls",
};

function isEligibleForWrite(f: ScannedField): boolean {
  if (f.is_sensitive || f.is_file_input || f.is_submit) return false;
  if (f.field_type === "aria_combobox") return false;
  return true;
}

function FieldCard({ entry, onApprove, onRevert, onSkip, onProposalChange }: {
  entry: FieldEntry;
  onApprove: (stableId: string, proposedValue: string) => void;
  onRevert: (stableId: string) => void;
  onSkip: (stableId: string) => void;
  onProposalChange: (stableId: string, value: string) => void;
}) {
  const { field, txState, proposedValue, writeError, revertError, finalValue } = entry;
  const [expanded, setExpanded] = useState(false);
  const eligible = isEligibleForWrite(field);

  let statusBadge: { text: string; color: string } | null = null;
  if (field.is_sensitive) statusBadge = { text: "Sensitive", color: "bg-red-100 text-red-700" };
  else if (field.is_file_input) statusBadge = { text: "File input", color: "bg-orange-100 text-orange-700" };
  else if (field.is_submit) statusBadge = { text: "Submit", color: "bg-orange-100 text-orange-700" };
  else if (field.field_type === "aria_combobox") statusBadge = { text: "Highlight only", color: "bg-blue-100 text-blue-700" };

  return (
    <div className="rounded border border-slate-200 bg-white p-2">
      <div className="flex items-start justify-between gap-1">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="text-xs font-medium text-slate-800 truncate">{field.label}</span>
            <span className="shrink-0 rounded bg-slate-100 px-1 py-0.5 text-[10px] text-slate-500">
              {field.field_type}
            </span>
            {statusBadge && (
              <span className={`shrink-0 rounded px-1 py-0.5 text-[10px] font-medium ${statusBadge.color}`}>
                {statusBadge.text}
              </span>
            )}
          </div>
          {field.is_sensitive ? (
            <p className="mt-0.5 text-[11px] text-red-500 italic">Sensitive value hidden</p>
          ) : (
            <p className="mt-0.5 text-[11px] text-slate-400 truncate" title={field.current_value}>
              Current: {field.current_value || "(empty)"}
            </p>
          )}
        </div>
        <button
          onClick={() => setExpanded(!expanded)}
          className="shrink-0 text-[10px] text-slate-400 hover:text-slate-600"
        >
          {expanded ? "▲" : "▼"}
        </button>
      </div>

      {expanded && (
        <div className="mt-1.5 space-y-0.5 border-t border-slate-100 pt-1.5 text-[10px] text-slate-400">
          <div>Stable ID: <span className="font-mono">{field.stable_id}</span></div>
          {field.data_automation_id && <div>data-automation-id: {field.data_automation_id}</div>}
          {field.aria_role && <div>ARIA role: {field.aria_role}</div>}
          {field.bounding_box && (
            <div>
              BBox: {Math.round(field.bounding_box.x)},{Math.round(field.bounding_box.y)}{" "}
              {Math.round(field.bounding_box.width)}x{Math.round(field.bounding_box.height)}
            </div>
          )}
        </div>
      )}

      {/* Transaction controls */}
      {eligible && txState !== "skipped" && txState !== "invalidated" && (
        <div className="mt-2 border-t border-slate-100 pt-2">
          {(txState === "detected" || txState === "proposal_ready" || txState === "write_failed") && (
            <>
              <input
                type="text"
                value={proposedValue}
                onChange={(e) => onProposalChange(field.stable_id, e.target.value)}
                placeholder="Enter proposed value..."
                className="w-full rounded border border-slate-200 px-2 py-1 text-xs text-slate-800 placeholder:text-slate-300"
              />
              <div className="mt-1.5 flex gap-1.5">
                <button
                  onClick={() => onApprove(field.stable_id, proposedValue)}
                  disabled={!proposedValue.trim()}
                  className="rounded bg-emerald-600 px-2 py-0.5 text-[11px] font-medium text-white hover:bg-emerald-700 disabled:opacity-40"
                >
                  Approve &amp; Fill
                </button>
                <button
                  onClick={() => onSkip(field.stable_id)}
                  className="rounded border border-slate-200 px-2 py-0.5 text-[11px] text-slate-500 hover:bg-slate-50"
                >
                  Skip
                </button>
              </div>
              {writeError && (
                <p className="mt-1 text-[11px] text-red-500">Write failed: {writeError}</p>
              )}
            </>
          )}

          {txState === "writing" && (
            <p className="text-[11px] text-amber-600">Writing...</p>
          )}

          {txState === "written" && (
            <div>
              <p className="text-[11px] text-emerald-600">
                Written: {finalValue ?? proposedValue}
              </p>
              <button
                onClick={() => onRevert(field.stable_id)}
                className="mt-1 rounded border border-amber-300 px-2 py-0.5 text-[11px] text-amber-700 hover:bg-amber-50"
              >
                Revert
              </button>
            </div>
          )}

          {txState === "reverting" && (
            <p className="text-[11px] text-amber-600">Reverting...</p>
          )}

          {txState === "reverted" && (
            <p className="text-[11px] text-slate-500">Reverted to original value</p>
          )}

          {revertError && txState !== "write_failed" && (
            <p className="mt-1 text-[11px] text-red-500">Revert failed: {revertError}</p>
          )}
        </div>
      )}

      {txState === "skipped" && (
        <p className="mt-1 text-[11px] text-slate-400 italic">Skipped</p>
      )}

      {txState === "invalidated" && (
        <p className="mt-1 text-[11px] text-red-400 italic">Invalidated — rescan required</p>
      )}
    </div>
  );
}

export function DetectedFieldsPanel({ fields, provider, stepLabel, pageOrigin, onApprove, onRevert, onSkip, onProposalChange }: Props) {
  const [collapsed, setCollapsed] = useState(false);
  const rawFields = fields.map((e) => e.field);
  const typeCounts = fieldTypeSummary(rawFields);

  return (
    <div className="rounded-md border border-slate-200 bg-white p-2">
      <div className="flex items-center justify-between">
        <div className="text-[11px] font-medium uppercase tracking-wide text-slate-400">
          Detected Fields: {fields.length}
        </div>
        <button
          onClick={() => setCollapsed(!collapsed)}
          className="text-[10px] text-slate-400 hover:text-slate-600"
        >
          {collapsed ? "Show" : "Hide"}
        </button>
      </div>

      {!collapsed && (
        <>
          <div className="mt-1 space-y-0.5 text-[11px] text-slate-500">
            <div>Provider: <span className="font-medium text-slate-700">{provider}</span></div>
            {stepLabel && <div>Step: <span className="font-medium text-slate-700">{stepLabel}</span></div>}
            <div>Origin: <span className="font-mono text-[10px]">{pageOrigin}</span></div>
          </div>

          <div className="mt-1.5 flex flex-wrap gap-x-3 gap-y-0.5 text-[10px] text-slate-400">
            {Object.entries(typeCounts).map(([type, count]) => (
              <span key={type}>{FIELD_TYPE_LABELS[type] ?? type}: {count}</span>
            ))}
          </div>

          <div className="mt-2 space-y-1.5">
            {fields.map((entry) => (
              <FieldCard
                key={entry.field.stable_id}
                entry={entry}
                onApprove={onApprove}
                onRevert={onRevert}
                onSkip={onSkip}
                onProposalChange={onProposalChange}
              />
            ))}
          </div>
        </>
      )}
    </div>
  );
}
