export {}
declare global {
  interface PublikReportData {
    slug: string; version: string; platform: string
    /** The text of the person, an empty line, and the lines under "Also sent". */
    description: string
    email: string
    /** 0 to 3 JPEG pictures in base64, without "data:". */
    screenshots: string[]
  }
  interface PublikReportAnswer { ok: boolean; error?: string; statusPath?: string }
  interface PublikReportColors { bg?: string; surface?: string; text?: string; muted?: string; line?: string; warn?: string; /** A CSS font-family. */ font?: string }
  interface PublikReportOptions {
    /** The name that people read. */
    app?: string
    version?: string
    /** The slug of the publik listing. Without it: APP_SLUG in publik-report.js. */
    slug?: string
    /** Without it, the module reads the system. A hosted web app gives 'web'. */
    platform?: 'macos' | 'windows' | 'linux' | 'ios' | 'android' | 'web'
    /** The exact system, for example "macOS 15.6". Without it, the module asks the browser. */
    os?: string
    /** The bar that gets the button at its end (32 px). Without it, the button floats at the top right (36 px). null: no button. */
    target?: Element | string | null
    /** Puts the button directly left of this control. */
    before?: Element | string | null
    /** Place of the floating button in px from the top and the right. Without it: 12 and 16. */
    offset?: { top?: number; right?: number }
    /** The publik install key (pk_...), only when the page sends the report itself. */
    key?: string | null | (() => string | null | Promise<string | null>)
    /** true: `send` adds the publik install key of the app, also before the sign-in. The page then says so. */
    signedIn?: boolean
    /** Sends the report through the main process or a server of the app. */
    send?: (report: PublikReportData) => Promise<PublikReportAnswer>
    /** Fixed names of the pages that the person opened, oldest first. No titles, no addresses. */
    pages?: string[] | (() => string[])
    /** false: the module keeps no error texts of the system. For an app with health data or other private data. */
    errors?: boolean
    /** CSS colors; 'var(--card)' follows the theme of the app. */
    colors?: PublikReportColors | { light: PublikReportColors; dark: PublikReportColors }
    /** Texts of the page in the language of the app. The names are in WORDS in publik-report.js. */
    lang?: Record<string, string> | (() => Record<string, string>)
  }
  var PublikReport: {
    /** Returns a function that takes the button away. */
    mount(options?: PublikReportOptions): () => void
    openReport(): void
    /** Returns true when the page was open. */
    closeReport(): boolean
    /** Adds an error text that the app showed to "Messages". */
    note(text: string): void
    clean(text: unknown): string
    form(report: PublikReportData): FormData
    post(report: PublikReportData, to?: { url?: string; key?: string | null }): Promise<PublikReportAnswer>
  }
}
