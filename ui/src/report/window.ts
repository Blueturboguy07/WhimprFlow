// The page in its own small window, for the time before the sign-in (report.html). Closing the page closes the window;
// Rust only hides it while the sign-in window is there, so the text stays.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setupReport } from "./report";

void setupReport({ bg: "var(--bg)", surface: "var(--surface)", text: "var(--fg)", muted: "var(--muted)", line: "var(--line)" }).then(() => {
  PublikReport.openReport();
  new MutationObserver(() => {
    if (!document.querySelector("publik-report")) void getCurrentWindow().close();
  }).observe(document.body, { childList: true });
});
