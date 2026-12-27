import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ReviewDockApp } from "./dock/ReviewDockApp";
import "./index.css";

const isReviewDock = getCurrentWebviewWindow().label === "review-dock";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{isReviewDock ? <ReviewDockApp /> : <App />}</React.StrictMode>,
);
