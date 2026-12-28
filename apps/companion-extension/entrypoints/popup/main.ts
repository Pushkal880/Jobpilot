const statusDot = document.getElementById("status-dot")!;
const statusText = document.getElementById("status-text")!;
const errorText = document.getElementById("error-text")!;
const btnConnect = document.getElementById("btn-connect") as HTMLButtonElement;
const btnDisconnect = document.getElementById(
  "btn-disconnect"
) as HTMLButtonElement;

type ConnectionState =
  | "disconnected"
  | "connecting"
  | "awaiting_approval"
  | "connected";

interface StatusResponse {
  state: ConnectionState;
  error: string | null;
}

function render(status: StatusResponse) {
  const { state, error } = status;

  statusDot.className = `dot dot-${state}`;

  const labels: Record<ConnectionState, string> = {
    disconnected: "Not connected",
    connecting: "Connecting…",
    awaiting_approval: "Awaiting approval in desktop app",
    connected: "Connected",
  };
  statusText.textContent = labels[state] ?? state;

  if (error && state === "disconnected") {
    errorText.textContent = error;
    errorText.style.display = "block";
  } else {
    errorText.textContent = "";
    errorText.style.display = "none";
  }

  btnConnect.style.display =
    state === "disconnected" ? "block" : "none";
  btnDisconnect.style.display =
    state === "connected" || state === "awaiting_approval" ? "block" : "none";
}

function refresh() {
  chrome.runtime.sendMessage({ type: "get_status" }, (resp: StatusResponse) => {
    if (chrome.runtime.lastError) {
      render({ state: "disconnected", error: chrome.runtime.lastError.message ?? null });
      return;
    }
    render(resp);
  });
}

btnConnect.addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "connect" }, () => {
    setTimeout(refresh, 300);
  });
});

btnDisconnect.addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "disconnect" }, () => {
    setTimeout(refresh, 300);
  });
});

refresh();
setInterval(refresh, 1500);
