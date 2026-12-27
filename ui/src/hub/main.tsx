import React from "react";
import ReactDOM from "react-dom/client";
import { App } from "./App";
import { setupReport } from "../report/report";
import { theme } from "./theme";

const style = document.createElement("style");
style.textContent = `html, body, #root { margin: 0; height: 100%; } * { box-sizing: border-box; }`;
document.head.appendChild(style);

void setupReport({ bg: theme.pageBg, surface: theme.cardBg, text: theme.textStrong, muted: theme.textMuted, line: theme.borderStrong });

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
