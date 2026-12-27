// "Report a Bug" in the windows of WhimprFlow. publik-report.js draws the button and the page; the call to publik is
// in Rust (src-tauri/src/publik_report.rs). The page sends only what it shows, so nothing here may give it dictated
// text: the names of pages are fixed words, and of an error only its headline goes in.
import "./publik-report.js";
import { invoke } from "@tauri-apps/api/core";

const pages: string[] = [];

/** A page of the Hub that the person opened, by its fixed name. */
export const opened = (page: string) => void pages.push(page);

type Info = { version: string; os: string | null; draft: { text: string; email: string } };
let ready: Promise<unknown> = Promise.resolve();

/** Name, version, system, the call and the text that is not sent yet. The button comes from <BugButton>. */
export function setupReport(colors: PublikReportColors) {
  const mount = (more: PublikReportOptions) => PublikReport.mount({ target: null, ...more });
  const send = (report: PublikReportData) => invoke<PublikReportAnswer>("publik_report", { report });
  mount({ app: "WhimprFlow", colors, pages, signedIn: true, send });
  return (ready = invoke<Info>("publik_report_info")
    .then(({ version, os, draft }) => {
      // The module takes a kept text only from this bridge (in Electron the main process makes it). Rust holds it
      // here, because the window of the page before the sign-in does not live as long as the app.
      const keep = (draft: Info["draft"]) => void invoke("publik_report_keep", draft).catch(() => {});
      Object.assign(globalThis, { publikReportBridge: { info: { draft }, send, keep, onOpen: () => {} } });
      mount({ version, os: os ?? undefined });
    })
    .catch(() => {}));
}

/** Opens the page when a menu of the app asked for it, also when it asked before this window was ready. */
export const openIfAsked = () =>
  ready
    .then(() => invoke<boolean>("publik_report_asked"))
    .then((asked) => asked && PublikReport.openReport())
    .catch(() => {});
