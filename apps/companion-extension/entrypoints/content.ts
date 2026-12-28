export default defineContentScript({
  matches: [
    "*://*.myworkdayjobs.com/*",
    "*://*.greenhouse.io/*",
    "*://*.lever.co/*",
    "*://*.ashbyhq.com/*",
    "*://*.smartrecruiters.com/*",
  ],
  main() {
    // ---------------------------------------------------------------------------
    // Types
    // ---------------------------------------------------------------------------

    interface ScannedField {
      stable_id: string;
      label: string;
      field_type: string;
      data_automation_id: string | null;
      aria_role: string | null;
      current_value: string;
      bounding_box: BoundingBox | null;
      is_sensitive: boolean;
      is_file_input: boolean;
      is_submit: boolean;
    }

    interface BoundingBox {
      x: number;
      y: number;
      width: number;
      height: number;
    }

    interface FieldSnapshot {
      stable_id: string;
      original_value: string;
      element: HTMLElement;
      label: string;
      written: boolean;
    }

    type ProviderName = "workday" | "greenhouse" | "lever" | "ashby" | "smart_recruiters" | "unknown";

    interface ProviderCapability {
      text_input: boolean;
      textarea: boolean;
      select: boolean;
      radio_checkbox: boolean;
      aria_combobox: boolean;
      dynamic_spa_steps: boolean;
      iframe_fields: boolean;
      file_input: false; // always false — never automate file inputs
    }

    // ---------------------------------------------------------------------------
    // Provider detection & capabilities
    // ---------------------------------------------------------------------------

    const PROVIDER_REGISTRY: Record<ProviderName, ProviderCapability> = {
      workday: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: true,
        aria_combobox: true,
        dynamic_spa_steps: true,
        iframe_fields: false,
        file_input: false,
      },
      greenhouse: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: true,
        aria_combobox: false,
        dynamic_spa_steps: false,
        iframe_fields: true,
        file_input: false,
      },
      lever: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: true,
        aria_combobox: false,
        dynamic_spa_steps: false,
        iframe_fields: false,
        file_input: false,
      },
      ashby: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: true,
        aria_combobox: false,
        dynamic_spa_steps: true,
        iframe_fields: false,
        file_input: false,
      },
      smart_recruiters: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: true,
        aria_combobox: false,
        dynamic_spa_steps: false,
        iframe_fields: false,
        file_input: false,
      },
      unknown: {
        text_input: true,
        textarea: true,
        select: true,
        radio_checkbox: false,
        aria_combobox: false,
        dynamic_spa_steps: false,
        iframe_fields: false,
        file_input: false,
      },
    };

    function detectProvider(): ProviderName {
      const host = location.hostname;
      if (host.includes("myworkdayjobs.com") || host.includes("workday.com"))
        return "workday";
      if (host.includes("greenhouse.io")) return "greenhouse";
      if (host.includes("lever.co")) return "lever";
      if (host.includes("ashbyhq.com")) return "ashby";
      if (host.includes("smartrecruiters.com")) return "smart_recruiters";
      return "unknown";
    }

    // ---------------------------------------------------------------------------
    // Stable ID generation (deterministic per field)
    // ---------------------------------------------------------------------------

    function computeStableId(el: HTMLElement): string {
      const automationId = el.getAttribute("data-automation-id");
      if (automationId) return `auto:${automationId}`;

      const id = el.id;
      if (id) return `id:${id}`;

      const name = el.getAttribute("name");
      if (name) return `name:${name}`;

      const ariaLabel = el.getAttribute("aria-label") || el.getAttribute("aria-labelledby");
      if (ariaLabel) return `aria:${ariaLabel}`;

      // Fallback: path-based
      const parts: string[] = [];
      let node: HTMLElement | null = el;
      let depth = 0;
      while (node && depth < 6) {
        const tag = node.tagName.toLowerCase();
        const idx = node.parentElement
          ? Array.from(node.parentElement.children)
              .filter((c) => c.tagName === node!.tagName)
              .indexOf(node) + 1
          : 1;
        parts.unshift(`${tag}[${idx}]`);
        node = node.parentElement;
        depth++;
      }
      return `path:${parts.join("/")}`;
    }

    // ---------------------------------------------------------------------------
    // Label extraction
    // ---------------------------------------------------------------------------

    function extractLabel(el: HTMLElement): string {
      // 1. Explicit <label for="...">
      if (el.id) {
        const label = document.querySelector(`label[for="${CSS.escape(el.id)}"]`);
        if (label?.textContent?.trim()) return label.textContent.trim();
      }

      // 2. aria-label
      const ariaLabel = el.getAttribute("aria-label");
      if (ariaLabel) return ariaLabel;

      // 3. aria-labelledby
      const labelledBy = el.getAttribute("aria-labelledby");
      if (labelledBy) {
        const ref = document.getElementById(labelledBy);
        if (ref?.textContent?.trim()) return ref.textContent.trim();
      }

      // 4. Wrapping <label>
      const wrapping = el.closest("label");
      if (wrapping?.textContent?.trim()) return wrapping.textContent.trim();

      // 5. data-automation-id (Workday)
      const automationId = el.getAttribute("data-automation-id");
      if (automationId) return automationId;

      // 6. placeholder
      if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
        if (el.placeholder) return el.placeholder;
      }

      return "(unlabeled)";
    }

    // ---------------------------------------------------------------------------
    // Sensitive field detection
    // ---------------------------------------------------------------------------

    const SENSITIVE_PATTERNS = /password|ssn|social.?security|tax.?id|bank|routing|account.?number|credit.?card/i;

    function isSensitive(el: HTMLElement, label: string): boolean {
      if (el instanceof HTMLInputElement && el.type === "password") return true;
      if (SENSITIVE_PATTERNS.test(label)) return true;
      const automationId = el.getAttribute("data-automation-id") || "";
      if (SENSITIVE_PATTERNS.test(automationId)) return true;
      return false;
    }

    // ---------------------------------------------------------------------------
    // DOM scanner — read-only, zero mutation
    // ---------------------------------------------------------------------------

    function scanFormFields(): ScannedField[] {
      const provider = detectProvider();
      const caps = PROVIDER_REGISTRY[provider];
      const fields: ScannedField[] = [];
      const seen = new Set<string>();

      const selector = buildSelector(caps);
      const elements = document.querySelectorAll<HTMLElement>(selector);

      for (const el of elements) {
        // Skip hidden elements
        if (el.offsetParent === null && el.getAttribute("type") !== "hidden") continue;

        const stableId = computeStableId(el);
        if (seen.has(stableId)) continue;
        seen.add(stableId);

        const label = extractLabel(el);
        const isFileInput = el instanceof HTMLInputElement && el.type === "file";
        const isSubmit =
          (el instanceof HTMLInputElement && el.type === "submit") ||
          (el instanceof HTMLButtonElement && el.type === "submit") ||
          el.getAttribute("data-automation-id")?.includes("submit") === true;

        const rect = el.getBoundingClientRect();
        const bbox: BoundingBox | null =
          rect.width > 0 && rect.height > 0
            ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
            : null;

        fields.push({
          stable_id: stableId,
          label,
          field_type: getFieldType(el),
          data_automation_id: el.getAttribute("data-automation-id"),
          aria_role: el.getAttribute("role"),
          current_value: getCurrentValue(el),
          bounding_box: bbox,
          is_sensitive: isSensitive(el, label),
          is_file_input: isFileInput,
          is_submit: isSubmit,
        });
      }

      return fields;
    }

    function buildSelector(caps: ProviderCapability): string {
      const selectors: string[] = [];
      if (caps.text_input)
        selectors.push(
          'input[type="text"]',
          'input[type="email"]',
          'input[type="tel"]',
          'input[type="url"]',
          'input[type="number"]',
          'input[type="date"]',
          "input:not([type])"
        );
      if (caps.textarea) selectors.push("textarea");
      if (caps.select) selectors.push("select");
      if (caps.radio_checkbox)
        selectors.push('input[type="radio"]', 'input[type="checkbox"]');
      if (caps.aria_combobox) selectors.push('[role="combobox"]', '[role="listbox"]');
      // Always scan file/submit so we can flag them
      selectors.push('input[type="file"]', 'input[type="submit"]', 'button[type="submit"]');
      return selectors.join(", ");
    }

    function getFieldType(el: HTMLElement): string {
      if (el instanceof HTMLInputElement) return el.type || "text";
      if (el instanceof HTMLTextAreaElement) return "textarea";
      if (el instanceof HTMLSelectElement) return "select";
      const role = el.getAttribute("role");
      if (role === "combobox" || role === "listbox") return "aria_combobox";
      return "unknown";
    }

    function getCurrentValue(el: HTMLElement): string {
      if (el instanceof HTMLInputElement) {
        if (el.type === "checkbox" || el.type === "radio") return el.checked ? "checked" : "";
        return el.value;
      }
      if (el instanceof HTMLTextAreaElement) return el.value;
      if (el instanceof HTMLSelectElement) return el.value;
      return el.textContent?.trim() || "";
    }

    // ---------------------------------------------------------------------------
    // Field writer — single field, human-paced, native events only
    // ---------------------------------------------------------------------------

    const fieldSnapshots = new Map<string, FieldSnapshot>();

    function snapshotField(el: HTMLElement, stableId: string, label: string): void {
      if (fieldSnapshots.has(stableId)) return;
      fieldSnapshots.set(stableId, {
        stable_id: stableId,
        original_value: getCurrentValue(el),
        element: el,
        label,
        written: false,
      });
    }

    function findFieldElement(stableId: string): HTMLElement | null {
      // Try data-automation-id first (Workday)
      if (stableId.startsWith("auto:")) {
        const id = stableId.slice(5);
        return document.querySelector(`[data-automation-id="${CSS.escape(id)}"]`);
      }
      if (stableId.startsWith("id:")) {
        return document.getElementById(stableId.slice(3));
      }
      if (stableId.startsWith("name:")) {
        return document.querySelector(`[name="${CSS.escape(stableId.slice(5))}"]`);
      }
      // Check the snapshot cache
      const snap = fieldSnapshots.get(stableId);
      if (snap?.element?.isConnected) return snap.element;
      return null;
    }

    interface WriteResult {
      stable_id: string;
      success: boolean;
      final_value: string;
      error: string | null;
    }

    function writeField(stableId: string, value: string): WriteResult {
      const el = findFieldElement(stableId);
      if (!el) {
        return { stable_id: stableId, success: false, final_value: "", error: "element not found" };
      }

      // Hard block: file inputs and submit buttons
      if (el instanceof HTMLInputElement && el.type === "file") {
        return { stable_id: stableId, success: false, final_value: "", error: "file input blocked" };
      }
      if (
        (el instanceof HTMLInputElement && el.type === "submit") ||
        (el instanceof HTMLButtonElement && el.type === "submit")
      ) {
        return { stable_id: stableId, success: false, final_value: "", error: "submit button blocked" };
      }

      // Sensitive fields are blocked
      const label = extractLabel(el);
      if (isSensitive(el, label)) {
        return { stable_id: stableId, success: false, final_value: "", error: "sensitive field blocked" };
      }

      // Snapshot the original value before writing
      snapshotField(el, stableId, label);

      try {
        if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
          if (el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio")) {
            el.checked = value === "checked" || value === "true";
            el.dispatchEvent(new Event("change", { bubbles: true }));
          } else {
            const nativeInputValueSetter =
              Object.getOwnPropertyDescriptor(
                el instanceof HTMLTextAreaElement
                  ? HTMLTextAreaElement.prototype
                  : HTMLInputElement.prototype,
                "value"
              )?.set;
            nativeInputValueSetter?.call(el, value);
            el.dispatchEvent(new Event("input", { bubbles: true }));
            el.dispatchEvent(new Event("change", { bubbles: true }));
          }
        } else if (el instanceof HTMLSelectElement) {
          el.value = value;
          el.dispatchEvent(new Event("change", { bubbles: true }));
        } else if (el.getAttribute("role") === "combobox") {
          // ARIA combobox: highlight rather than select
          highlightComboboxOption(el, value);
          return {
            stable_id: stableId,
            success: true,
            final_value: value,
            error: null,
          };
        }

        const snap = fieldSnapshots.get(stableId);
        if (snap) snap.written = true;

        return {
          stable_id: stableId,
          success: true,
          final_value: getCurrentValue(el),
          error: null,
        };
      } catch (e) {
        return {
          stable_id: stableId,
          success: false,
          final_value: getCurrentValue(el),
          error: String(e),
        };
      }
    }

    // ---------------------------------------------------------------------------
    // ARIA combobox assist — highlights options, never selects silently
    // ---------------------------------------------------------------------------

    function highlightComboboxOption(combobox: HTMLElement, optionText: string): void {
      // Expand the combobox by focusing it
      combobox.focus();
      combobox.click();

      // Find the associated listbox
      const listboxId = combobox.getAttribute("aria-owns") || combobox.getAttribute("aria-controls");
      const listbox = listboxId
        ? document.getElementById(listboxId)
        : combobox.querySelector('[role="listbox"]');

      if (!listbox) return;

      // Find matching option and scroll it into view + highlight
      const options = listbox.querySelectorAll('[role="option"]');
      for (const opt of options) {
        const text = opt.textContent?.trim() || "";
        if (text.toLowerCase().includes(optionText.toLowerCase())) {
          (opt as HTMLElement).scrollIntoView({ block: "nearest" });
          (opt as HTMLElement).style.outline = "3px solid #3b82f6";
          (opt as HTMLElement).style.outlineOffset = "-2px";
          (opt as HTMLElement).setAttribute("data-jobpilot-highlighted", "true");
          break;
        }
      }
    }

    // ---------------------------------------------------------------------------
    // Revert a written field back to its original value
    // ---------------------------------------------------------------------------

    interface RevertResult {
      stable_id: string;
      success: boolean;
      error: string | null;
    }

    function revertField(stableId: string): RevertResult {
      const snap = fieldSnapshots.get(stableId);
      if (!snap) {
        return { stable_id: stableId, success: false, error: "no snapshot found" };
      }
      if (!snap.element.isConnected) {
        return {
          stable_id: stableId,
          success: false,
          error: "element no longer in DOM — manual inspection required",
        };
      }
      if (location.origin !== new URL(document.URL).origin) {
        return { stable_id: stableId, success: false, error: "origin changed — manual inspection required" };
      }

      const result = writeField(stableId, snap.original_value);
      if (result.success) {
        snap.written = false;
      }
      return { stable_id: stableId, success: result.success, error: result.error };
    }

    // ---------------------------------------------------------------------------
    // Invalidate all pending proposals
    // ---------------------------------------------------------------------------

    function invalidateAll(): void {
      // Remove highlights
      const highlighted = document.querySelectorAll("[data-jobpilot-highlighted]");
      for (const el of highlighted) {
        (el as HTMLElement).style.outline = "";
        (el as HTMLElement).style.outlineOffset = "";
        el.removeAttribute("data-jobpilot-highlighted");
      }
      fieldSnapshots.clear();
    }

    // ---------------------------------------------------------------------------
    // Message bridge to background script
    // ---------------------------------------------------------------------------

    const bgPort = chrome.runtime.connect({ name: "jobpilot-content" });

    bgPort.onMessage.addListener((msg: { kind: string; [key: string]: unknown }) => {
      if (msg.kind === "request_scan") {
        const provider = detectProvider();
        const fields = scanFormFields();
        bgPort.postMessage({
          kind: "scan_result",
          scan_request_id: msg.scan_request_id ?? "",
          page_origin: location.origin,
          page_url: location.href,
          provider,
          step_label: detectStepLabel(),
          fields,
          session_token: msg.session_token,
        });
      } else if (msg.kind === "approve_field") {
        const result = writeField(msg.stable_id as string, msg.proposed_value as string);
        bgPort.postMessage({
          kind: "field_write_result",
          ...result,
          session_token: msg.session_token,
        });
      } else if (msg.kind === "revert_field") {
        const result = revertField(msg.stable_id as string);
        bgPort.postMessage({
          kind: "field_revert_result",
          ...result,
          session_token: msg.session_token,
        });
      } else if (msg.kind === "highlight_option") {
        const el = findFieldElement(msg.stable_id as string);
        if (el) highlightComboboxOption(el, msg.option_text as string);
      } else if (msg.kind === "invalidate_all") {
        invalidateAll();
      }
    });

    bgPort.onDisconnect.addListener(() => {
      invalidateAll();
    });

    // Also invalidate on navigation
    window.addEventListener("beforeunload", () => {
      invalidateAll();
    });

    // ---------------------------------------------------------------------------
    // Step label detection (ATS-specific)
    // ---------------------------------------------------------------------------

    function detectStepLabel(): string | null {
      // Workday: look for step indicators
      const wdStep = document.querySelector('[data-automation-id="stepHeader"] .current');
      if (wdStep?.textContent?.trim()) return wdStep.textContent.trim();

      // Greenhouse: progress bar step
      const ghStep = document.querySelector(".progress-bar .active");
      if (ghStep?.textContent?.trim()) return ghStep.textContent.trim();

      // Generic: look for a heading that suggests a form step
      const h2 = document.querySelector("h2");
      if (h2?.textContent?.trim()) return h2.textContent.trim();

      return null;
    }

    console.log(`[jobpilot-content] loaded for ${detectProvider()} at ${location.origin}`);
  },
});
