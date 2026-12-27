export default defineBackground(() => {
  const NATIVE_HOST = "com.jobpilot.host";
  const PROTOCOL_VERSION = "1.0";

  let port: chrome.runtime.Port | null = null;
  let sessionToken: string | null = null;
  let contentPort: chrome.runtime.Port | null = null;

  interface Envelope {
    kind: string;
    [key: string]: unknown;
  }

  function connectNative(): void {
    if (port) return;

    try {
      port = chrome.runtime.connectNative(NATIVE_HOST);
    } catch (e) {
      console.error("[bg] failed to connect to native host:", e);
      return;
    }

    port.onMessage.addListener((msg: Envelope) => {
      console.log("[bg] from native:", msg.kind);

      if (msg.kind === "handshake_response") {
        if (msg.accepted && typeof msg.session_token === "string") {
          sessionToken = msg.session_token;
          console.log("[bg] handshake accepted, session:", sessionToken);
        } else {
          console.error("[bg] handshake rejected:", msg.error);
          disconnectNative();
        }
        return;
      }

      if (msg.kind === "abort") {
        console.warn("[bg] abort from Tauri:", msg.reason);
        invalidateAllPending();
        disconnectNative();
        return;
      }

      // Forward commands to the content script
      if (contentPort) {
        contentPort.postMessage(msg);
      }
    });

    port.onDisconnect.addListener(() => {
      const err = chrome.runtime.lastError;
      console.warn("[bg] native port disconnected:", err?.message ?? "no error");
      port = null;
      sessionToken = null;
      invalidateAllPending();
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

  // Connect when extension icon is clicked
  chrome.action?.onClicked?.addListener(() => {
    if (port && sessionToken) {
      disconnectNative();
      console.log("[bg] disconnected by user click");
    } else {
      connectNative();
    }
  });

  // Also expose via messages from popup or content
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg.type === "get_status") {
      sendResponse({
        connected: port !== null && sessionToken !== null,
        sessionToken,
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
});
