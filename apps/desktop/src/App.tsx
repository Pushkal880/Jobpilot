import { useEffect, useState } from "react";
import { AuthGate } from "./components/AuthGate";
import { CompanionManager } from "./components/CompanionManager";
import CompanyWatchlist from "./components/CompanyWatchlist";
import JobDashboard from "./components/JobDashboard";
import { ProfileOnboarding } from "./components/ProfileOnboarding";
import { VaultManager } from "./components/VaultManager";
import { installIdleAutoLockListener, useAppStore } from "./store/useAppStore";

type Tab = "jobs" | "watchlist" | "profile" | "vault" | "companion";

function App() {
  const refreshAuthStatus = useAppStore((s) => s.refreshAuthStatus);
  const [tab, setTab] = useState<Tab>("jobs");

  useEffect(() => {
    void refreshAuthStatus();
    return installIdleAutoLockListener();
  }, [refreshAuthStatus]);

  return (
    <AuthGate>
      {/* Approval modal renders regardless of active tab */}
      <CompanionManager showPanel={tab === "companion"} />
      <div className="flex h-full flex-col">
        <nav className="flex gap-1 border-b border-slate-200 bg-white px-4">
          <TabButton active={tab === "jobs"} onClick={() => setTab("jobs")}>
            Jobs
          </TabButton>
          <TabButton active={tab === "watchlist"} onClick={() => setTab("watchlist")}>
            Watchlist
          </TabButton>
          <TabButton active={tab === "profile"} onClick={() => setTab("profile")}>
            Profile
          </TabButton>
          <TabButton active={tab === "vault"} onClick={() => setTab("vault")}>
            Vault
          </TabButton>
          <TabButton active={tab === "companion"} onClick={() => setTab("companion")}>
            Companion
          </TabButton>
        </nav>
        <div className="flex-1 overflow-auto bg-slate-50 p-4">
          {tab === "jobs" && <JobDashboard />}
          {tab === "watchlist" && <CompanyWatchlist />}
          {tab === "profile" && <ProfileOnboarding />}
          {tab === "vault" && <VaultManager />}
          {tab === "companion" && null /* rendered above for modal visibility */}
        </div>
      </div>
    </AuthGate>
  );
}

function TabButton({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={`border-b-2 px-3 py-2 text-sm font-medium ${
        active ? "border-slate-900 text-slate-900" : "border-transparent text-slate-500 hover:text-slate-700"
      }`}
    >
      {children}
    </button>
  );
}

export default App;
