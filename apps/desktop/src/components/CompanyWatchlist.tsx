import { useEffect, useState } from "react";
import { api } from "../lib/ipc";
import type { CompanyListItem, SyncResultDto } from "../types/ipc";

export default function CompanyWatchlist() {
  const [companies, setCompanies] = useState<CompanyListItem[]>([]);
  const [addUrl, setAddUrl] = useState("");
  const [addName, setAddName] = useState("");
  const [addError, setAddError] = useState("");
  const [syncing, setSyncing] = useState(false);
  const [syncResults, setSyncResults] = useState<SyncResultDto[] | null>(null);
  const [filter, setFilter] = useState("");

  const loadCompanies = async () => {
    try {
      const list = await api.companiesList();
      setCompanies(list);
    } catch {
      /* ignore load errors */
    }
  };

  useEffect(() => {
    loadCompanies();
  }, []);

  const handleAdd = async () => {
    if (!addUrl.trim() || !addName.trim()) return;
    setAddError("");
    try {
      await api.companiesAddFromUrl(addUrl.trim(), addName.trim());
      setAddUrl("");
      setAddName("");
      await loadCompanies();
    } catch (e: any) {
      setAddError(e.message || "Failed to add company");
    }
  };

  const handleToggle = async (id: string, enabled: boolean) => {
    await api.companiesToggle(id, enabled);
    await loadCompanies();
  };

  const handleSync = async () => {
    setSyncing(true);
    setSyncResults(null);
    try {
      const results = await api.jobsSyncNow();
      setSyncResults(results);
    } catch {
      setSyncResults([]);
    } finally {
      setSyncing(false);
    }
  };

  const filtered = companies.filter(
    (c) =>
      !filter ||
      c.name.toLowerCase().includes(filter.toLowerCase()) ||
      c.ats_kind.toLowerCase().includes(filter.toLowerCase()),
  );

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold">Company Watchlist</h2>
        <button
          onClick={handleSync}
          disabled={syncing}
          className="rounded bg-blue-600 px-4 py-1.5 text-sm text-white hover:bg-blue-700 disabled:opacity-50"
        >
          {syncing ? "Syncing..." : "Sync Now"}
        </button>
      </div>

      {syncResults && (
        <div className="rounded border p-3 text-sm">
          <h3 className="mb-1 font-medium">Sync Results</h3>
          {syncResults.length === 0 && (
            <p className="text-gray-500">No enabled companies to sync.</p>
          )}
          {syncResults.map((r, i) => (
            <div
              key={i}
              className={`flex items-start justify-between gap-3 border-b py-1 last:border-b-0 ${r.success ? "" : "text-red-500"}`}
            >
              <span className="shrink-0">{r.company_name}</span>
              {r.success ? (
                <span className="text-right text-green-600">
                  +{r.new_jobs} new, {r.updated_jobs} updated, {r.reopened_jobs}{" "}
                  reopened
                </span>
              ) : (
                <span className="text-right">
                  <span className="font-medium">Failed</span>
                  {r.error && (
                    <span className="block text-xs text-red-400">{r.error}</span>
                  )}
                </span>
              )}
            </div>
          ))}
        </div>
      )}

      <div className="rounded border p-3">
        <h3 className="mb-2 text-sm font-medium">
          Add Company by Career Page URL
        </h3>
        <div className="flex gap-2">
          <input
            type="text"
            placeholder="Company name"
            value={addName}
            onChange={(e) => setAddName(e.target.value)}
            className="rounded border px-2 py-1 text-sm"
          />
          <input
            type="text"
            placeholder="https://boards.greenhouse.io/company/..."
            value={addUrl}
            onChange={(e) => setAddUrl(e.target.value)}
            className="flex-1 rounded border px-2 py-1 text-sm"
          />
          <button
            onClick={handleAdd}
            className="rounded bg-green-600 px-3 py-1 text-sm text-white hover:bg-green-700"
          >
            Detect &amp; Add
          </button>
        </div>
        {addError && <p className="mt-1 text-xs text-red-500">{addError}</p>}
        <p className="mt-1 text-xs text-gray-500">
          Supported: Greenhouse, Lever, Ashby, SmartRecruiters, Workday tenant
          URLs.
        </p>
      </div>

      <input
        type="text"
        placeholder="Filter companies..."
        value={filter}
        onChange={(e) => setFilter(e.target.value)}
        className="w-full rounded border px-2 py-1 text-sm"
      />

      <div className="max-h-96 overflow-y-auto rounded border">
        <table className="w-full text-sm">
          <thead className="sticky top-0 bg-gray-100">
            <tr>
              <th className="px-2 py-1 text-left">Enabled</th>
              <th className="px-2 py-1 text-left">Company</th>
              <th className="px-2 py-1 text-left">ATS</th>
              <th className="px-2 py-1 text-left">Status</th>
            </tr>
          </thead>
          <tbody>
            {filtered.map((c) => (
              <tr key={c.id} className="border-t hover:bg-gray-50">
                <td className="px-2 py-1">
                  <input
                    type="checkbox"
                    checked={c.enabled}
                    onChange={() => handleToggle(c.id, !c.enabled)}
                  />
                </td>
                <td className="px-2 py-1 font-medium">{c.name}</td>
                <td className="px-2 py-1 capitalize">{c.ats_kind}</td>
                <td className="px-2 py-1">
                  {c.ats_kind === "other" ? (
                    <span className="rounded bg-yellow-100 px-1.5 py-0.5 text-xs text-yellow-800">
                      manual_only
                    </span>
                  ) : (
                    <span className="rounded bg-green-100 px-1.5 py-0.5 text-xs text-green-800">
                      supported
                    </span>
                  )}
                </td>
              </tr>
            ))}
            {filtered.length === 0 && (
              <tr>
                <td colSpan={4} className="px-2 py-4 text-center text-gray-500">
                  No companies found
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>

      <p className="text-xs text-gray-500">
        {companies.length} companies total,{" "}
        {companies.filter((c) => c.enabled).length} enabled
      </p>
    </div>
  );
}
