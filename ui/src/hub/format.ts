// Small, framework-free formatting helpers used across the Hub.

// 12345 -> "12.3K", 1_200_000 -> "1.2M", 940 -> "940".
export function fmtCompact(n: number): string {
  if (!isFinite(n)) return "0";
  const abs = Math.abs(n);
  if (abs < 1000) return String(Math.round(n));
  if (abs < 1_000_000) return strip(n / 1000) + "K";
  return strip(n / 1_000_000) + "M";
}

function strip(v: number): string {
  const r = Math.round(v * 10) / 10;
  return Number.isInteger(r) ? r.toFixed(0) : r.toFixed(1);
}

export function fmtNum(n: number): string {
  return Math.round(n).toLocaleString();
}

export function fmtDuration(secs: number): string {
  const m = Math.round(secs / 60);
  if (m < 1) return "under a minute";
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  const rem = m % 60;
  return rem ? `${h}h ${rem}m` : `${h}h`;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// "9:41 am"
export function fmtTimeOfDay(d: Date): string {
  let h = d.getHours();
  const m = d.getMinutes();
  const ap = h >= 12 ? "pm" : "am";
  h = h % 12;
  if (h === 0) h = 12;
  return `${h}:${m.toString().padStart(2, "0")} ${ap}`;
}

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

// Section header for a history group: "Today" / "Yesterday" / "Jul 15".
export function dayLabel(d: Date, now: Date = new Date()): string {
  const diff = Math.round((startOfDay(now) - startOfDay(d)) / 86_400_000);
  if (diff <= 0) return "Today";
  if (diff === 1) return "Yesterday";
  return `${MONTHS[d.getMonth()]} ${d.getDate()}`;
}

export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

/** "1 news article", "3 news articles". Bug fix (blind test r2, problem 23): "≈ 1 news articles". */
export function countOf(n: number, one: string, many: string = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

// Friendly human comparison for a running word count (adds a little delight).
export function wordsReference(n: number): string {
  if (n < 60) return "just getting started";
  if (n < 500) return `about ${countOf(Math.max(1, Math.round(n / 55)), "thank-you note")}`;
  if (n < 4000) return `about ${countOf(newsArticles(n), "news article")}`;
  if (n < 40000) return `about ${countOf(Math.max(1, Math.round(n / 8000)), "short film script")}`;
  return `about ${countOf(Math.max(1, Math.round(n / 80000)), "novel")}`;
}

/**
 * The app a dictation went to, as a person names it: "Chrome", not "com.google.Chrome" (macOS bundle ID), and
 * "Notepad", not "notepad.exe" (Windows). Bug fix (blind test r2, problem 25).
 */
export function appLabel(app: string): string {
  const id = app.trim();
  const known: Record<string, string> = {
    "com.google.chrome": "Chrome",
    "com.apple.safari": "Safari",
    "com.apple.textedit": "TextEdit",
    "com.apple.notes": "Notes",
    "com.apple.mail": "Mail",
    "com.apple.mobilesms": "Messages",
    "com.apple.terminal": "Terminal",
    "com.apple.dt.xcode": "Xcode",
    "com.microsoft.vscode": "VS Code",
    "com.microsoft.word": "Word",
    "com.microsoft.outlook": "Outlook",
    "com.microsoft.teams2": "Teams",
    "com.tinyspeck.slackmacgap": "Slack",
    "com.hnc.discord": "Discord",
    "notion.id": "Notion",
    "md.obsidian": "Obsidian",
    "org.mozilla.firefox": "Firefox",
    "company.thebrowser.browser": "Arc",
    "com.googlecode.iterm2": "iTerm2",
    "msedge.exe": "Edge",
    "winword.exe": "Word",
    "code.exe": "VS Code",
  };
  const hit = known[id.toLowerCase()];
  if (hit) return hit;
  if (/\.exe$/i.test(id)) {
    const base = id.slice(0, -4);
    return base.charAt(0).toUpperCase() + base.slice(1);
  }
  // A reverse-DNS bundle ID: the last part names the app.
  if (/^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$/.test(id)) {
    const last = id.split(".").pop() ?? id;
    return last.charAt(0).toUpperCase() + last.slice(1);
  }
  return id;
}

// ~800 words per news article.
export function newsArticles(n: number): number {
  return Math.max(1, Math.round(n / 800));
}
