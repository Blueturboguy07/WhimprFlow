import { useEffect, useState, type ReactNode } from "react";
import { palette } from "../tokens/values";
import { theme } from "./theme";
import { Button, Card } from "./ui";
import {
  acceptLocalCleanup,
  cancelLocalCleanup,
  getLocalCleanup,
  onLocalCleanup,
  DEFAULT_LOCAL_CLEANUP,
  type LocalCleanup,
} from "./api";

// Local cleanup (owner decision, Dec 12, 2026): a small model on this computer. Before the first use the person
// sees one box and accepts that its quality is lower than publik cleanup (plain words, no amount, no price). The
// answer is kept in Settings (local_cleanup_accepted) and the box does not come back. The engine changes to Local
// only when the model is on this computer: a refused box, a cancelled or a failed download leaves the earlier
// engine picked, and no dictation is lost (it is typed with the earlier engine).

export function megabytes(bytes: number): string {
  return `${Math.max(1, Math.round(bytes / 1_000_000))} MB`;
}

/** The Hub's copy of the local cleanup state, kept current by Rust's events. */
export function useLocalCleanup(): LocalCleanup {
  const [local, setLocal] = useState<LocalCleanup>(DEFAULT_LOCAL_CLEANUP);
  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void getLocalCleanup().then((l) => !gone && setLocal(l));
    void onLocalCleanup(setLocal).then((u) => (gone ? u() : (stop = u)));
    return () => {
      gone = true;
      stop?.();
    };
  }, []);
  return local;
}

/** True when Local can clean up now, so picking it needs no box and no download. */
export function localReady(l: LocalCleanup): boolean {
  return l.state === "ready" || l.state === "starting" || l.state === "idle";
}

/** The box before the first use: the lower quality, the one-time download, two buttons. */
export function LocalCleanupBox({ local, onAccept, onCancel }: { local: LocalCleanup; onAccept: () => void; onCancel: () => void }) {
  const size = local.model_bytes ? megabytes(local.model_bytes) : "about 500 MB";
  return (
    <Card style={{ marginTop: 12, border: `1px solid ${theme.borderStrong}` }}>
      <div style={{ fontSize: 16, fontWeight: 700, color: theme.textStrong }}>Use local cleanup?</div>
      <p style={{ color: theme.textBody, fontSize: 13, lineHeight: 1.5, margin: "8px 0 0" }}>
        <b>Local cleanup gives a lower quality than publik cleanup.</b> It uses a small model on this computer. It takes
        out filler words like "um" and adds punctuation. It does not fix grammar or self-corrections, and when it is not
        sure, it types your words as you said them.
      </p>
      <p style={{ color: theme.textBody, fontSize: 13, lineHeight: 1.5, margin: "8px 0 0" }}>
        It needs no account, no key and no internet after a one-time download of {size}.
      </p>
      <div style={{ display: "flex", gap: 10, marginTop: 14 }}>
        <Button variant="accent" onClick={onAccept}>
          I accept, use local cleanup
        </Button>
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </Card>
  );
}

/** Under the picker: the download with its progress bar, the start, and what to do when it failed. */
export function LocalCleanupStatus({ local, picked, onSetUp }: { local: LocalCleanup; picked: boolean; onSetUp: () => void }) {
  const line = (children: ReactNode, color: string = theme.textMuted) => (
    <div style={{ fontSize: 12.5, color, marginTop: 10, lineHeight: 1.5 }}>{children}</div>
  );
  switch (local.state) {
    case "downloading": {
      const pct = local.total ? Math.min(100, Math.round((local.received / local.total) * 100)) : 0;
      return (
        <div style={{ marginTop: 12 }}>
          <div style={{ fontSize: 12.5, color: theme.textBody }}>
            Downloading the local cleanup model: {megabytes(local.received)} of {megabytes(local.total)}. Your engine
            changes to Local when it is done.
          </div>
          <div
            role="progressbar"
            aria-valuenow={pct}
            aria-valuemin={0}
            aria-valuemax={100}
            style={{ height: 8, borderRadius: 999, background: theme.track, marginTop: 8, overflow: "hidden" }}
          >
            <div style={{ width: `${pct}%`, height: "100%", background: theme.accentDeep, transition: "width 200ms linear" }} />
          </div>
          <div style={{ marginTop: 8 }}>
            <Button variant="ghost" size="sm" onClick={() => void cancelLocalCleanup()}>
              Cancel download
            </Button>
          </div>
        </div>
      );
    }
    case "starting":
      return picked ? line("Local cleanup is starting on this computer.") : null;
    case "failed":
      return (
        <div>
          {line(local.message, palette.error)}
          <div style={{ marginTop: 8 }}>
            <Button variant="ghost" size="sm" onClick={() => void acceptLocalCleanup()}>
              Try again
            </Button>
          </div>
        </div>
      );
    case "too_weak":
      return picked ? line(local.message, palette.error) : null;
    case "needs_download":
      return (
        <div>
          {line(`Local cleanup needs a one-time download of ${megabytes(local.model_bytes)}.${picked ? " Until then, your words are typed as you said them." : ""}`)}
          <div style={{ marginTop: 8 }}>
            <Button variant="ghost" size="sm" onClick={() => void acceptLocalCleanup()}>
              Download ({megabytes(local.model_bytes)})
            </Button>
          </div>
        </div>
      );
    case "not_accepted":
      return picked ? (
        <div>
          {line("Local cleanup is not set up on this computer, so with Local your words are typed as you said them.")}
          <div style={{ marginTop: 8 }}>
            <Button variant="ghost" size="sm" onClick={onSetUp}>
              Set up local cleanup
            </Button>
          </div>
        </div>
      ) : null;
    default:
      return null;
  }
}
