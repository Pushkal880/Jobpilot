import { defineConfig } from "wxt";

export default defineConfig({
  manifest: {
    name: "JobPilot Companion",
    version: "0.1.0",
    description:
      "Read-only form scanner and approved-only field filler for the JobPilot desktop app. Never submits forms or fills sensitive/file fields automatically.",
    permissions: ["activeTab", "scripting", "nativeMessaging"],
    optional_host_permissions: ["*://*.myworkdayjobs.com/*", "*://*.greenhouse.io/*", "*://*.lever.co/*", "*://*.ashbyhq.com/*", "*://*.smartrecruiters.com/*"],
    // Declaring "action" (with no default_popup) is what makes the toolbar icon a real,
    // clickable button that fires chrome.action.onClicked — without it Chrome shows only
    // a disabled placeholder in the toolbar/extensions menu.
    action: {
      default_title: "JobPilot Companion — click to connect/disconnect",
    },
  },
  outDir: ".output",
});
