import { useEffect, useRef, type CSSProperties } from "react";

/** A bar with the round button "Report a Bug" at its end. It has its own line, so the button never lies over a page. */
export function BugButton({ style }: { style?: CSSProperties }) {
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => PublikReport.mount({ target: bar.current }), []);
  return <div ref={bar} style={{ display: "flex", justifyContent: "flex-end", padding: "12px 16px 0", ...style }} />;
}
