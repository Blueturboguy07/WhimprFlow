// "Report a Bug" in the windows of WhimprFlow. publik-report.js draws the button and the page; the call to publik is
// in Rust (src-tauri/src/publik_report.rs). The page sends only what it shows, so nothing here may give it dictated
// text: the names of pages are fixed words, and of an error only its headline goes in.
import "./publik-report.js";
import { invoke } from "@tauri-apps/api/core";

const pages: string[] = [];

/** A page of the Hub that the person opened, by its fixed name. */
export const opened = (page: string) => void pages.push(page);

/** Name, version, system and the call. The button comes from <BugButton>. */
export function setupReport(colors: PublikReportColors) {
  const mount = (more: PublikReportOptions) => PublikReport.mount({ target: null, ...more });
  mount({ app: "WhimprFlow", colors, pages, signedIn: true, send: (report) => invoke("publik_report", { report }) });
  return invoke<{ version: string; os: string | null }>("publik_report_info")
    .then(({ version, os }) => mount({ version, os: os ?? undefined }))
    .catch(() => {});
}

/** Opens the page when a menu of the app asked for it, also when it asked before this window was ready. */
export const openIfAsked = () =>
  invoke<boolean>("publik_report_asked")
    .then((asked) => asked && PublikReport.openReport())
    .catch(() => {});
