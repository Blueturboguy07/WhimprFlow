import { font } from "../tokens/values";
import { theme } from "./theme";
import { Card, PageTitle } from "./ui";
import { platformWords, type Status } from "./api";
import { cleanupEngineTip } from "./publikFront";

type Tip = { emoji: string; title: string; body: string };

// The tips name THIS platform's key and computer. Bug fix: the Windows Hub
// said "Fn by default" and "your Mac" (0.2.2, GitHub Actions run 41374831510);
// the Windows key is Right Ctrl, and Fn is not a key its hook can see.
export function helpTips(status: Pick<Status, "platform" | "push_to_talk_label">): Tip[] {
  const words = platformWords(status.platform);
  const key = status.push_to_talk_label;
  return [
    {
      emoji: "🎙️",
      title: "Hold to dictate",
      body: `Press and hold ${key}, speak naturally, then release. With Local speech-to-text, WhimprFlow transcribes on this ${words.computer}; your words leave it only when you pick a cloud engine (publik API or your own key).`,
    },
    {
      emoji: "🛟",
      title: "Nothing happens when I hold the key",
      body: nothingHappensTip(status.platform, key),
    },
    {
      emoji: "✨",
      title: "Cleanup happens where your cursor is",
      body: "Release the key and your cleaned-up text is typed straight into whatever app has focus — email, chat, notes, code. Choose how aggressive the cleanup is under Settings → Auto Cleanup.",
    },
    {
      emoji: "📖",
      title: "Teach it your vocabulary",
      body: 'Open Dictionary and add names, jargon, or acronyms it keeps mishearing. Add the correct spelling plus any "also heard as" variants and WhimprFlow will fix them automatically.',
    },
    {
      emoji: "🔑",
      title: "Pick a cleanup engine",
      body: cleanupEngineTip(words.keychain),
    },
  ];
}

/** The tip for "I hold the key and nothing happens" (blind test r2, problem 30), in this platform's words. */
export function nothingHappensTip(platform: string, key: string): string {
  const pill = `Hold ${key} and look at the bottom of the screen: a small bar with moving dots shows while WhimprFlow records. Speak, then release.`;
  if (platform === "macos") {
    return `${pill} No bar? Open System Settings → Privacy & Security → Accessibility and turn on WhimprFlow. If Fn opens emoji or dictation instead, set System Settings → Keyboard → "Press 🌐 key to" to "Do Nothing". If the bar says a microphone problem, follow what it says.`;
  }
  return `${pill} No bar? Pick another key under Settings → Push-to-Talk Key: some keyboards and remote desktops do not send ${key}. If the bar says No microphone found or Microphone access blocked, open Windows Settings → Privacy & security → Microphone.`;
}

export function Help({ status }: { status: Status }) {
  const tips = helpTips(status);
  return (
    <div style={{ maxWidth: 720 }}>
      <PageTitle sub="A few tips to get the most out of WhimprFlow.">Help</PageTitle>
      <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
        {tips.map((t) => (
          <Card key={t.title}>
            <div style={{ display: "flex", gap: 14 }}>
              <div style={{ fontSize: 22, lineHeight: 1.2 }}>{t.emoji}</div>
              <div>
                <div
                  style={{
                    fontFamily: font.ui,
                    fontSize: 15,
                    fontWeight: 600,
                    color: theme.textStrong,
                    marginBottom: 4,
                  }}
                >
                  {t.title}
                </div>
                <div style={{ fontSize: 13.5, lineHeight: 1.55, color: theme.textMuted }}>{t.body}</div>
              </div>
            </div>
          </Card>
        ))}
      </div>
    </div>
  );
}
