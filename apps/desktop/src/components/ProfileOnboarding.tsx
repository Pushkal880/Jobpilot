import { useEffect, useState } from "react";
import { useAppStore } from "../store/useAppStore";
import type {
  AnswerBankItem,
  CandidateProfile,
  DocumentRef,
  Education,
  Experience,
  ExtractedCandidate,
  Project,
  ResumeExtractionPreview,
} from "../types/ipc";
import { api, IpcError } from "../lib/ipc";

function emptyProfile(): CandidateProfile {
  return {
    id: crypto.randomUUID(),
    full_name: "",
    email: "",
    education: [],
    experience: [],
    projects: [],
    preferences: {
      desired_titles: [],
      desired_locations: [],
      remote_ok: false,
      excluded_locations: [],
      excluded_companies: [],
      min_salary: null,
    },
    work_authorization: {
      requires_sponsorship: false,
      authorized_countries: [],
      visa_status: null,
      review_status: "needs_review",
    },
    answer_bank: [],
    resume_variants: [],
    updated_at: new Date().toISOString(),
  };
}

export function ProfileOnboarding() {
  const storedProfile = useAppStore((s) => s.profile);
  const loadProfile = useAppStore((s) => s.loadProfile);
  const saveProfile = useAppStore((s) => s.saveProfile);

  const [profile, setProfile] = useState<CandidateProfile>(emptyProfile());
  const [preview, setPreview] = useState<ResumeExtractionPreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [savedMessage, setSavedMessage] = useState<string | null>(null);

  useEffect(() => {
    void loadProfile();
  }, [loadProfile]);

  useEffect(() => {
    if (storedProfile) setProfile(storedProfile);
  }, [storedProfile]);

  async function handleImportPdf() {
    setError(null);
    setSavedMessage(null);
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const path = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
      if (typeof path === "string") {
        setPreview(await api.profileImportPdfPreview(path));
      }
    } catch (e) {
      setError(describeError(e));
    }
  }

  function confirmEmail(candidate: ExtractedCandidate) {
    setProfile((p) => ({ ...p, email: candidate.value }));
  }

  async function handleSave() {
    setError(null);
    setSavedMessage(null);
    try {
      await saveProfile({ ...profile, updated_at: new Date().toISOString() });
      setSavedMessage("Profile saved.");
    } catch (e) {
      setError(describeError(e));
    }
  }

  return (
    <div className="mx-auto grid max-w-6xl grid-cols-1 gap-6 p-6 lg:grid-cols-2">
      <section className="space-y-4">
        <div className="flex items-center justify-between">
          <h2 className="text-lg font-semibold text-slate-900">Resume import (review before use)</h2>
          <button
            onClick={() => void handleImportPdf()}
            className="rounded-md border border-slate-300 px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-100"
          >
            Import PDF…
          </button>
        </div>

        {!preview && (
          <p className="text-sm text-slate-400">
            Import a resume PDF to see extracted contact details, links, and skills here. Nothing
            is written to your profile until you confirm a value.
          </p>
        )}

        {preview && (
          <div className="space-y-3">
            <CandidateList
              title="Emails"
              candidates={preview.emails}
              onConfirm={confirmEmail}
              confirmLabel="Use as profile email"
            />
            <CandidateList title="Phone numbers (not stored — vault-only)" candidates={preview.phones} />
            <CandidateList title="Links" candidates={preview.links} />
            <CandidateList title="Skills found in text" candidates={preview.skills} />
          </div>
        )}
      </section>

      <section className="space-y-4">
        <h2 className="text-lg font-semibold text-slate-900">Your profile</h2>

        <Field label="Full name">
          <input
            value={profile.full_name}
            onChange={(e) => setProfile({ ...profile, full_name: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
        </Field>

        <Field label="Email">
          <input
            value={profile.email}
            onChange={(e) => setProfile({ ...profile, email: e.currentTarget.value })}
            className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
          />
        </Field>

        <EducationSection
          items={profile.education}
          onChange={(education) => setProfile({ ...profile, education })}
        />
        <ExperienceSection
          items={profile.experience}
          onChange={(experience) => setProfile({ ...profile, experience })}
        />
        <ProjectsSection items={profile.projects} onChange={(projects) => setProfile({ ...profile, projects })} />

        <WorkAuthorizationSection
          value={profile.work_authorization}
          onChange={(work_authorization) => setProfile({ ...profile, work_authorization })}
        />

        <AnswerBankSection
          items={profile.answer_bank}
          onChange={(answer_bank) => setProfile({ ...profile, answer_bank })}
        />

        <ResumeVariantsSection
          items={profile.resume_variants}
          onChange={(resume_variants) => setProfile({ ...profile, resume_variants })}
        />

        {error && <p className="text-xs text-red-600">{error}</p>}
        {savedMessage && <p className="text-xs text-emerald-600">{savedMessage}</p>}
        <button
          onClick={() => void handleSave()}
          className="rounded-md bg-slate-900 px-4 py-2 text-sm font-medium text-white hover:bg-slate-800"
        >
          Save profile
        </button>
      </section>
    </div>
  );
}

function describeError(e: unknown): string {
  if (e instanceof IpcError) return `Request failed: ${e.code}`;
  return "Something went wrong.";
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="text-xs font-medium text-slate-500">{label}</span>
      {children}
    </label>
  );
}

function CandidateList({
  title,
  candidates,
  onConfirm,
  confirmLabel,
}: {
  title: string;
  candidates: ExtractedCandidate[];
  onConfirm?: (c: ExtractedCandidate) => void;
  confirmLabel?: string;
}) {
  if (candidates.length === 0) return null;
  return (
    <div className="rounded-lg border border-amber-200 bg-amber-50 p-3">
      <h3 className="mb-2 text-xs font-semibold text-amber-900">{title}</h3>
      <ul className="space-y-1">
        {candidates.map((c, i) => (
          <li key={i} className="flex items-center justify-between gap-2 text-sm text-amber-900">
            <span>
              {c.value} <span className="text-[10px] uppercase text-amber-600">needs review</span>
            </span>
            {onConfirm && (
              <button
                onClick={() => onConfirm(c)}
                className="shrink-0 rounded-md border border-amber-400 px-2 py-0.5 text-xs text-amber-800 hover:bg-amber-100"
              >
                {confirmLabel ?? "Confirm"}
              </button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

function EducationSection({ items, onChange }: { items: Education[]; onChange: (v: Education[]) => void }) {
  function add() {
    onChange([
      ...items,
      {
        id: crypto.randomUUID(),
        institution: "",
        degree: "",
        field_of_study: null,
        start_date: null,
        end_date: null,
        gpa: null,
        review_status: "confirmed",
      },
    ]);
  }
  return (
    <SectionList title="Education" onAdd={add}>
      {items.map((edu, i) => (
        <div key={edu.id} className="grid grid-cols-2 gap-2 rounded-md border border-slate-200 p-2">
          <input
            placeholder="Institution"
            value={edu.institution}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...edu, institution: e.currentTarget.value };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <input
            placeholder="Degree"
            value={edu.degree}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...edu, degree: e.currentTarget.value };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <RemoveButton onClick={() => onChange(items.filter((_, j) => j !== i))} />
        </div>
      ))}
    </SectionList>
  );
}

function ExperienceSection({ items, onChange }: { items: Experience[]; onChange: (v: Experience[]) => void }) {
  function add() {
    onChange([
      ...items,
      {
        id: crypto.randomUUID(),
        company: "",
        title: "",
        location: null,
        start_date: null,
        end_date: null,
        is_current: false,
        bullet_points: [],
        review_status: "confirmed",
      },
    ]);
  }
  return (
    <SectionList title="Experience" onAdd={add}>
      {items.map((exp, i) => (
        <div key={exp.id} className="grid grid-cols-2 gap-2 rounded-md border border-slate-200 p-2">
          <input
            placeholder="Company"
            value={exp.company}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...exp, company: e.currentTarget.value };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <input
            placeholder="Title"
            value={exp.title}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...exp, title: e.currentTarget.value };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <RemoveButton onClick={() => onChange(items.filter((_, j) => j !== i))} />
        </div>
      ))}
    </SectionList>
  );
}

function ProjectsSection({ items, onChange }: { items: Project[]; onChange: (v: Project[]) => void }) {
  function add() {
    onChange([
      ...items,
      {
        id: crypto.randomUUID(),
        name: "",
        description: "",
        technologies: [],
        url: null,
        review_status: "confirmed",
      },
    ]);
  }
  return (
    <SectionList title="Projects" onAdd={add}>
      {items.map((proj, i) => (
        <div key={proj.id} className="grid grid-cols-2 gap-2 rounded-md border border-slate-200 p-2">
          <input
            placeholder="Project name"
            value={proj.name}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...proj, name: e.currentTarget.value };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <input
            placeholder="Technologies, comma-separated"
            value={proj.technologies.join(", ")}
            onChange={(e) => {
              const next = [...items];
              next[i] = {
                ...proj,
                technologies: e.currentTarget.value.split(",").map((t) => t.trim()).filter(Boolean),
              };
              onChange(next);
            }}
            className="rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <RemoveButton onClick={() => onChange(items.filter((_, j) => j !== i))} />
        </div>
      ))}
    </SectionList>
  );
}

function WorkAuthorizationSection({
  value,
  onChange,
}: {
  value: CandidateProfile["work_authorization"];
  onChange: (v: CandidateProfile["work_authorization"]) => void;
}) {
  return (
    <div className="space-y-2 rounded-lg border border-slate-200 p-3">
      <h3 className="text-sm font-semibold text-slate-900">Work authorization</h3>
      <p className="text-xs text-slate-500">
        Never inferred by JobPilot — set this explicitly yourself.
      </p>
      <label className="flex items-center gap-2 text-sm text-slate-700">
        <input
          type="checkbox"
          checked={value.requires_sponsorship}
          onChange={(e) => onChange({ ...value, requires_sponsorship: e.currentTarget.checked, review_status: "confirmed" })}
        />
        Requires visa sponsorship
      </label>
      <input
        placeholder="Authorized countries, comma-separated"
        value={value.authorized_countries.join(", ")}
        onChange={(e) =>
          onChange({
            ...value,
            authorized_countries: e.currentTarget.value.split(",").map((c) => c.trim()).filter(Boolean),
            review_status: "confirmed",
          })
        }
        className="w-full rounded-md border border-slate-300 px-3 py-2 text-sm"
      />
    </div>
  );
}

function AnswerBankSection({ items, onChange }: { items: AnswerBankItem[]; onChange: (v: AnswerBankItem[]) => void }) {
  function add() {
    onChange([...items, { id: crypto.randomUUID(), question_pattern: "", answer: "", tags: [] }]);
  }
  return (
    <SectionList title="Answer bank" onAdd={add}>
      {items.map((item, i) => (
        <div key={item.id} className="space-y-1 rounded-md border border-slate-200 p-2">
          <input
            placeholder="Question pattern (e.g. 'Why do you want to work here?')"
            value={item.question_pattern}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...item, question_pattern: e.currentTarget.value };
              onChange(next);
            }}
            className="w-full rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <textarea
            placeholder="Your answer"
            value={item.answer}
            onChange={(e) => {
              const next = [...items];
              next[i] = { ...item, answer: e.currentTarget.value };
              onChange(next);
            }}
            className="w-full rounded-md border border-slate-300 px-2 py-1 text-sm"
          />
          <RemoveButton onClick={() => onChange(items.filter((_, j) => j !== i))} />
        </div>
      ))}
    </SectionList>
  );
}

function ResumeVariantsSection({ items, onChange }: { items: DocumentRef[]; onChange: (v: DocumentRef[]) => void }) {
  async function addFromDialog() {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof path === "string") {
      onChange([
        ...items,
        { id: crypto.randomUUID(), label: path.split(/[\\/]/).pop() ?? "Resume", file_path: path, is_default: items.length === 0 },
      ]);
    }
  }
  return (
    <SectionList title="Resume variants" onAdd={() => void addFromDialog()}>
      {items.map((doc, i) => (
        <div key={doc.id} className="flex items-center justify-between rounded-md border border-slate-200 p-2 text-sm">
          <span className="truncate">{doc.label}{doc.is_default ? " (default)" : ""}</span>
          <RemoveButton onClick={() => onChange(items.filter((_, j) => j !== i))} />
        </div>
      ))}
    </SectionList>
  );
}

function SectionList({
  title,
  onAdd,
  children,
}: {
  title: string;
  onAdd: () => void;
  children: React.ReactNode;
}) {
  return (
    <div className="space-y-2 rounded-lg border border-slate-200 p-3">
      <div className="flex items-center justify-between">
        <h3 className="text-sm font-semibold text-slate-900">{title}</h3>
        <button onClick={onAdd} className="text-xs font-medium text-slate-600 hover:text-slate-900">
          + Add
        </button>
      </div>
      <div className="space-y-2">{children}</div>
    </div>
  );
}

function RemoveButton({ onClick }: { onClick: () => void }) {
  return (
    <button onClick={onClick} className="justify-self-end text-xs text-red-600 hover:text-red-800">
      Remove
    </button>
  );
}
