import { invoke } from "@tauri-apps/api/core";
import type {
  AuthStatus,
  CandidateProfile,
  CompanionStatus,
  CompanyListItem,
  ContextPackInput,
  CredentialMetadata,
  CoreErrorCode,
  DockSessionInfo,
  JobListItem,
  OpenDockResult,
  ResumeExtractionPreview,
  SyncResultDto,
  UpsertCredentialInput,
} from "../types/ipc";
import { isCoreErrorCode } from "../types/ipc";

/** Thrown for a redacted, stable error code returned by a Tauri command. */
export class IpcError extends Error {
  code: CoreErrorCode;

  constructor(code: CoreErrorCode) {
    super(code);
    this.code = code;
    this.name = "IpcError";
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    if (isCoreErrorCode(error)) {
      throw new IpcError(error);
    }
    throw error;
  }
}

export const api = {
  authStatus: () => call<AuthStatus>("auth_status"),
  authSignUp: (passphrase: string) => call<void>("auth_sign_up", { passphrase }),
  authUnlock: (passphrase: string) => call<void>("auth_unlock", { passphrase }),
  authLock: () => call<void>("auth_lock"),
  vaultExportBackup: (backupPassphrase: string, destinationPath: string) =>
    call<void>("vault_export_backup", { backupPassphrase, destinationPath }),
  vaultImportBackup: (filePath: string, backupPassphrase: string) =>
    call<void>("vault_import_backup", { filePath, backupPassphrase }),

  profileGet: () => call<CandidateProfile | null>("profile_get"),
  profileSave: (profile: CandidateProfile) => call<void>("profile_save", { profile }),
  profileImportPdfPreview: (pdfPath: string) =>
    call<ResumeExtractionPreview>("profile_import_pdf_preview", { pdfPath }),

  vaultListMetadata: () => call<CredentialMetadata[]>("vault_list_metadata"),
  vaultUpsertCredential: (input: UpsertCredentialInput) =>
    call<void>("vault_upsert_credential", { input }),
  vaultDeleteCredential: (credentialId: string) =>
    call<void>("vault_delete_credential", { credentialId }),

  companiesList: () => call<CompanyListItem[]>("companies_list"),
  companiesAddFromUrl: (url: string, companyName: string) =>
    call<CompanyListItem>("companies_add_from_url", { url, companyName }),
  companiesToggle: (companyId: string, enabled: boolean) =>
    call<void>("companies_toggle", { companyId, enabled }),
  jobsSyncNow: () => call<SyncResultDto[]>("jobs_sync_now"),
  jobsList: (filter: string) => call<JobListItem[]>("jobs_list", { filter }),
  jobsMarkDelivered: (deliveryId: string) =>
    call<void>("jobs_mark_delivered", { deliveryId }),
  jobsUpdateStatus: (deliveryId: string, newState: string) =>
    call<void>("jobs_update_status", { deliveryId, newState }),

  openVerifiedApplication: (
    jobId: string,
    resumeVariantId: string | null,
    contextPack: ContextPackInput,
    confirmUnverified: boolean,
  ) =>
    call<OpenDockResult>("open_verified_application", {
      jobId,
      resumeVariantId,
      contextPack,
      confirmUnverified,
    }),
  closeReviewDock: () => call<void>("close_review_dock"),
  globalAbortSession: () => call<void>("global_abort_session"),
  dockGetSession: () => call<DockSessionInfo | null>("dock_get_session"),
  dockUpdateApplicationStatus: (applicationId: string, newStatus: string) =>
    call<void>("dock_update_application_status", { applicationId, newStatus }),

  companionStatus: () => call<CompanionStatus>("companion_status"),
  companionSetExtensionId: (extensionId: string) =>
    call<void>("companion_set_extension_id", { extensionId }),
  companionConfirmConnection: () => call<void>("companion_confirm_connection"),
  companionDisconnect: () => call<void>("companion_disconnect"),
  companionSendCommand: (commandJson: string) =>
    call<void>("companion_send_command", { commandJson }),
  companionReceiveMessage: () => call<string | null>("companion_receive_message"),
};
