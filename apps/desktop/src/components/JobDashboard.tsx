import { useEffect, useState } from "react";
import { api, IpcError } from "../lib/ipc";
import type { CandidateProfile, ContextPackInput, JobListItem } from "../types/ipc";

type TabFilter = "new" | "reopened" | "all_open" | "saved" | "applied";

const TABS: { label: string; filter: TabFilter }[] = [
  { label: "New", filter: "new" },
  { label: "Reopened", filter: "reopened" },
  { label: "All Open", filter: "all_open" },
  { label: "Saved", filter: "saved" },
  { label: "Applied", filter: "applied" },
];

export default function JobDashboard() {
  const [activeTab, setActiveTab] = useState<TabFilter>("new");
  const [jobs, setJobs] = useState<JobListItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [searchText, setSearchText] = useState("");

  const [profile, setProfile] = useState<CandidateProfile | null>(null);
  const [applyPanelJobId, setApplyPanelJobId] = useState<string | null>(null);
  const [selectedResumeId, setSelectedResumeId] = useState<string | null>(null);
  const [selectedExpIds, setSelectedExpIds] = useState<Set<string>>(new Set());
  const [selectedProjIds, setSelectedProjIds] = useState<Set<string>>(new Set());
  const [selectedAnswerIds, setSelectedAnswerIds] = useState<Set<string>>(new Set());
  const [freeTextNotes, setFreeTextNotes] = useState("");
  const [pendingConfirmHost, setPendingConfirmHost] = useState<string | null>(null);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [applying, setApplying] = useState(false);

  const loadJobs = async (filter: TabFilter) => {
    setLoading(true);
    try {
      const list = await api.jobsList(filter);
      setJobs(list);
    } catch {
      setJobs([]);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadJobs(activeTab);
  }, [activeTab]);

  const handleMarkDelivered = async (deliveryId: string) => {
    await api.jobsMarkDelivered(deliveryId);
    await loadJobs(activeTab);
  };

  const handleUpdateStatus = async (deliveryId: string, newState: string) => {
    await api.jobsUpdateStatus(deliveryId, newState);
    await loadJobs(activeTab);
  };

  const openApplyPanel = async (jobId: string) => {
    setApplyPanelJobId(jobId);
    setPendingConfirmHost(null);
    setApplyError(null);
    setSelectedExpIds(new Set());
    setSelectedProjIds(new Set());
    setSelectedAnswerIds(new Set());
    setFreeTextNotes("");
    if (!profile) {
      try {
        const p = await api.profileGet();
        setProfile(p);
        setSelectedResumeId(p?.resume_variants.find((r) => r.is_default)?.id ?? p?.resume_variants[0]?.id ?? null);
      } catch {
        setProfile(null);
      }
    } else {
      setSelectedResumeId(profile.resume_variants.find((r) => r.is_default)?.id ?? profile.resume_variants[0]?.id ?? null);
    }
  };

  const toggleSetMember = (set: Set<string>, setter: (s: Set<string>) => void, id: string) => {
    const next = new Set(set);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setter(next);
  };

  const buildContextPack = (): ContextPackInput => ({
    selected_experience_ids: Array.from(selectedExpIds),
    selected_project_ids: Array.from(selectedProjIds),
    selected_answer_ids: Array.from(selectedAnswerIds),
    free_text_notes: freeTextNotes.trim() || null,
  });

  const handleOpenVerifiedApplication = async (jobId: string, confirmUnverified: boolean) => {
    setApplying(true);
    setApplyError(null);
    try {
      const result = await api.openVerifiedApplication(
        jobId,
        selectedResumeId,
        buildContextPack(),
        confirmUnverified,
      );
      if (result.needs_confirmation) {
        setPendingConfirmHost(result.pending_host);
        return;
      }
      if (result.opened) {
        setApplyPanelJobId(null);
        setPendingConfirmHost(null);
        await loadJobs(activeTab);
      }
    } catch (e) {
      setApplyError(e instanceof IpcError ? describeApplyError(e) : "Failed to open the application.");
    } finally {
      setApplying(false);
    }
  };

  function describeApplyError(e: IpcError): string {
    switch (e.code) {
      case "origin_blocked":
        return "This job's apply URL failed security verification and was not opened.";
      case "invalid_input":
        return "This job is closed or no longer available, or the URL is malformed.";
      default:
        return "Failed to open the application.";
    }
  }

  const filtered = jobs.filter((j) => {
    if (!searchText) return true;
    const q = searchText.toLowerCase();
    return (
      j.title.toLowerCase().includes(q) ||
      j.company_name.toLowerCase().includes(q) ||
      (j.location?.toLowerCase().includes(q) ?? false) ||
      (j.employment_type?.toLowerCase().includes(q) ?? false)
    );
  });

  const scoreColor = (score: number | null) => {
    if (score === null) return "text-gray-400";
    if (score >= 0.7) return "text-green-600";
    if (score >= 0.4) return "text-yellow-600";
    return "text-red-500";
  };

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold">Job Discovery</h2>
        <span className="text-sm text-gray-500">
          {filtered.length} job{filtered.length !== 1 ? "s" : ""}
        </span>
      </div>

      <div className="flex gap-1 border-b">
        {TABS.map((tab) => (
          <button
            key={tab.filter}
            onClick={() => setActiveTab(tab.filter)}
            className={`px-3 py-1.5 text-sm ${
              activeTab === tab.filter
                ? "border-b-2 border-blue-600 font-medium text-blue-600"
                : "text-gray-500 hover:text-gray-700"
            }`}
          >
            {tab.label}
          </button>
        ))}
      </div>

      <input
        type="text"
        placeholder="Search by title, company, location..."
        value={searchText}
        onChange={(e) => setSearchText(e.target.value)}
        className="w-full rounded border px-2 py-1 text-sm"
      />

      {loading && (
        <p className="py-4 text-center text-sm text-gray-500">Loading...</p>
      )}

      {!loading && filtered.length === 0 && (
        <p className="py-4 text-center text-sm text-gray-500">
          No jobs in this view. Try syncing your watchlist.
        </p>
      )}

      <div className="max-h-[calc(100vh-280px)] space-y-2 overflow-y-auto">
        {filtered.map((job) => (
          <div
            key={job.delivery_id}
            className={`rounded border p-3 ${
              job.state === "new"
                ? "border-l-4 border-l-blue-500"
                : job.state === "reopened"
                  ? "border-l-4 border-l-orange-500"
                  : ""
            }`}
          >
            <div className="flex items-start justify-between">
              <div className="flex-1">
                <div className="flex items-center gap-2">
                  <h3 className="font-medium">{job.title}</h3>
                  {job.officiality === "official" && (
                    <span className="rounded bg-green-100 px-1.5 py-0.5 text-xs text-green-800">
                      Official
                    </span>
                  )}
                  {job.state === "new" && (
                    <span className="rounded bg-blue-100 px-1.5 py-0.5 text-xs text-blue-800">
                      NEW
                    </span>
                  )}
                  {job.state === "reopened" && (
                    <span className="rounded bg-orange-100 px-1.5 py-0.5 text-xs text-orange-800">
                      Reopened
                    </span>
                  )}
                </div>
                <p className="text-sm text-gray-600">
                  {job.company_name}
                  {job.location && ` · ${job.location}`}
                  {job.remote && " · Remote"}
                  {job.employment_type && ` · ${job.employment_type}`}
                </p>
                <p className="mt-0.5 text-xs text-gray-400">
                  First seen: {new Date(job.first_seen_at).toLocaleDateString()}
                </p>
              </div>
              <div className="text-right">
                <div className={`text-lg font-bold ${scoreColor(job.match_score)}`}>
                  {job.match_score !== null
                    ? `${Math.round(job.match_score * 100)}%`
                    : "—"}
                </div>
              </div>
            </div>

            <div className="mt-2 flex flex-wrap gap-1.5">
              {job.state === "new" && (
                <button
                  onClick={() => handleMarkDelivered(job.delivery_id)}
                  className="rounded bg-gray-200 px-2 py-0.5 text-xs hover:bg-gray-300"
                >
                  Mark Seen
                </button>
              )}
              <button
                onClick={() => handleUpdateStatus(job.delivery_id, "saved")}
                className="rounded bg-yellow-100 px-2 py-0.5 text-xs hover:bg-yellow-200"
              >
                Save
              </button>
              <button
                onClick={() =>
                  setExpandedId(
                    expandedId === job.delivery_id ? null : job.delivery_id,
                  )
                }
                className="rounded bg-gray-100 px-2 py-0.5 text-xs hover:bg-gray-200"
              >
                {expandedId === job.delivery_id ? "Collapse" : "Details"}
              </button>
              <button
                onClick={() => void openApplyPanel(job.job_id)}
                disabled={job.state === "closed"}
                className="rounded bg-blue-600 px-2 py-0.5 text-xs font-medium text-white hover:bg-blue-700 disabled:opacity-50"
              >
                Apply
              </button>
            </div>

            {applyPanelJobId === job.job_id && (
              <div className="mt-3 space-y-2 rounded border border-blue-200 bg-blue-50 p-3 text-sm">
                <h4 className="font-medium text-slate-800">
                  Open verified application — {job.title}
                </h4>
                <p className="text-xs text-slate-500">
                  This opens the verified apply URL in your default browser and shows the
                  Always-On-Top Review Dock. JobPilot never fills or submits the form itself.
                </p>

                {profile && profile.resume_variants.length > 0 && (
                  <div>
                    <label className="block text-xs font-medium text-slate-600">Resume variant</label>
                    <select
                      value={selectedResumeId ?? ""}
                      onChange={(e) => setSelectedResumeId(e.target.value || null)}
                      className="mt-0.5 w-full rounded border px-2 py-1 text-xs"
                    >
                      <option value="">None</option>
                      {profile.resume_variants.map((r) => (
                        <option key={r.id} value={r.id}>
                          {r.label}
                        </option>
                      ))}
                    </select>
                  </div>
                )}

                {profile && profile.experience.length > 0 && (
                  <div>
                    <label className="block text-xs font-medium text-slate-600">
                      Include experience in Context Pack
                    </label>
                    <div className="mt-0.5 max-h-24 overflow-y-auto rounded border bg-white p-1">
                      {profile.experience.map((exp) => (
                        <label key={exp.id} className="flex items-center gap-1.5 px-1 py-0.5 text-xs">
                          <input
                            type="checkbox"
                            checked={selectedExpIds.has(exp.id)}
                            onChange={() => toggleSetMember(selectedExpIds, setSelectedExpIds, exp.id)}
                          />
                          {exp.title} — {exp.company}
                        </label>
                      ))}
                    </div>
                  </div>
                )}

                {profile && profile.projects.length > 0 && (
                  <div>
                    <label className="block text-xs font-medium text-slate-600">
                      Include projects in Context Pack
                    </label>
                    <div className="mt-0.5 max-h-24 overflow-y-auto rounded border bg-white p-1">
                      {profile.projects.map((proj) => (
                        <label key={proj.id} className="flex items-center gap-1.5 px-1 py-0.5 text-xs">
                          <input
                            type="checkbox"
                            checked={selectedProjIds.has(proj.id)}
                            onChange={() => toggleSetMember(selectedProjIds, setSelectedProjIds, proj.id)}
                          />
                          {proj.name}
                        </label>
                      ))}
                    </div>
                  </div>
                )}

                {profile && profile.answer_bank.length > 0 && (
                  <div>
                    <label className="block text-xs font-medium text-slate-600">
                      Include answer-bank snippets
                    </label>
                    <div className="mt-0.5 max-h-24 overflow-y-auto rounded border bg-white p-1">
                      {profile.answer_bank.map((a) => (
                        <label key={a.id} className="flex items-center gap-1.5 px-1 py-0.5 text-xs">
                          <input
                            type="checkbox"
                            checked={selectedAnswerIds.has(a.id)}
                            onChange={() => toggleSetMember(selectedAnswerIds, setSelectedAnswerIds, a.id)}
                          />
                          {a.question_pattern}
                        </label>
                      ))}
                    </div>
                  </div>
                )}

                <div>
                  <label className="block text-xs font-medium text-slate-600">Free-text notes</label>
                  <textarea
                    value={freeTextNotes}
                    onChange={(e) => setFreeTextNotes(e.target.value)}
                    rows={2}
                    className="mt-0.5 w-full rounded border px-2 py-1 text-xs"
                    placeholder="Optional notes for this application session..."
                  />
                </div>

                {pendingConfirmHost && (
                  <div className="rounded border border-amber-300 bg-amber-50 p-2 text-xs text-amber-800">
                    <p>
                      <strong>{pendingConfirmHost}</strong> is not a recognized official domain
                      for this company/ATS. Open it anyway?
                    </p>
                    <div className="mt-1.5 flex gap-2">
                      <button
                        onClick={() => void handleOpenVerifiedApplication(job.job_id, true)}
                        disabled={applying}
                        className="rounded bg-amber-600 px-2 py-0.5 font-medium text-white hover:bg-amber-700"
                      >
                        Yes, open anyway
                      </button>
                      <button
                        onClick={() => setPendingConfirmHost(null)}
                        className="rounded border border-slate-300 bg-white px-2 py-0.5 text-slate-700"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}

                {applyError && <p className="text-xs text-red-600">{applyError}</p>}

                <div className="flex gap-2">
                  {!pendingConfirmHost && (
                    <button
                      onClick={() => void handleOpenVerifiedApplication(job.job_id, false)}
                      disabled={applying}
                      className="rounded bg-blue-600 px-3 py-1 text-xs font-medium text-white hover:bg-blue-700 disabled:opacity-50"
                    >
                      {applying ? "Opening…" : "Open Verified Application"}
                    </button>
                  )}
                  <button
                    onClick={() => setApplyPanelJobId(null)}
                    className="rounded border border-slate-300 bg-white px-3 py-1 text-xs text-slate-700 hover:bg-slate-50"
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}

            {expandedId === job.delivery_id && (
              <div className="mt-3 space-y-2 rounded bg-gray-50 p-2 text-sm">
                <div>
                  <span className="font-medium">Score Breakdown:</span>
                  {job.match_reasons.length > 0 ? (
                    <ul className="ml-4 list-disc">
                      {job.match_reasons.map((r, i) => (
                        <li key={i}>{r}</li>
                      ))}
                    </ul>
                  ) : (
                    <span className="ml-2 text-gray-500">
                      No scoring data available
                    </span>
                  )}
                </div>
                <div>
                  <span className="font-medium">Description:</span>
                  <p className="mt-1 max-h-40 overflow-y-auto whitespace-pre-wrap text-xs text-gray-600">
                    {job.description.slice(0, 1000)}
                    {job.description.length > 1000 && "..."}
                  </p>
                </div>
                <div className="flex gap-2">
                  <a
                    href={job.source_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="text-xs text-blue-600 underline"
                  >
                    Source URL
                  </a>
                </div>
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
