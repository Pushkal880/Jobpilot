export default defineBackground(() => {
  const NATIVE_HOST = "com.jobpilot.host";
  const PROTOCOL_VERSION = "1.0";

  type ConnectionState =
    | "disconnected"
    | "connecting"
    | "awaiting_approval"
    | "connected";

  let port: chrome.runtime.Port | null = null;
  let sessionToken: string | null = null;
  let contentPort: chrome.runtime.Port | null = null;
  let connectionState: ConnectionState = "disconnected";
  let lastError: string | null = null;

  interface Envelope {
    kind: string;
    [key: string]: unknown;
  }

  function setState(s: ConnectionState, err?: string) {
    connectionState = s;
    lastError = err ?? null;
    updateBadge();
  }

  function updateBadge() {
    const title =
      connectionState === "connected"
        ? "JobPilot: Connected"
        : connectionState === "awaiting_approval"
          ? "JobPilot: Awaiting approval in desktop app"
          : connectionState === "connecting"
            ? "JobPilot: Connecting..."
            : "JobPilot: Not connected";
    chrome.action.setTitle({ title });

    if (connectionState === "connected") {
      chrome.action.setBadgeText({ text: "ON" });
      chrome.action.setBadgeBackgroundColor({ color: "#059669" });
    } else if (
      connectionState === "awaiting_approval" ||
      connectionState === "connecting"
    ) {
      chrome.action.setBadgeText({ text: "..." });
      chrome.action.setBadgeBackgroundColor({ color: "#d97706" });
    } else {
      chrome.action.setBadgeText({ text: "" });
    }
  }

  function connectNative(): void {
    if (port) return;

    setState("connecting");

    try {
      port = chrome.runtime.connectNative(NATIVE_HOST);
    } catch (e) {
      console.error("[bg] failed to connect to native host:", e);
      setState("disconnected", String(e));
      return;
    }

    port.onMessage.addListener((msg: unknown) => {
      if (
        typeof msg !== "object" ||
        msg === null ||
        typeof (msg as Envelope).kind !== "string"
      ) {
        console.warn("[bg] malformed message (missing kind), ignoring");
        return;
      }

      const envelope = msg as Envelope;
      console.log("[bg] from native:", envelope.kind);

      if (envelope.kind === "handshake_response") {
        if (envelope.accepted) {
          if (typeof envelope.session_token === "string") {
            // Legacy path: token in handshake (should not happen in new protocol)
            sessionToken = envelope.session_token;
            setState("connected");
            console.log("[bg] handshake accepted with immediate session");
          } else {
            setState("awaiting_approval");
            console.log("[bg] connection awaiting user approval");
          }
        } else {
          console.error("[bg] handshake rejected:", envelope.error);
          disconnectNative();
          setState("disconnected", String(envelope.error ?? "handshake rejected"));
        }
        return;
      }

      if (envelope.kind === "session_ready") {
        if (typeof envelope.session_token === "string") {
          sessionToken = envelope.session_token;
          setState("connected");
          console.log("[bg] connection established");
        } else {
          console.error("[bg] session_ready missing token");
          disconnectNative();
          setState("disconnected", "session_ready missing token");
        }
        return;
      }

      if (envelope.kind === "abort") {
        console.warn("[bg] abort from Tauri:", envelope.reason);
        invalidateAllPending();
        disconnectNative();
        setState("disconnected", String(envelope.reason ?? "aborted"));
        return;
      }

      // Forward commands to the content script
      if (contentPort && sessionToken) {
        contentPort.postMessage(envelope);
      }
    });

    port.onDisconnect.addListener(() => {
      const err = chrome.runtime.lastError;
      console.warn(
        "[bg] native port disconnected:",
        err?.message ?? "no error"
      );
      port = null;
      sessionToken = null;
      invalidateAllPending();
      setState("disconnected", err?.message ?? undefined);
    });

    // Send handshake
    const handshake: Envelope = {
      kind: "handshake",
      protocol_version: PROTOCOL_VERSION,
      extension_id: chrome.runtime.id,
    };
    port.postMessage(handshake);
  }

  function disconnectNative(): void {
    if (port) {
      port.disconnect();
      port = null;
    }
    sessionToken = null;
    setState("disconnected");
  }

  function invalidateAllPending(): void {
    if (contentPort) {
      contentPort.postMessage({ kind: "invalidate_all" });
    }
  }

  function sendToNative(msg: Envelope): void {
    if (!port || !sessionToken) {
      console.warn("[bg] cannot send — not connected");
      return;
    }
    msg.session_token = sessionToken;
    port.postMessage(msg);
  }

  // Listen for content script connections
  chrome.runtime.onConnect.addListener((p) => {
    if (p.name !== "jobpilot-content") return;
    contentPort = p;
    console.log("[bg] content script connected");

    p.onMessage.addListener((msg: Envelope) => {
      if (msg.kind === "scan_result") {
        sendToNative({ ...msg, session_token: sessionToken ?? "" });
      } else if (msg.kind === "field_write_result") {
        sendToNative({ ...msg, session_token: sessionToken ?? "" });
      } else if (msg.kind === "field_revert_result") {
        sendToNative({ ...msg, session_token: sessionToken ?? "" });
      }
    });

    p.onDisconnect.addListener(() => {
      contentPort = null;
      console.log("[bg] content script disconnected");
    });
  });

  // Popup communicates via runtime messages (no onClicked handler when popup is configured)
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg.type === "get_status") {
      sendResponse({
        state: connectionState,
        error: lastError,
      });
    } else if (msg.type === "connect") {
      connectNative();
      sendResponse({ ok: true });
    } else if (msg.type === "disconnect") {
      disconnectNative();
      sendResponse({ ok: true });
    }
    return true;
  });

  // Initial badge state
  updateBadge();
});
